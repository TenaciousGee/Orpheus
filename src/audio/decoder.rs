// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Symphonia-based decoder producing interleaved `i32` PCM.
//!
//! Integer PCM sources are shifted into the top of an `i32` by Symphonia, so
//! 16- and 24-bit material is carried bit-for-bit until it reaches the output.
//! Gapless metadata (LAME/iTunes encoder delay and padding) is honoured by
//! enabling `enable_gapless`, which makes the codecs trim priming samples.

use anyhow::{anyhow, Context, Result};
use std::path::Path;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamSpec {
    pub rate: u32,
    pub channels: u16,
    /// Source bit depth for integer PCM codecs; 0 for float / lossy.
    pub bits: u32,
}

impl StreamSpec {
    /// Two specs can be joined gaplessly on one output stream.
    pub fn compatible(&self, o: &StreamSpec) -> bool {
        self.rate == o.rate && self.channels == o.channels
    }
}

pub struct SymDecoder {
    format: Box<dyn FormatReader>,
    dec: Box<dyn symphonia::core::codecs::Decoder>,
    track_id: u32,
    pub spec: StreamSpec,
    buf: Option<SampleBuffer<i32>>,
    pending: Vec<i32>,
    skip_frames: u64,
    /// Frames left before the end of the (CUE) range, if bounded.
    remaining: Option<u64>,
    start_frame: u64,
    end_frame: Option<u64>,
    pub total_frames: Option<u64>,
}

pub fn open_format(path: &Path) -> Result<(Box<dyn FormatReader>, Hint)> {
    let file = crate::vfs::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let fmt_opts = FormatOptions { enable_gapless: true, ..Default::default() };
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &fmt_opts, &MetadataOptions::default())
        .with_context(|| format!("unsupported format: {}", path.display()))?;
    Ok((probed.format, hint))
}

impl SymDecoder {
    pub fn open(path: &Path, start_ms: u64, end_ms: Option<u64>) -> Result<SymDecoder> {
        let (format, _) = open_format(path)?;
        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or_else(|| anyhow!("no audio track in {}", path.display()))?
            .clone();
        let cp = &track.codec_params;
        let dec = symphonia::default::get_codecs().make(cp, &DecoderOptions::default())?;
        let codec_name = symphonia::default::get_codecs().get_codec(cp.codec).map(|d| d.short_name.to_string()).unwrap_or_default();
        let rate = cp.sample_rate.unwrap_or(44_100);
        let spec = StreamSpec {
            rate,
            channels: cp.channels.map(|c| c.count() as u16).unwrap_or(2),
            bits: if is_integer_pcm_codec(&codec_name) { cp.bits_per_sample.unwrap_or(16) } else { 0 },
        };
        let mut d = SymDecoder {
            format,
            dec,
            track_id: track.id,
            spec,
            buf: None,
            pending: Vec::new(),
            skip_frames: 0,
            remaining: None,
            start_frame: range_ms_to_frames(start_ms, rate),
            end_frame: end_ms.map(|e| range_ms_to_frames(e, rate)),
            total_frames: cp.n_frames,
        };
        d.seek_frame(d.start_frame)?;
        Ok(d)
    }

    /// Length of the playable range in milliseconds, if known.
    pub fn duration_ms(&self) -> Option<u64> {
        let end = self.end_frame.or(self.total_frames)?;
        Some(frames_to_ms(end.saturating_sub(self.start_frame), self.spec.rate))
    }

    /// Seek to `ms` relative to the start of the range.
    pub fn seek_ms(&mut self, ms: u64) -> Result<()> {
        let f = self.start_frame + ms_to_frames(ms, self.spec.rate);
        self.seek_frame(f)
    }

    fn seek_frame(&mut self, frame: u64) -> Result<()> {
        self.pending.clear();
        self.remaining = self.end_frame.map(|e| e.saturating_sub(frame));
        if frame == 0 {
            self.skip_frames = 0;
            // Fresh files are already at 0; seeking can fail on some
            // unseekable streams so only do it if we have decoded anything.
            if self.buf.is_some() {
                self.format.seek(SeekMode::Accurate, SeekTo::TimeStamp { ts: 0, track_id: self.track_id })?;
                self.dec.reset();
            }
            return Ok(());
        }
        let seeked =
            self.format.seek(SeekMode::Accurate, SeekTo::TimeStamp { ts: frame, track_id: self.track_id }).context("seek failed")?;
        self.dec.reset();
        self.skip_frames = seeked.required_ts.saturating_sub(seeked.actual_ts);
        Ok(())
    }

    /// Decode the next block of interleaved samples. `Ok(None)` at end of range.
    pub fn next_block(&mut self) -> Result<Option<Vec<i32>>> {
        if !self.pending.is_empty() {
            return Ok(Some(std::mem::take(&mut self.pending)));
        }
        loop {
            if self.remaining == Some(0) {
                return Ok(None);
            }
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
                Err(SymError::ResetRequired) => {
                    self.dec.reset();
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            let decoded = match self.dec.decode(&packet) {
                Ok(d) => d,
                Err(SymError::DecodeError(e)) => {
                    log::warn!("decode error (skipping packet): {e}");
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            let spec = *decoded.spec();
            let ch = spec.channels.count().max(1);
            if ch as u16 != self.spec.channels || spec.rate != self.spec.rate {
                self.spec.channels = ch as u16;
                self.spec.rate = spec.rate;
            }
            let frames = decoded.frames();
            if frames == 0 {
                continue;
            }
            let need = decoded.capacity() as u64;
            if self.buf.as_ref().map(|b| (b.capacity() as u64) < need * ch as u64).unwrap_or(true) {
                self.buf = Some(SampleBuffer::<i32>::new(need, spec));
            }
            let buf = self.buf.as_mut().unwrap();
            buf.copy_interleaved_ref(decoded);
            let mut s: &[i32] = buf.samples();

            if self.skip_frames > 0 {
                let drop = (self.skip_frames as usize).min(frames);
                self.skip_frames -= drop as u64;
                s = &s[drop * ch..];
                if s.is_empty() {
                    continue;
                }
            }
            if let Some(rem) = self.remaining.as_mut() {
                let f = (s.len() / ch) as u64;
                if f > *rem {
                    s = &s[..(*rem as usize) * ch];
                }
                *rem -= (s.len() / ch) as u64;
            }
            return Ok(Some(s.to_vec()));
        }
    }
}

fn is_integer_pcm_codec(name: &str) -> bool {
    name.starts_with("pcm_s") || name.starts_with("pcm_u") || matches!(name, "flac" | "alac" | "wavpack")
}

pub fn ms_to_frames(ms: u64, rate: u32) -> u64 {
    ms * rate as u64 / 1000
}

/// Convert a CUE range boundary (stored as whole milliseconds derived from
/// 1/75 s CD frames) back to an exact sample position. `cue::frames_to_ms`
/// truncates, so the CD frame is recovered as `ceil(ms * 75 / 1000)`; the
/// result is sample-exact (588 samples per CD frame at 44.1 kHz).
pub fn range_ms_to_frames(ms: u64, rate: u32) -> u64 {
    let cd = (ms * 75).div_ceil(1000);
    if crate::cue::frames_to_ms(cd) == ms {
        cd * rate as u64 / 75
    } else {
        ms_to_frames(ms, rate)
    }
}

fn range_ms_to_secs(ms: u64) -> f64 {
    let cd = (ms * 75).div_ceil(1000);
    if crate::cue::frames_to_ms(cd) == ms {
        cd as f64 / 75.0
    } else {
        ms as f64 / 1000.0
    }
}

pub fn frames_to_ms(f: u64, rate: u32) -> u64 {
    if rate == 0 {
        0
    } else {
        f * 1000 / rate as u64
    }
}

/// Decode a whole range and call `f` with each block converted to f32
/// (used for ReplayGain scanning and waveform generation).
pub fn for_each_f32(path: &Path, start_ms: u64, end_ms: Option<u64>, mut f: impl FnMut(&StreamSpec, &[f32])) -> Result<StreamSpec> {
    let mut d = Decoder::open(path, start_ms, end_ms)?;
    let mut tmp = Vec::new();
    while let Some(block) = d.next_block()? {
        tmp.clear();
        tmp.extend(block.iter().map(|&s| s as f32 / 2_147_483_648.0));
        let spec = d.spec();
        f(&spec, &tmp);
    }
    Ok(d.spec())
}

/// Fallback decoder for codecs Symphonia does not support (Opus, WavPack,
/// Monkey's Audio, Musepack). FFmpeg decodes to signed 32-bit little-endian
/// PCM, which is exact for integer lossless sources.
pub struct FfDecoder {
    child: std::process::Child,
    out: std::process::ChildStdout,
    pub spec: StreamSpec,
    duration_ms: Option<u64>,
    path: std::path::PathBuf,
    start_ms: u64,
    end_ms: Option<u64>,
}

#[derive(serde::Deserialize)]
struct ProbeOut {
    streams: Vec<ProbeStream>,
    format: Option<ProbeFormat>,
}
#[derive(serde::Deserialize)]
struct ProbeStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    sample_rate: Option<String>,
    channels: Option<u16>,
    bits_per_raw_sample: Option<String>,
    bits_per_sample: Option<u32>,
}
#[derive(serde::Deserialize)]
struct ProbeFormat {
    duration: Option<String>,
}

pub fn ffmpeg_available() -> bool {
    std::process::Command::new("ffmpeg")
        .arg("-version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

impl FfDecoder {
    pub fn open(path: &Path, start_ms: u64, end_ms: Option<u64>) -> Result<FfDecoder> {
        let out = std::process::Command::new("ffprobe")
            .args(["-v", "error", "-select_streams", "a:0", "-show_streams", "-show_format", "-of", "json"])
            .arg(crate::vfs::ffmpeg_input(path))
            .output()
            .context("ffprobe not found: install FFmpeg to play Opus, WavPack and APE files")?;
        let p: ProbeOut = serde_json::from_slice(&out.stdout).context("parsing ffprobe output")?;
        let st = p.streams.iter().find(|s| s.codec_type.as_deref() == Some("audio")).ok_or_else(|| anyhow!("no audio stream"))?;
        let codec_name = st.codec_name.clone().unwrap_or_default();
        let lossless = matches!(codec_name.as_str(), "wavpack" | "ape" | "tta" | "flac" | "alac") || codec_name.starts_with("pcm_");
        let bits = st.bits_per_raw_sample.as_deref().and_then(|b| b.parse().ok()).or(st.bits_per_sample.filter(|&b| b > 0)).unwrap_or(16);
        let spec = StreamSpec {
            rate: st.sample_rate.as_deref().and_then(|r| r.parse().ok()).unwrap_or(48_000),
            channels: st.channels.unwrap_or(2),
            bits: if lossless { bits } else { 0 },
        };
        let total = p.format.and_then(|f| f.duration).and_then(|d| d.parse::<f64>().ok()).map(|d| (d * 1000.0) as u64);
        let duration_ms = match end_ms {
            Some(e) => Some(e.saturating_sub(start_ms)),
            None => total.map(|t| t.saturating_sub(start_ms)),
        };
        let (child, out) = Self::spawn(path, start_ms, end_ms)?;
        Ok(FfDecoder { child, out, spec, duration_ms, path: path.to_path_buf(), start_ms, end_ms })
    }

    fn spawn(path: &Path, start_ms: u64, end_ms: Option<u64>) -> Result<(std::process::Child, std::process::ChildStdout)> {
        let mut c = std::process::Command::new("ffmpeg");
        c.args(["-nostdin", "-v", "error"]);
        if start_ms > 0 {
            c.args(["-ss", &format!("{:.6}", range_ms_to_secs(start_ms))]);
        }
        if let Some(e) = end_ms {
            c.args(["-to", &format!("{:.6}", range_ms_to_secs(e))]);
        }
        c.arg("-i").arg(crate::vfs::ffmpeg_input(path)).args(["-map", "0:a:0", "-f", "s32le", "-acodec", "pcm_s32le", "-"]);
        c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
        let mut child = c.spawn().context("ffmpeg not found: install FFmpeg to play Opus, WavPack and APE files")?;
        let out = child.stdout.take().ok_or_else(|| anyhow!("no ffmpeg stdout"))?;
        Ok((child, out))
    }

    pub fn seek_ms(&mut self, ms: u64) -> Result<()> {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let (c, o) = Self::spawn(&self.path, self.start_ms + ms, self.end_ms)?;
        self.child = c;
        self.out = o;
        Ok(())
    }

    pub fn next_block(&mut self) -> Result<Option<Vec<i32>>> {
        use std::io::Read;
        let frame_bytes = 4 * self.spec.channels.max(1) as usize;
        let mut buf = vec![0u8; frame_bytes * 4096];
        let mut filled = 0;
        while filled < buf.len() {
            let n = self.out.read(&mut buf[filled..])?;
            if n == 0 {
                break;
            }
            filled += n;
            if filled % frame_bytes == 0 && filled >= frame_bytes * 1024 {
                break;
            }
        }
        filled -= filled % frame_bytes;
        if filled == 0 {
            return Ok(None);
        }
        Ok(Some(buf[..filled].chunks_exact(4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()))
    }
}

impl Drop for FfDecoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Extensions routed straight to FFmpeg.
const FFMPEG_EXTS: &[&str] = &["opus", "wv", "ape", "mpc", "tta", "webm"];

pub enum Decoder {
    Sym(SymDecoder),
    Ff(FfDecoder),
}

impl Decoder {
    pub fn open(path: &Path, start_ms: u64, end_ms: Option<u64>) -> Result<Decoder> {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        if FFMPEG_EXTS.contains(&ext.as_str()) {
            return Ok(Decoder::Ff(FfDecoder::open(path, start_ms, end_ms)?));
        }
        match SymDecoder::open(path, start_ms, end_ms) {
            Ok(d) => Ok(Decoder::Sym(d)),
            Err(e) => {
                log::info!("symphonia could not open {} ({e:#}); trying ffmpeg", path.display());
                Ok(Decoder::Ff(FfDecoder::open(path, start_ms, end_ms).map_err(|fe| e.context(fe))?))
            }
        }
    }
    pub fn spec(&self) -> StreamSpec {
        match self {
            Decoder::Sym(d) => d.spec,
            Decoder::Ff(d) => d.spec,
        }
    }
    pub fn duration_ms(&self) -> Option<u64> {
        match self {
            Decoder::Sym(d) => d.duration_ms(),
            Decoder::Ff(d) => d.duration_ms,
        }
    }
    pub fn seek_ms(&mut self, ms: u64) -> Result<()> {
        match self {
            Decoder::Sym(d) => d.seek_ms(ms),
            Decoder::Ff(d) => d.seek_ms(ms),
        }
    }
    pub fn next_block(&mut self) -> Result<Option<Vec<i32>>> {
        match self {
            Decoder::Sym(d) => d.next_block(),
            Decoder::Ff(d) => d.next_block(),
        }
    }
}
