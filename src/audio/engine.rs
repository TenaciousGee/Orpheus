// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Playback engine.
//!
//! One engine thread owns the decoders; an ALSA writer thread owns the device. Decoded PCM
//! (as `i32`) is pushed into a lock-free ring that the output callback drains.
//!
//! * **Gapless**: when the current track's decoder runs dry, the next track is
//!   opened immediately and its samples are appended to the same ring if the
//!   stream format is compatible. A boundary marker records the global frame
//!   index where the new track begins so position and "now playing" stay exact.
//! * **Bit-perfect**: in bit-perfect mode the device is opened at the source
//!   rate with an integer format at least as wide as the source; ReplayGain,
//!   volume and resampling are bypassed and samples are only bit-shifted.
//! * **Seeking/stop**: a flush generation counter tells the callback to discard
//!   whatever is buffered, so seeks are immediate even with large buffers.

use super::decoder::{Decoder, StreamSpec};
use super::resample::Resampler;
use crate::config::OutputSettings;
use crate::model::TrackId;
use anyhow::{anyhow, Result};
use crossbeam_channel::{Receiver, Sender};
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct PlayItem {
    pub id: TrackId,
    pub path: PathBuf,
    pub start_ms: u64,
    pub end_ms: Option<u64>,
    /// Linear ReplayGain factor (already includes pre-amp and clip prevention).
    pub gain: f32,
}

/// Output format details; all fields are included in the log line written
/// whenever the device is opened.
#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct OutputInfo {
    pub device: String,
    pub rate: u32,
    pub channels: u16,
    pub format: String,
    pub source: Option<StreamSpec>,
    pub bit_perfect: bool,
    pub resampling: bool,
    pub dsp_active: bool,
}

impl OutputInfo {
    /// The signal path in one line, e.g. "FLAC 24/96 > Arcam rPAC (Direct) 24/96 S32".
    pub fn describe(&self) -> String {
        let mut s = format!("{} \u{2022} {} Hz \u{2022} {}", short_device(&self.device), self.rate, self.format);
        if self.resampling {
            s.push_str(" \u{2022} resampling");
        }
        s
    }
}

fn short_device(d: &str) -> &str {
    if d.is_empty() {
        "Default"
    } else {
        d.split(',').next().unwrap_or(d)
    }
}

pub enum Cmd {
    Play(PlayItem),
    SetNext(Option<PlayItem>),
    TogglePause,
    Stop,
    Seek(u64),
    SetVolume(f32),
    Reconfigure(OutputSettings),
    Quit,
}

#[derive(Debug, Clone)]
pub enum Event {
    /// A track became audible. Sent for the first track and for every gapless transition.
    TrackStarted {
        id: TrackId,
        info: OutputInfo,
    },
    /// A track stopped being audible. `played_ms` is how much of it was heard.
    TrackFinished {
        id: TrackId,
        played_ms: u64,
        completed: bool,
    },
    /// The engine has opened the current track and would like the next one.
    NeedNext,
    /// Playback ran out of tracks.
    Stopped,
    Error(String),
}

/// State readable from the UI thread without locking the engine.
pub struct Shared {
    pub position_ms: AtomicU64,
    pub duration_ms: AtomicU64,
    pub current: AtomicI64,
    pub playing: AtomicBool,
    pub paused: AtomicBool,
    pub volume: AtomicU32,
    pub rate: AtomicU32,
    pub info: Mutex<OutputInfo>,
    /// Stereo f32 samples that were just sent to the DAC, for visualisation.
    pub vis: Mutex<Option<rtrb::Consumer<f32>>>,
    /// Equaliser, crossfeed and plugin settings, read by the audio thread.
    pub dsp: Arc<super::dsp::DspShared>,
}

impl Shared {
    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
    }
}

pub struct Engine {
    tx: Sender<Cmd>,
    pub events: Receiver<Event>,
    pub shared: Arc<Shared>,
}

impl Engine {
    /// Start the engine thread. No device is opened until something plays.
    pub fn start(settings: OutputSettings, volume: f32) -> Engine {
        let (tx, rx) = crossbeam_channel::unbounded();
        let (etx, erx) = crossbeam_channel::unbounded();
        let shared = Arc::new(Shared {
            position_ms: AtomicU64::new(0),
            duration_ms: AtomicU64::new(0),
            current: AtomicI64::new(-1),
            playing: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            volume: AtomicU32::new(volume.to_bits()),
            rate: AtomicU32::new(super::CD_RATE_HZ),
            info: Mutex::new(OutputInfo::default()),
            vis: Mutex::new(None),
            dsp: Arc::new(super::dsp::DspShared::default()),
        });
        let sh = shared.clone();
        std::thread::Builder::new()
            .name("orpheus-engine".into())
            .spawn(move || EngineThread::new(settings, rx, etx, sh).run())
            .expect("spawn engine");
        Engine { tx, events: erx, shared }
    }

    /// Send a command to the engine thread. It only stops when told to
    /// quit, so a failed send happens only during shutdown.
    pub fn send(&self, c: Cmd) {
        crate::util::send_or_drop(&self.tx, c);
    }
}

// ---------------------------------------------------------------------------
// Output (ALSA)

struct CallbackState {
    flush_gen: AtomicU64,
    flush_ack: AtomicU64,
    /// Real (non-silence) frames handed to ALSA.
    played_frames: AtomicU64,
    /// Real frames that have actually left the DAC (handed minus what is still buffered).
    dac_frames: AtomicU64,
    failed: AtomicBool,
    stop: AtomicBool,
}

struct Output {
    thread: Option<std::thread::JoinHandle<()>>,
    prod: rtrb::Producer<i32>,
    cb: Arc<CallbackState>,
    spec_in: StreamSpec,
    channels: u16,
    rate: u32,
    out_bits: u32,
    resampler: Option<Resampler>,
    info: OutputInfo,
    dsp: super::dsp::Dsp,
}

impl Drop for Output {
    fn drop(&mut self) {
        self.cb.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            // Err means the output thread panicked; its message is already in the log.
            if t.join().is_err() {
                log::error!("the audio output thread stopped unexpectedly");
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Fmt {
    S16,
    S24,
    S24p,
    S32,
    F32,
}

impl Fmt {
    fn alsa(self) -> alsa::pcm::Format {
        use alsa::pcm::Format;
        match self {
            Fmt::S16 => Format::S16LE,
            Fmt::S24 => Format::S24LE,
            Fmt::S24p => Format::S243LE,
            Fmt::S32 => Format::S32LE,
            Fmt::F32 => Format::FloatLE,
        }
    }
    fn bytes(self) -> usize {
        match self {
            Fmt::S16 => 2,
            Fmt::S24p => 3,
            _ => 4,
        }
    }
    fn bits(self) -> u32 {
        match self {
            Fmt::S16 => 16,
            Fmt::S24 | Fmt::S24p | Fmt::F32 => 24,
            Fmt::S32 => 32,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Fmt::S16 => "S16",
            Fmt::S24 => "S24",
            Fmt::S24p => "S24_3",
            Fmt::S32 => "S32",
            Fmt::F32 => "F32",
        }
    }
    /// Write one sample (full-scale i32) in this format.
    #[inline]
    fn put(self, s: i32, out: &mut Vec<u8>) {
        match self {
            Fmt::S16 => out.extend_from_slice(&((s >> 16) as i16).to_le_bytes()),
            Fmt::S24 => out.extend_from_slice(&(s >> 8).to_le_bytes()),
            Fmt::S24p => out.extend_from_slice(&(s >> 8).to_le_bytes()[..3]),
            Fmt::S32 => out.extend_from_slice(&s.to_le_bytes()),
            Fmt::F32 => out.extend_from_slice(&super::sample_to_f32(s).to_le_bytes()),
        }
    }
}

/// Rates to fall back on when a device can't take a track's own, in order
/// of preference: the source's family first (44.1 kHz multiples for CD-family
/// sources, 48 kHz multiples otherwise), so conversion is as gentle as possible.
const RATES_FOR_44K_FAMILY_HZ: &[u32] = &[176_400, 88_200, 44_100, 192_000, 96_000, 48_000];
const RATES_FOR_48K_FAMILY_HZ: &[u32] = &[192_000, 96_000, 48_000, 176_400, 88_200, 44_100];
/// Every CD-family rate is a multiple of this.
const CD_FAMILY_BASE_HZ: u32 = 11_025;
/// When converting, don't go above the source rate, nor below this.
const MIN_FALLBACK_RATE_HZ: u32 = 48_000;

/// ALSA buffering: about 150 ms of audio in the device, refilled every 25 ms.
/// Big enough to ride out a busy desktop, small enough to react quickly.
/// The channel count to fall back to when a device can't take the source's.
const STEREO_CHANNELS: u32 = 2;
/// The widest sample the writer produces (S32 or F32).
const MAX_SAMPLE_BYTES: usize = 4;
/// Writes remembered beyond those the device buffer can hold, in case the
/// device reports a delay a little longer than its buffer.
const WRITE_HISTORY_SLACK_PERIODS: usize = 4;
const ALSA_BUFFER_TIME_US: u32 = 150_000;
const ALSA_PERIOD_TIME_US: u32 = 25_000;
const MIN_PERIOD_FRAMES: usize = 64;
/// The ring between decoder and device: never less than this, whatever the setting.
const MIN_RING_BUFFER_MS: u64 = 100;
const MIN_RING_BUFFER_SAMPLES: usize = 8192;
/// Decode more only when there's room for at least a block's worth.
const MIN_RING_SPACE_TO_DECODE_SAMPLES: usize = 4096;
/// The engine thread's wait for commands while something is playing.
const ENGINE_POLL_MS: u64 = 4;
/// How long a flush waits for the output callback to confirm it.
const FLUSH_TIMEOUT_MS: u64 = 300;
const FLUSH_POLL_MS: u64 = 1;
/// Treat gains this close to 1 as exactly 1 (no processing needed).
const UNITY_GAIN_TOLERANCE: f32 = 1e-6;

/// The rate to convert to when a device can't take `source_hz`: the first
/// supported rate in the source's family not above the source (or 48 kHz),
/// otherwise any supported rate. `None` if the device takes none of them.
fn fallback_rate(source_hz: u32, supported: impl Fn(u32) -> bool) -> Option<u32> {
    let family = if source_hz.is_multiple_of(CD_FAMILY_BASE_HZ) { RATES_FOR_44K_FAMILY_HZ } else { RATES_FOR_48K_FAMILY_HZ };
    let ceiling = source_hz.max(MIN_FALLBACK_RATE_HZ);
    family.iter().copied().find(|&r| r <= ceiling && supported(r)).or_else(|| family.iter().copied().find(|&r| supported(r)))
}

/// Sample formats to try, best first: 16-bit sources prefer S16 (no padding
/// at all), everything else the widest integer format.
fn format_preference(source_bits: u32) -> &'static [Fmt] {
    if source_bits > 0 && source_bits <= 16 {
        &[Fmt::S16, Fmt::S32, Fmt::S24, Fmt::S24p, Fmt::F32]
    } else {
        &[Fmt::S32, Fmt::S24, Fmt::S24p, Fmt::F32, Fmt::S16]
    }
}

/// Re-export so the app can list devices without knowing about ALSA.
pub use super::devices::{available_routes, devices as list_devices_for, OutDevice, Route};

/// What the device agreed to play.
struct HwChoice {
    rate: u32,
    resampling: bool,
    fmt: Fmt,
    channels: u16,
}

/// Open the ALSA device, start the thread that feeds it and return the
/// handle the engine writes into.
fn open_output(settings: &OutputSettings, spec: StreamSpec, vis: rtrb::Producer<f32>, shared: &Arc<Shared>) -> Result<Output> {
    use alsa::{pcm::PCM, Direction};

    let route = Route::from_key(&settings.route);
    let pcm_name = super::devices::pcm_name(route, &settings.device);
    let pcm = PCM::new(&pcm_name, Direction::Playback, false).map_err(|e| {
        let hint = if route == Route::Direct { " (is another application using this device?)" } else { "" };
        anyhow!("cannot open {}: {e}{hint}", if settings.device_label.is_empty() { &pcm_name } else { &settings.device_label })
    })?;
    let hw = negotiate_hw_params(&pcm, &pcm_name, settings, spec)?;
    let (period, buffer) = configure_sw_params(&pcm)?;

    let cap = super::ms_to_frames(u64::from(settings.buffer_ms).max(MIN_RING_BUFFER_MS), hw.rate) as usize * usize::from(hw.channels);
    let (prod, cons) = rtrb::RingBuffer::<i32>::new(cap.max(MIN_RING_BUFFER_SAMPLES));
    let cb = Arc::new(CallbackState {
        flush_gen: AtomicU64::new(0),
        flush_ack: AtomicU64::new(0),
        played_frames: AtomicU64::new(0),
        dac_frames: AtomicU64::new(0),
        failed: AtomicBool::new(false),
        stop: AtomicBool::new(false),
    });
    let ctx = CbCtx { cons, vis, cb: cb.clone(), shared: shared.clone(), channels: hw.channels as usize, last_gen: 0, flushed: false };
    let thread = spawn_writer(pcm, ctx, hw.fmt, period, buffer)?;

    let resampler = if hw.resampling { Some(Resampler::new(spec.rate, hw.rate, hw.channels as usize)?) } else { None };
    let info = output_info(settings, route, spec, &hw);
    log::info!("output opened: {pcm_name} {:?}", info);
    shared.rate.store(hw.rate, Ordering::Relaxed);
    let dsp = super::dsp::Dsp::new(shared.dsp.clone(), hw.rate, hw.channels as usize);
    Ok(Output {
        thread: Some(thread),
        prod,
        cb,
        spec_in: spec,
        channels: hw.channels,
        rate: hw.rate,
        out_bits: hw.fmt.bits(),
        resampler,
        info,
        dsp,
    })
}

/// Agree channels, rate and sample format with the device: the source's
/// own where possible, otherwise the closest the device offers (resampling
/// only if the settings allow it).
fn negotiate_hw_params(pcm: &alsa::pcm::PCM, pcm_name: &str, settings: &OutputSettings, spec: StreamSpec) -> Result<HwChoice> {
    use alsa::pcm::{Access, HwParams};
    use alsa::ValueOr;

    let hwp = HwParams::any(pcm)?;
    hwp.set_access(Access::RWInterleaved)?;
    // Never let alsa-lib resample behind our back; we resample ourselves if we must.
    // Some devices don't offer the switch; then there's nothing to turn off.
    if let Err(e) = hwp.set_rate_resample(false) {
        log::debug!("ALSA: can't disable resampling: {e}");
    }
    let want_ch = u32::from(spec.channels.max(1));
    let channels = if hwp.test_channels(want_ch).is_ok() {
        want_ch
    } else if hwp.test_channels(STEREO_CHANNELS).is_ok() {
        STEREO_CHANNELS
    } else {
        hwp.get_channels_min()?
    };
    hwp.set_channels(channels)?;

    let (rate, resampling) = if hwp.test_rate(spec.rate).is_ok() {
        (spec.rate, false)
    } else {
        if settings.bit_perfect && !settings.allow_resample {
            return Err(anyhow!("the device does not support {} Hz and resampling is disabled", spec.rate));
        }
        let r = fallback_rate(spec.rate, |r| hwp.test_rate(r).is_ok()).ok_or_else(|| anyhow!("no usable sample rate"))?;
        (r, true)
    };
    hwp.set_rate(rate, ValueOr::Nearest)?;

    let fmt = format_preference(spec.bits)
        .iter()
        .copied()
        .find(|f| hwp.test_format(f.alsa()).is_ok())
        .ok_or_else(|| anyhow!("device accepts none of S16/S24/S32/F32"))?;
    hwp.set_format(fmt.alsa())?;
    // Requests, not requirements: a device that can't take them keeps its own sizes.
    if let Err(e) = hwp.set_buffer_time_near(ALSA_BUFFER_TIME_US, ValueOr::Nearest) {
        log::debug!("{pcm_name}: buffer time: {e}");
    }
    if let Err(e) = hwp.set_period_time_near(ALSA_PERIOD_TIME_US, ValueOr::Nearest) {
        log::debug!("{pcm_name}: period time: {e}");
    }
    pcm.hw_params(&hwp)?;
    Ok(HwChoice { rate, resampling, fmt, channels: channels as u16 })
}

/// Start playing once the buffer is nearly full, and wake the writer each
/// period. Returns the (period, buffer) sizes in frames.
fn configure_sw_params(pcm: &alsa::pcm::PCM) -> Result<(usize, usize)> {
    let (period, buffer) = {
        let hw = pcm.hw_params_current()?;
        (hw.get_period_size()?.max(MIN_PERIOD_FRAMES as alsa::pcm::Frames) as usize, hw.get_buffer_size()? as usize)
    };
    let sw = pcm.sw_params_current()?;
    sw.set_start_threshold((buffer - period).max(period) as alsa::pcm::Frames)?;
    sw.set_avail_min(period as alsa::pcm::Frames)?;
    pcm.sw_params(&sw)?;
    Ok((period, buffer))
}

/// The thread that writes to the device. It takes one period at a time from
/// the ring (padding with silence if the ring runs dry), and keeps track of
/// how much real audio the DAC has actually played, for the position display
/// and the visualisers.
fn spawn_writer(pcm: alsa::pcm::PCM, mut ctx: CbCtx, fmt: Fmt, period: usize, buffer: usize) -> Result<std::thread::JoinHandle<()>> {
    let cb = ctx.cb.clone();
    let ch = ctx.channels;
    let thread = std::thread::Builder::new().name("orpheus-alsa".into()).spawn(move || {
        let io = pcm.io_bytes();
        let mut ibuf = vec![0i32; period * ch];
        let mut bytes = Vec::with_capacity(period * ch * MAX_SAMPLE_BYTES);
        // (frames handed, real frames among them) for recent writes, newest last.
        let mut recent: VecDeque<(usize, usize)> = VecDeque::new();
        while !cb.stop.load(Ordering::Acquire) {
            let real = ctx.fill(&mut ibuf);
            if std::mem::take(&mut ctx.flushed) {
                // Throw away what the device holds (a seek or stop) and get it
                // ready again. A failure shows up as a write error just below,
                // which is handled there.
                if let Err(e) = pcm.drop().and_then(|()| pcm.prepare()) {
                    log::debug!("ALSA: flushing: {e}");
                }
                recent.clear();
            }
            bytes.clear();
            for &s in &ibuf {
                fmt.put(s, &mut bytes);
            }
            let mut off = 0;
            let frame_bytes = fmt.bytes() * ch;
            while off < bytes.len() && !cb.stop.load(Ordering::Relaxed) {
                match io.writei(&bytes[off..]) {
                    Ok(n) => off += n * frame_bytes,
                    Err(e) => {
                        if pcm.try_recover(e, true).is_err() {
                            log::error!("ALSA output failed: {e}");
                            cb.failed.store(true, Ordering::Relaxed);
                            return;
                        }
                    }
                }
            }
            recent.push_back((period, real));
            while recent.len() > buffer / period + WRITE_HISTORY_SLACK_PERIODS {
                recent.pop_front();
            }
            // An unknown delay counts as an empty device buffer.
            let delay = pcm.delay().map(|d| d.max(0) as usize).unwrap_or(0);
            let handed = cb.played_frames.load(Ordering::Acquire);
            cb.dac_frames.store(handed.saturating_sub(real_frames_buffered(&recent, delay) as u64), Ordering::Release);
        }
        // Closing: stop at once rather than playing out the buffer.
        if let Err(e) = pcm.drop() {
            log::debug!("ALSA: closing: {e}");
        }
    })?;
    Ok(thread)
}

/// How many frames of real audio (not padding) are still waiting in the
/// device, given the recent writes as (frames, real frames among them),
/// newest last, and the device's current delay in frames. Within each write
/// the real audio comes first and any silence padding last.
fn real_frames_buffered(recent: &VecDeque<(usize, usize)>, delay_frames: usize) -> usize {
    let mut remaining = delay_frames;
    let mut real_buffered = 0;
    for &(n, real) in recent.iter().rev() {
        if remaining == 0 {
            break;
        }
        let take = remaining.min(n);
        real_buffered += take.saturating_sub(n - real);
        remaining -= take;
    }
    real_buffered
}

/// The description shown in the status bar and the signal-path panel.
fn output_info(settings: &OutputSettings, route: Route, spec: StreamSpec, hw: &HwChoice) -> OutputInfo {
    let device = if settings.device_label.is_empty() { route.short().to_string() } else { settings.device_label.clone() };
    OutputInfo {
        device: format!("{device} ({})", route.short()),
        rate: hw.rate,
        channels: hw.channels,
        format: hw.fmt.name().to_string(),
        source: Some(spec),
        // Bit-perfect only if nothing between the file and the DAC changes a bit.
        bit_perfect: settings.bit_perfect
            && route == Route::Direct
            && !hw.resampling
            && hw.fmt != Fmt::F32
            && (spec.bits == 0 || spec.bits <= hw.fmt.bits()),
        resampling: hw.resampling,
        dsp_active: !settings.bit_perfect,
    }
}

struct CbCtx {
    cons: rtrb::Consumer<i32>,
    vis: rtrb::Producer<f32>,
    cb: Arc<CallbackState>,
    shared: Arc<Shared>,
    channels: usize,
    last_gen: u64,
    /// Set when a flush happened; the output thread then drops the device buffer.
    flushed: bool,
}

impl CbCtx {
    /// Fill `out` from the ring (silence when empty or paused). Returns real frames written.
    fn fill(&mut self, out: &mut [i32]) -> usize {
        let gen = self.cb.flush_gen.load(Ordering::Acquire);
        if gen != self.last_gen {
            let n = self.cons.slots();
            if let Ok(chunk) = self.cons.read_chunk(n) {
                chunk.commit_all();
            }
            self.last_gen = gen;
            self.flushed = true;
            self.cb.flush_ack.store(gen, Ordering::Release);
        }
        if self.shared.paused.load(Ordering::Relaxed) {
            out.fill(0);
            return 0;
        }
        let vol = self.shared.volume();
        let unity = (vol - 1.0).abs() < UNITY_GAIN_TOLERANCE;
        let ch = self.channels;
        let mut written = 0usize;
        let avail = self.cons.slots().min(out.len());
        let avail = avail - avail % ch;
        if let Ok(chunk) = self.cons.read_chunk(avail) {
            let (a, b) = chunk.as_slices();
            for &s in a.iter().chain(b.iter()) {
                out[written] = if unity { s } else { (s as f64 * vol as f64) as i32 };
                written += 1;
            }
            // Visualisation tap: first two channels as f32. Only when there's
            // room for all of it: the visuals may skip a block, the sound never.
            if self.vis.slots() >= (written / ch) * 2 {
                for f in 0..written / ch {
                    let l = out[f * ch];
                    let r = out[f * ch + if ch > 1 { 1 } else { 0 }];
                    // Can't fail: the room was checked above.
                    let _ = self.vis.push(super::sample_to_f32(l));
                    let _ = self.vis.push(super::sample_to_f32(r));
                }
            }
            chunk.commit_all();
        }
        self.cb.played_frames.fetch_add((written / ch) as u64, Ordering::Release);
        out[written..].fill(0);
        written / ch
    }
}

// ---------------------------------------------------------------------------
// Engine thread

struct Boundary {
    /// Global output frame at which this track (or seek point) becomes audible.
    start_frame: u64,
    id: TrackId,
    duration_ms: u64,
    /// Track position at `start_frame` (non-zero after a seek or a resume).
    offset_ms: u64,
}

struct Current {
    item: PlayItem,
    dec: Decoder,
    leftover: Vec<i32>,
    done: bool,
}

struct EngineThread {
    settings: OutputSettings,
    rx: Receiver<Cmd>,
    tx: Sender<Event>,
    shared: Arc<Shared>,
    out: Option<Output>,
    cur: Option<Current>,
    next: Option<PlayItem>,
    written_frames: u64,
    boundaries: VecDeque<Boundary>,
    audible: Option<Boundary>,
    /// Waiting for the ring to drain before reopening the device for a new format.
    pending_reopen: Option<Current>,
    /// The most recently fully-decoded item (still audible during pre-roll of the next).
    last_item: Option<PlayItem>,
    dither: super::dither::Tpdf,
}

impl EngineThread {
    /// Tell the UI thread what happened. If it has gone (the app is closing)
    /// there's nobody to tell, so the event is dropped.
    fn emit(&self, event: Event) {
        crate::util::send_or_drop(&self.tx, event);
    }

    fn new(settings: OutputSettings, rx: Receiver<Cmd>, tx: Sender<Event>, shared: Arc<Shared>) -> Self {
        EngineThread {
            settings,
            rx,
            tx,
            shared,
            out: None,
            cur: None,
            next: None,
            written_frames: 0,
            boundaries: VecDeque::new(),
            audible: None,
            pending_reopen: None,
            last_item: None,
            dither: super::dither::Tpdf::default(),
        }
    }

    fn run(mut self) {
        loop {
            let busy = self.cur.is_some() || self.audible.is_some() || self.pending_reopen.is_some();
            let cmd = if busy { self.rx.recv_timeout(Duration::from_millis(ENGINE_POLL_MS)).ok() } else { self.rx.recv().ok() };
            if let Some(c) = cmd {
                if !self.handle(c) {
                    break;
                }
                while let Ok(c) = self.rx.try_recv() {
                    if !self.handle(c) {
                        return;
                    }
                }
            }
            if let Some(o) = &self.out {
                if o.cb.failed.load(Ordering::Relaxed) {
                    self.emit(Event::Error("Audio device lost; playback stopped".into()));
                    self.stop(false);
                    self.out = None;
                    continue;
                }
            }
            self.pump();
            self.track_boundaries();
        }
    }

    fn handle(&mut self, c: Cmd) -> bool {
        match c {
            Cmd::Play(item) => {
                self.stop(false);
                self.start(item);
            }
            Cmd::SetNext(n) => self.next = n,
            Cmd::TogglePause => {
                let p = !self.shared.paused.load(Ordering::Relaxed);
                self.shared.paused.store(p, Ordering::Relaxed);
            }
            Cmd::Stop => self.stop(true),
            Cmd::Seek(ms) => self.seek(ms),
            Cmd::SetVolume(v) => {
                let v = if self.settings.bit_perfect { 1.0 } else { v.clamp(0.0, 1.0) };
                self.shared.volume.store(v.to_bits(), Ordering::Relaxed)
            }
            Cmd::Reconfigure(s) => {
                let resume = self.audible.as_ref().map(|b| (b.id, self.shared.position_ms.load(Ordering::Relaxed)));
                let item = self
                    .cur
                    .as_ref()
                    .map(|c| c.item.clone())
                    .filter(|i| Some(i.id) == resume.map(|r| r.0))
                    .or_else(|| self.last_item.clone());
                // Not a real "finish": don't let stop() report it for play counts.
                self.audible = None;
                self.settings = s;
                if self.settings.bit_perfect {
                    self.shared.volume.store(1.0f32.to_bits(), Ordering::Relaxed);
                }
                self.stop(false);
                self.out = None;
                if let (Some(item), Some((_, pos))) = (item, resume) {
                    self.start(item);
                    self.seek_pending(pos);
                }
            }
            Cmd::Quit => return false,
        }
        true
    }

    fn open_item(&self, item: &PlayItem) -> Result<Current> {
        let dec = Decoder::open(&item.path, item.start_ms, item.end_ms)?;
        Ok(Current { item: item.clone(), dec, leftover: Vec::new(), done: false })
    }

    fn start(&mut self, item: PlayItem) {
        match self.open_item(&item) {
            Ok(cur) => {
                let spec = cur.dec.spec();
                let reuse = self.out.as_ref().map(|o| o.spec_in.compatible(&spec)).unwrap_or(false);
                if !reuse {
                    if let Err(e) = self.reopen(spec) {
                        self.emit(Event::Error(format!("Cannot open output: {e:#}")));
                        return;
                    }
                }
                self.begin_track(cur);
                self.shared.paused.store(false, Ordering::Relaxed);
            }
            Err(e) => {
                self.emit(Event::Error(format!("Cannot play {}: {e:#}", item.path.display())));
                // Skip to the next track if one is lined up.
                if let Some(n) = self.next.take() {
                    self.start(n);
                }
            }
        }
    }

    fn reopen(&mut self, spec: StreamSpec) -> Result<()> {
        self.out = None;
        let (vp, vc) = rtrb::RingBuffer::<f32>::new(1 << 16);
        *self.shared.vis.lock() = Some(vc);
        let o = open_output(&self.settings, spec, vp, &self.shared)?;
        *self.shared.info.lock() = o.info.clone();
        self.written_frames = 0;
        self.boundaries.clear();
        self.out = Some(o);
        if self.settings.bit_perfect {
            self.shared.volume.store(1.0f32.to_bits(), Ordering::Relaxed);
        }
        Ok(())
    }

    fn begin_track(&mut self, cur: Current) {
        let duration_ms = cur.dec.duration_ms().unwrap_or(0);
        self.boundaries.push_back(Boundary { start_frame: self.written_frames, id: cur.item.id, duration_ms, offset_ms: 0 });
        self.emit(Event::NeedNext);
        self.cur = Some(cur);
    }

    fn stop(&mut self, notify: bool) {
        if let Some(a) = self.audible.take() {
            self.emit(Event::TrackFinished { id: a.id, played_ms: self.shared.position_ms.load(Ordering::Relaxed), completed: false });
        }
        self.flush();
        self.cur = None;
        self.pending_reopen = None;
        self.boundaries.clear();
        self.shared.playing.store(false, Ordering::Relaxed);
        self.shared.current.store(-1, Ordering::Relaxed);
        self.shared.position_ms.store(0, Ordering::Relaxed);
        if notify {
            self.emit(Event::Stopped);
        }
    }

    /// Discard everything buffered in the device ring.
    fn flush(&mut self) {
        if let Some(o) = &self.out {
            let g = o.cb.flush_gen.fetch_add(1, Ordering::AcqRel) + 1;
            let t = Instant::now();
            while o.cb.flush_ack.load(Ordering::Acquire) < g && t.elapsed() < Duration::from_millis(FLUSH_TIMEOUT_MS) {
                std::thread::sleep(Duration::from_millis(FLUSH_POLL_MS));
            }
            self.written_frames = o.cb.played_frames.load(Ordering::Acquire);
        }
    }

    fn seek(&mut self, ms: u64) {
        // Seeking applies to the audible track. If the next track has already
        // started decoding (gapless pre-roll), it is reopened from the queue
        // position by the app after the seek.
        let Some((id, dur)) = self.audible.as_ref().map(|b| (b.id, b.duration_ms)) else {
            // Nothing audible yet (track just started): seek before it plays.
            self.seek_pending(ms);
            return;
        };
        if self.cur.as_ref().map(|c| c.item.id) != Some(id) {
            // The audible track has been fully decoded and the next one is
            // pre-rolling: reopen the audible track.
            let Some(item) =
                self.cur.as_ref().map(|c| c.item.clone()).filter(|i| i.id == id).or_else(|| self.last_item.clone().filter(|i| i.id == id))
            else {
                return;
            };
            let next = self.cur.take().map(|c| c.item);
            self.flush();
            self.boundaries.clear();
            self.audible = None;
            match self.open_item(&item) {
                Ok(c) => self.cur = Some(c),
                Err(e) => {
                    self.emit(Event::Error(format!("Seek failed: {e:#}")));
                    return;
                }
            }
            if next.is_some() {
                self.next = next;
            }
        } else {
            self.flush();
            self.boundaries.clear();
        }
        let Some(cur) = self.cur.as_mut() else {
            log::debug!("seek with nothing playing");
            return;
        };
        if let Err(e) = cur.dec.seek_ms(ms) {
            self.emit(Event::Error(format!("Seek failed: {e:#}")));
            return;
        }
        cur.leftover.clear();
        cur.done = false;
        if let Some(o) = self.out.as_mut() {
            if let Some(r) = o.resampler.as_mut() {
                r.reset();
            }
        }
        // The track stays "audible"; position continues from `ms` once the
        // first new sample reaches the DAC.
        self.audible = Some(Boundary { start_frame: self.written_frames, id, duration_ms: dur, offset_ms: ms });
        self.shared.position_ms.store(ms, Ordering::Relaxed);
    }

    /// Seek the current (not yet audible) track before any of it is played.
    fn seek_pending(&mut self, ms: u64) {
        let Some(cur) = self.cur.as_mut() else { return };
        if cur.dec.seek_ms(ms).is_err() {
            return;
        }
        cur.leftover.clear();
        cur.done = false;
        if let Some(b) = self.boundaries.back_mut() {
            if b.id == cur.item.id {
                b.offset_ms = ms;
            }
        }
    }

    /// Move decoded audio into the output ring.
    fn pump(&mut self) {
        // Format change pending: wait for the ring to drain, then reopen.
        if self.pending_reopen.is_some() {
            let drained = self.out.as_ref().map(|o| o.cb.dac_frames.load(Ordering::Acquire) >= self.written_frames).unwrap_or(true);
            if drained {
                self.track_boundaries();
                if let Some(a) = self.audible.take() {
                    self.emit(Event::TrackFinished { id: a.id, played_ms: a.duration_ms, completed: true });
                }
                let cur = self.pending_reopen.take().expect("checked is_some above");
                if let Err(e) = self.reopen(cur.dec.spec()) {
                    self.emit(Event::Error(format!("Cannot open output: {e:#}")));
                    self.stop(true);
                    return;
                }
                self.begin_track(cur);
            }
            return;
        }

        for _ in 0..16 {
            let Some(out) = self.out.as_mut() else { return };
            let Some(cur) = self.cur.as_mut() else { return };

            // Push leftovers first.
            if !cur.leftover.is_empty() {
                // Only ever push whole frames so channels never get out of step.
                let ch = out.channels as usize;
                let room = out.prod.slots();
                let n = cur.leftover.len().min(room - room % ch);
                let (pushed, _) = out.prod.push_partial_slice(&cur.leftover[..n]);
                let n_pushed = pushed.len();
                cur.leftover.drain(..n_pushed);
                self.written_frames += (n_pushed / ch) as u64;
                if !cur.leftover.is_empty() {
                    return; // ring full
                }
            }
            if cur.done {
                // Advance to the next item (gapless).
                let next = self.next.take();
                self.last_item = self.cur.take().map(|c| c.item);
                let Some(item) = next else { return };
                match Decoder::open(&item.path, item.start_ms, item.end_ms) {
                    Ok(dec) => {
                        let c = Current { item, dec, leftover: Vec::new(), done: false };
                        let compatible = self.out.as_ref().map(|o| o.spec_in.compatible(&c.dec.spec())).unwrap_or(false);
                        if compatible {
                            self.begin_track(c);
                        } else {
                            self.pending_reopen = Some(c);
                            return;
                        }
                    }
                    Err(e) => {
                        self.emit(Event::Error(format!("Cannot play {}: {e:#}", item.path.display())));
                        self.emit(Event::NeedNext);
                    }
                }
                continue;
            }
            if out.prod.slots() < MIN_RING_SPACE_TO_DECODE_SAMPLES {
                return;
            }
            match cur.dec.next_block() {
                Ok(Some(block)) => {
                    let spec = cur.dec.spec();
                    let processed =
                        process_block(block, spec, out, cur.item.gain, self.settings.bit_perfect, self.settings.dither, &mut self.dither);
                    cur.leftover = processed;
                }
                Ok(None) => {
                    cur.done = true;
                    if let Some(r) = out.resampler.as_mut() {
                        cur.leftover = r.flush();
                    }
                }
                Err(e) => {
                    log::warn!("decode error: {e:#}");
                    cur.done = true;
                }
            }
        }
    }

    /// Promote boundary markers to "audible" as the DAC reaches them.
    fn track_boundaries(&mut self) {
        let Some(out) = &self.out else { return };
        let played = out.cb.dac_frames.load(Ordering::Acquire);
        let rate = out.rate as u64;
        while let Some(b) = self.boundaries.front() {
            if played < b.start_frame {
                break;
            }
            let b = self.boundaries.pop_front().expect("front() was Some");
            if let Some(prev) = self.audible.take() {
                self.emit(Event::TrackFinished { id: prev.id, played_ms: prev.duration_ms, completed: true });
            }
            self.shared.current.store(b.id, Ordering::Relaxed);
            self.shared.duration_ms.store(b.duration_ms, Ordering::Relaxed);
            self.shared.playing.store(true, Ordering::Relaxed);
            self.emit(Event::TrackStarted { id: b.id, info: out.info.clone() });
            self.audible = Some(b);
        }
        if let Some(a) = &self.audible {
            let pos = a.offset_ms + super::frames_to_ms(played.saturating_sub(a.start_frame), rate as u32);
            self.shared.position_ms.store(pos, Ordering::Relaxed);
        }
        // Everything played and nothing left to decode: end of playback.
        if self.cur.is_none()
            && self.pending_reopen.is_none()
            && self.boundaries.is_empty()
            && self.audible.is_some()
            && played >= self.written_frames
        {
            let a = self.audible.take().expect("checked is_some above");
            self.emit(Event::TrackFinished { id: a.id, played_ms: a.duration_ms, completed: true });
            self.shared.playing.store(false, Ordering::Relaxed);
            self.shared.current.store(-1, Ordering::Relaxed);
            self.emit(Event::Stopped);
        }
    }
}

/// Channel mapping, resampling, gain and dither. Returns samples ready for the ring.
fn process_block(
    block: Vec<i32>,
    spec: StreamSpec,
    out: &mut Output,
    gain: f32,
    bit_perfect: bool,
    dither: bool,
    noise: &mut super::dither::Tpdf,
) -> Vec<i32> {
    let in_ch = spec.channels.max(1) as usize;
    let out_ch = out.channels as usize;
    let mut v = if in_ch == out_ch {
        block
    } else {
        let frames = block.len() / in_ch;
        let mut m = Vec::with_capacity(frames * out_ch);
        for f in 0..frames {
            for c in 0..out_ch {
                m.push(block[f * in_ch + c.min(in_ch - 1)]);
            }
        }
        m
    };
    if let Some(r) = out.resampler.as_mut() {
        v = r.process(&v);
    }
    // Equaliser, crossfeed, plugins: never in bit-perfect mode.
    let dsp = !bit_perfect && out.dsp.is_active();
    if dsp {
        out.dsp.process(&mut v);
    }
    let apply_gain = !bit_perfect && (gain - 1.0).abs() > UNITY_GAIN_TOLERANCE;
    // Anything that changed the samples leaves more than 16 bits of detail:
    // a 16-bit device then gets it dithered, not truncated.
    let to_16_bit = out.out_bits == CD_BITS;
    if apply_gain || ((out.resampler.is_some() || dsp) && to_16_bit) {
        let g = if apply_gain { f64::from(gain) } else { 1.0 };
        for s in v.iter_mut() {
            let x = f64::from(*s) * g;
            *s = if dither && to_16_bit { noise.quantise_16_bit(x) } else { x.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32 };
        }
    }
    v
}

const CD_BITS: u32 = 16;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_rates_stay_in_family() {
        let only = |rates: &'static [u32]| move |r: u32| rates.contains(&r);
        assert_eq!(fallback_rate(88_200, only(&[44_100, 48_000, 96_000])), Some(44_100));
        assert_eq!(fallback_rate(96_000, only(&[44_100, 48_000])), Some(48_000));
        assert_eq!(fallback_rate(32_000, only(&[44_100, 48_000])), Some(48_000));
        assert_eq!(fallback_rate(44_100, only(&[])), None);
    }

    #[test]
    fn only_real_audio_counts_as_buffered() {
        // Three writes of 100 frames; the newest had only 40 real frames.
        let recent: VecDeque<(usize, usize)> = [(100, 100), (100, 100), (100, 40)].into_iter().collect();
        assert_eq!(real_frames_buffered(&recent, 0), 0);
        assert_eq!(real_frames_buffered(&recent, 60), 0, "the newest 60 frames are padding");
        assert_eq!(real_frames_buffered(&recent, 100), 40);
        assert_eq!(real_frames_buffered(&recent, 250), 190);
        assert_eq!(real_frames_buffered(&recent, 1_000), 240, "more delay than history: everything real");
    }

    #[test]
    fn sixteen_bit_sources_prefer_s16() {
        assert!(matches!(format_preference(16)[0], Fmt::S16));
        assert!(matches!(format_preference(24)[0], Fmt::S32));
        assert!(matches!(format_preference(0)[0], Fmt::S32), "unknown depth: widest format");
    }
}
