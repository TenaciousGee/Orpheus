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
            rate: AtomicU32::new(44_100),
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

    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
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
            let _ = t.join();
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
            Fmt::F32 => out.extend_from_slice(&(s as f32 / 2_147_483_648.0).to_le_bytes()),
        }
    }
}

/// Re-export so the app can list devices without knowing about ALSA.
pub use super::devices::{available_routes, devices as list_devices_for, OutDevice, Route};

fn open_output(settings: &OutputSettings, spec: StreamSpec, vis: rtrb::Producer<f32>, shared: &Arc<Shared>) -> Result<Output> {
    use alsa::pcm::{Access, HwParams, PCM};
    use alsa::{Direction, ValueOr};

    let route = Route::from_key(&settings.route);
    let pcm_name = super::devices::pcm_name(route, &settings.device);
    let pcm = PCM::new(&pcm_name, Direction::Playback, false).map_err(|e| {
        let hint = if route == Route::Direct { " (is another application using this device?)" } else { "" };
        anyhow!("cannot open {}: {e}{hint}", if settings.device_label.is_empty() { &pcm_name } else { &settings.device_label })
    })?;

    let want_ch = spec.channels.max(1) as u32;
    let (rate, resampling, fmt, channels) = {
        let hwp = HwParams::any(&pcm)?;
        hwp.set_access(Access::RWInterleaved)?;
        // Never let alsa-lib resample behind our back; we resample ourselves if we must.
        let _ = hwp.set_rate_resample(false);
        let channels = if hwp.test_channels(want_ch).is_ok() {
            want_ch
        } else if hwp.test_channels(2).is_ok() {
            2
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
            let fam: &[u32] = if spec.rate % 11_025 == 0 {
                &[176_400, 88_200, 44_100, 192_000, 96_000, 48_000]
            } else {
                &[192_000, 96_000, 48_000, 176_400, 88_200, 44_100]
            };
            let r = fam
                .iter()
                .copied()
                .find(|&r| r <= spec.rate.max(48_000) && hwp.test_rate(r).is_ok())
                .or_else(|| fam.iter().copied().find(|&r| hwp.test_rate(r).is_ok()))
                .ok_or_else(|| anyhow!("no usable sample rate"))?;
            (r, true)
        };
        hwp.set_rate(rate, ValueOr::Nearest)?;

        let order: &[Fmt] = if spec.bits > 0 && spec.bits <= 16 {
            &[Fmt::S16, Fmt::S32, Fmt::S24, Fmt::S24p, Fmt::F32]
        } else {
            &[Fmt::S32, Fmt::S24, Fmt::S24p, Fmt::F32, Fmt::S16]
        };
        let fmt = order
            .iter()
            .copied()
            .find(|f| hwp.test_format(f.alsa()).is_ok())
            .ok_or_else(|| anyhow!("device accepts none of S16/S24/S32/F32"))?;
        hwp.set_format(fmt.alsa())?;
        let _ = hwp.set_buffer_time_near(150_000, ValueOr::Nearest);
        let _ = hwp.set_period_time_near(25_000, ValueOr::Nearest);
        pcm.hw_params(&hwp)?;
        (rate, resampling, fmt, channels as u16)
    };
    let (period, buffer) = {
        let hw = pcm.hw_params_current()?;
        (hw.get_period_size()?.max(64) as usize, hw.get_buffer_size()? as usize)
    };
    {
        let sw = pcm.sw_params_current()?;
        sw.set_start_threshold((buffer - period).max(period) as alsa::pcm::Frames)?;
        sw.set_avail_min(period as alsa::pcm::Frames)?;
        pcm.sw_params(&sw)?;
    }

    let cap = ((rate as u64 * channels as u64 * settings.buffer_ms.max(100) as u64) / 1000) as usize;
    let (prod, cons) = rtrb::RingBuffer::<i32>::new(cap.max(8192));
    let cb = Arc::new(CallbackState {
        flush_gen: AtomicU64::new(0),
        flush_ack: AtomicU64::new(0),
        played_frames: AtomicU64::new(0),
        dac_frames: AtomicU64::new(0),
        failed: AtomicBool::new(false),
        stop: AtomicBool::new(false),
    });
    let mut ctx = CbCtx { cons, vis, cb: cb.clone(), shared: shared.clone(), channels: channels as usize, last_gen: 0, flushed: false };
    let thread_cb = cb.clone();
    let ch = channels as usize;
    let thread = std::thread::Builder::new().name("orpheus-alsa".into()).spawn(move || {
        let io = pcm.io_bytes();
        let mut ibuf = vec![0i32; period * ch];
        let mut bytes = Vec::with_capacity(period * ch * 4);
        // (frames handed, real frames among them) for recent writes, newest last.
        let mut recent: VecDeque<(usize, usize)> = VecDeque::new();
        while !thread_cb.stop.load(Ordering::Acquire) {
            let real = ctx.fill(&mut ibuf);
            if std::mem::take(&mut ctx.flushed) {
                let _ = pcm.drop();
                let _ = pcm.prepare();
                recent.clear();
            }
            bytes.clear();
            for &s in &ibuf {
                fmt.put(s, &mut bytes);
            }
            let mut off = 0;
            let frame_bytes = fmt.bytes() * ch;
            while off < bytes.len() && !thread_cb.stop.load(Ordering::Relaxed) {
                match io.writei(&bytes[off..]) {
                    Ok(n) => off += n * frame_bytes,
                    Err(e) => {
                        if pcm.try_recover(e, true).is_err() {
                            log::error!("ALSA output failed: {e}");
                            thread_cb.failed.store(true, Ordering::Relaxed);
                            return;
                        }
                    }
                }
            }
            recent.push_back((period, real));
            while recent.len() > buffer / period + 4 {
                recent.pop_front();
            }
            // Real frames still sitting in the device buffer.
            let delay = pcm.delay().unwrap_or(0).max(0) as usize;
            let mut remaining = delay;
            let mut real_buffered = 0usize;
            for &(n, r) in recent.iter().rev() {
                if remaining == 0 {
                    break;
                }
                let take = remaining.min(n);
                // Within a chunk real audio comes first, silence last.
                let silence = n - r;
                real_buffered += take.saturating_sub(silence);
                remaining -= take;
            }
            let handed = thread_cb.played_frames.load(Ordering::Acquire);
            thread_cb.dac_frames.store(handed.saturating_sub(real_buffered as u64), Ordering::Release);
        }
        let _ = pcm.drop();
    })?;

    let resampler = if resampling { Some(Resampler::new(spec.rate, rate, channels as usize)?) } else { None };
    let device = if settings.device_label.is_empty() { route.short().to_string() } else { settings.device_label.clone() };
    let info = OutputInfo {
        device: format!("{device} ({})", route.short()),
        rate,
        channels,
        format: fmt.name().to_string(),
        source: Some(spec),
        bit_perfect: settings.bit_perfect
            && route == Route::Direct
            && !resampling
            && fmt != Fmt::F32
            && (spec.bits == 0 || spec.bits <= fmt.bits()),
        resampling,
        dsp_active: !settings.bit_perfect,
    };
    log::info!("output opened: {pcm_name} {:?}", info);
    shared.rate.store(rate, Ordering::Relaxed);
    let dsp = super::dsp::Dsp::new(shared.dsp.clone(), rate, channels as usize);
    Ok(Output { thread: Some(thread), prod, cb, spec_in: spec, channels, rate, out_bits: fmt.bits(), resampler, info, dsp })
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
        let unity = (vol - 1.0).abs() < 1e-6;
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
            // Visualisation tap: first two channels as f32, best effort.
            if self.vis.slots() >= (written / ch) * 2 {
                for f in 0..written / ch {
                    let l = out[f * ch];
                    let r = out[f * ch + if ch > 1 { 1 } else { 0 }];
                    let _ = self.vis.push(l as f32 / 2_147_483_648.0);
                    let _ = self.vis.push(r as f32 / 2_147_483_648.0);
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
    rng: u32,
}

impl EngineThread {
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
            rng: 0x1234_5678,
        }
    }

    fn run(mut self) {
        loop {
            let busy = self.cur.is_some() || self.audible.is_some() || self.pending_reopen.is_some();
            let cmd = if busy { self.rx.recv_timeout(Duration::from_millis(4)).ok() } else { self.rx.recv().ok() };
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
                    let _ = self.tx.send(Event::Error("Audio device lost; playback stopped".into()));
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
                        let _ = self.tx.send(Event::Error(format!("Cannot open output: {e:#}")));
                        return;
                    }
                }
                self.begin_track(cur);
                self.shared.paused.store(false, Ordering::Relaxed);
            }
            Err(e) => {
                let _ = self.tx.send(Event::Error(format!("Cannot play {}: {e:#}", item.path.display())));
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
        let _ = self.tx.send(Event::NeedNext);
        self.cur = Some(cur);
    }

    fn stop(&mut self, notify: bool) {
        if let Some(a) = self.audible.take() {
            let _ = self.tx.send(Event::TrackFinished {
                id: a.id,
                played_ms: self.shared.position_ms.load(Ordering::Relaxed),
                completed: false,
            });
        }
        self.flush();
        self.cur = None;
        self.pending_reopen = None;
        self.boundaries.clear();
        self.shared.playing.store(false, Ordering::Relaxed);
        self.shared.current.store(-1, Ordering::Relaxed);
        self.shared.position_ms.store(0, Ordering::Relaxed);
        if notify {
            let _ = self.tx.send(Event::Stopped);
        }
    }

    /// Discard everything buffered in the device ring.
    fn flush(&mut self) {
        if let Some(o) = &self.out {
            let g = o.cb.flush_gen.fetch_add(1, Ordering::AcqRel) + 1;
            let t = Instant::now();
            while o.cb.flush_ack.load(Ordering::Acquire) < g && t.elapsed() < Duration::from_millis(300) {
                std::thread::sleep(Duration::from_millis(1));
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
                    let _ = self.tx.send(Event::Error(format!("Seek failed: {e:#}")));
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
        let cur = self.cur.as_mut().unwrap();
        if let Err(e) = cur.dec.seek_ms(ms) {
            let _ = self.tx.send(Event::Error(format!("Seek failed: {e:#}")));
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
                    let _ = self.tx.send(Event::TrackFinished { id: a.id, played_ms: a.duration_ms, completed: true });
                }
                let cur = self.pending_reopen.take().unwrap();
                if let Err(e) = self.reopen(cur.dec.spec()) {
                    let _ = self.tx.send(Event::Error(format!("Cannot open output: {e:#}")));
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
                        let _ = self.tx.send(Event::Error(format!("Cannot play {}: {e:#}", item.path.display())));
                        let _ = self.tx.send(Event::NeedNext);
                    }
                }
                continue;
            }
            if out.prod.slots() < 4096 {
                return;
            }
            match cur.dec.next_block() {
                Ok(Some(block)) => {
                    let spec = cur.dec.spec();
                    let processed =
                        process_block(block, spec, out, cur.item.gain, self.settings.bit_perfect, self.settings.dither, &mut self.rng);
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
            let b = self.boundaries.pop_front().unwrap();
            if let Some(prev) = self.audible.take() {
                let _ = self.tx.send(Event::TrackFinished { id: prev.id, played_ms: prev.duration_ms, completed: true });
            }
            self.shared.current.store(b.id, Ordering::Relaxed);
            self.shared.duration_ms.store(b.duration_ms, Ordering::Relaxed);
            self.shared.playing.store(true, Ordering::Relaxed);
            let _ = self.tx.send(Event::TrackStarted { id: b.id, info: out.info.clone() });
            self.audible = Some(b);
        }
        if let Some(a) = &self.audible {
            let pos = a.offset_ms + played.saturating_sub(a.start_frame) * 1000 / rate.max(1);
            self.shared.position_ms.store(pos, Ordering::Relaxed);
        }
        // Everything played and nothing left to decode: end of playback.
        if self.cur.is_none()
            && self.pending_reopen.is_none()
            && self.boundaries.is_empty()
            && self.audible.is_some()
            && played >= self.written_frames
        {
            let a = self.audible.take().unwrap();
            let _ = self.tx.send(Event::TrackFinished { id: a.id, played_ms: a.duration_ms, completed: true });
            self.shared.playing.store(false, Ordering::Relaxed);
            self.shared.current.store(-1, Ordering::Relaxed);
            let _ = self.tx.send(Event::Stopped);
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
    rng: &mut u32,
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
    let apply_gain = !bit_perfect && (gain - 1.0).abs() > 1e-6;
    if apply_gain || ((out.resampler.is_some() || dsp) && out.out_bits == 16) {
        let g = if apply_gain { gain as f64 } else { 1.0 };
        let lsb = if out.out_bits == 16 { 65_536.0 } else { 1.0 };
        for s in v.iter_mut() {
            let mut x = *s as f64 * g;
            if dither && out.out_bits == 16 {
                // TPDF dither, +/- 1 LSB at 16 bit.
                x += (xorshift(rng) - xorshift(rng)) * lsb;
                x = (x / lsb).round() * lsb;
            }
            *s = x.clamp(i32::MIN as f64, i32::MAX as f64) as i32;
        }
    }
    v
}

fn xorshift(s: &mut u32) -> f64 {
    let mut x = *s;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *s = x;
    x as f64 / u32::MAX as f64
}
