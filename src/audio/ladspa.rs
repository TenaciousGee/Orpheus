// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! A small LADSPA host. LADSPA is the long-standing Linux audio plugin format
//! (swh-plugins, CMT, TAP, Calf's LADSPA builds and many more). Plugins with
//! one audio input and output run once per channel; plugins with two of each
//! run as a stereo pair.

use super::dsp::PluginSlot;
use anyhow::{anyhow, bail, Result};
use std::ffi::{c_char, c_int, c_ulong, c_void, CStr};
use std::path::{Path, PathBuf};
use std::sync::Arc;

type Data = f32;
type Handle = *mut c_void;

const PORT_INPUT: c_int = 0x1;
const PORT_OUTPUT: c_int = 0x2;
const PORT_CONTROL: c_int = 0x4;
const PORT_AUDIO: c_int = 0x8;

const HINT_BOUNDED_BELOW: c_int = 0x1;
const HINT_BOUNDED_ABOVE: c_int = 0x2;
const HINT_TOGGLED: c_int = 0x4;
const HINT_SAMPLE_RATE: c_int = 0x8;
const HINT_LOGARITHMIC: c_int = 0x10;
const HINT_INTEGER: c_int = 0x20;
const HINT_DEFAULT_MASK: c_int = 0x3C0;
// Default-value hints, from ladspa.h (LADSPA_HINT_DEFAULT_*). "Low",
// "middle" and "high" are a quarter, half and three quarters of the way
// between the bounds (on a log scale for logarithmic controls).
const HINT_DEFAULT_MINIMUM: i32 = 0x40;
const HINT_DEFAULT_LOW: i32 = 0x80;
const HINT_DEFAULT_MIDDLE: i32 = 0xC0;
const HINT_DEFAULT_HIGH: i32 = 0x100;
const HINT_DEFAULT_MAXIMUM: i32 = 0x140;
const HINT_DEFAULT_0: i32 = 0x200;
const HINT_DEFAULT_1: i32 = 0x240;
const HINT_DEFAULT_100: i32 = 0x280;
const HINT_DEFAULT_440: i32 = 0x2C0;
/// Some ranges scale with the sample rate; listing plugins uses this one
/// (the real rate applies once a plugin runs).
const DESCRIBE_AT_RATE_HZ: f32 = 48_000.0;

#[repr(C)]
struct RangeHint {
    hint: c_int,
    lower: Data,
    upper: Data,
}

#[repr(C)]
struct Descriptor {
    unique_id: c_ulong,
    label: *const c_char,
    properties: c_int,
    name: *const c_char,
    maker: *const c_char,
    copyright: *const c_char,
    port_count: c_ulong,
    port_descriptors: *const c_int,
    port_names: *const *const c_char,
    port_range_hints: *const RangeHint,
    implementation_data: *mut c_void,
    instantiate: Option<unsafe extern "C" fn(*const Descriptor, c_ulong) -> Handle>,
    connect_port: Option<unsafe extern "C" fn(Handle, c_ulong, *mut Data)>,
    activate: Option<unsafe extern "C" fn(Handle)>,
    run: Option<unsafe extern "C" fn(Handle, c_ulong)>,
    run_adding: Option<unsafe extern "C" fn(Handle, c_ulong)>,
    set_run_adding_gain: Option<unsafe extern "C" fn(Handle, Data)>,
    deactivate: Option<unsafe extern "C" fn(Handle)>,
    cleanup: Option<unsafe extern "C" fn(Handle)>,
}

type DescriptorFn = unsafe extern "C" fn(c_ulong) -> *const Descriptor;

/// One adjustable setting of a plugin.
#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    pub name: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub toggle: bool,
    pub integer: bool,
    pub log: bool,
}

/// A plugin found on the system.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginInfo {
    pub path: String,
    pub label: String,
    pub name: String,
    pub maker: String,
    pub audio_in: usize,
    pub audio_out: usize,
    pub controls: Vec<Control>,
}

impl PluginInfo {
    /// Only effects we can run: mono (1 in, 1 out) or stereo (2 in, 2 out).
    pub fn usable(&self) -> bool {
        (self.audio_in == 1 && self.audio_out == 1) || (self.audio_in == 2 && self.audio_out == 2)
    }
}

fn cstr(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }
}

fn search_dirs() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::env::var("LADSPA_PATH").ok().map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    if let Some(h) = std::env::var_os("HOME") {
        v.push(PathBuf::from(h).join(".ladspa"));
    }
    for d in [
        "/usr/lib/ladspa",
        // Flatpak: plugins bundled with the app.
        "/app/lib/ladspa",
        "/usr/lib64/ladspa",
        "/usr/local/lib/ladspa",
        "/usr/lib/x86_64-linux-gnu/ladspa",
        "/usr/lib/aarch64-linux-gnu/ladspa",
    ] {
        v.push(PathBuf::from(d));
    }
    v.dedup();
    v
}

fn open(path: &Path) -> Result<(Arc<libloading::Library>, DescriptorFn)> {
    let lib = unsafe { libloading::Library::new(path) }?;
    let f: DescriptorFn = unsafe { *lib.get::<DescriptorFn>(b"ladspa_descriptor\0")? };
    Ok((Arc::new(lib), f))
}

fn controls_of(d: &Descriptor, rate: f32) -> (usize, usize, Vec<Control>) {
    let (mut ai, mut ao, mut ctl) = (0, 0, Vec::new());
    for p in 0..d.port_count as usize {
        let pd = unsafe { *d.port_descriptors.add(p) };
        if pd & PORT_AUDIO != 0 {
            if pd & PORT_INPUT != 0 {
                ai += 1;
            } else if pd & PORT_OUTPUT != 0 {
                ao += 1;
            }
        } else if pd & PORT_CONTROL != 0 && pd & PORT_INPUT != 0 {
            let h = unsafe { &*d.port_range_hints.add(p) };
            let name = cstr(unsafe { *d.port_names.add(p) });
            ctl.push(control_from_hint(name, h, rate));
        }
    }
    (ai, ao, ctl)
}

fn control_from_hint(name: String, h: &RangeHint, rate: f32) -> Control {
    let k = if h.hint & HINT_SAMPLE_RATE != 0 { rate } else { 1.0 };
    let toggle = h.hint & HINT_TOGGLED != 0;
    let mut min = if h.hint & HINT_BOUNDED_BELOW != 0 { h.lower * k } else { 0.0 };
    let mut max = if h.hint & HINT_BOUNDED_ABOVE != 0 { h.upper * k } else { min.max(0.0) + 1.0 };
    if toggle {
        min = 0.0;
        max = 1.0;
    }
    if max < min {
        std::mem::swap(&mut min, &mut max);
    }
    let log = h.hint & HINT_LOGARITHMIC != 0 && min > 0.0;
    let mix = |t: f32| if log { (min.ln() * (1.0 - t) + max.ln() * t).exp() } else { min * (1.0 - t) + max * t };
    let default = match h.hint & HINT_DEFAULT_MASK {
        HINT_DEFAULT_MINIMUM => min,
        HINT_DEFAULT_LOW => mix(0.25),
        HINT_DEFAULT_MIDDLE => mix(0.5),
        HINT_DEFAULT_HIGH => mix(0.75),
        HINT_DEFAULT_MAXIMUM => max,
        HINT_DEFAULT_0 => 0.0,
        HINT_DEFAULT_1 => 1.0,
        HINT_DEFAULT_100 => 100.0,
        HINT_DEFAULT_440 => 440.0,
        _ => {
            if min <= 0.0 && max >= 0.0 {
                0.0
            } else {
                min
            }
        }
    };
    Control { name, min, max, default: default.clamp(min, max), toggle, integer: h.hint & HINT_INTEGER != 0, log }
}

/// Every plugin in the usual LADSPA folders (sorted by name).
pub fn scan() -> Vec<PluginInfo> {
    let mut out = Vec::new();
    for dir in search_dirs() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("so") {
                continue;
            }
            let Ok((_lib, f)) = open(&p) else { continue };
            for i in 0..1024 {
                let d = unsafe { f(i) };
                if d.is_null() {
                    break;
                }
                let d = unsafe { &*d };
                let (ai, ao, controls) = controls_of(d, DESCRIBE_AT_RATE_HZ);
                out.push(PluginInfo {
                    path: p.to_string_lossy().into_owned(),
                    label: cstr(d.label),
                    name: cstr(d.name),
                    maker: cstr(d.maker),
                    audio_in: ai,
                    audio_out: ao,
                    controls,
                });
            }
        }
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out.dedup_by(|a, b| a.label == b.label && a.name == b.name);
    out
}

/// Describe one plugin (for its controls), from its file and label.
pub fn describe(path: &str, label: &str) -> Option<PluginInfo> {
    let (_lib, f) = open(Path::new(path)).ok()?;
    for i in 0..1024 {
        let d = unsafe { f(i) };
        if d.is_null() {
            break;
        }
        let d = unsafe { &*d };
        if cstr(d.label) == label {
            let (ai, ao, controls) = controls_of(d, DESCRIBE_AT_RATE_HZ);
            return Some(PluginInfo {
                path: path.into(),
                label: label.into(),
                name: cstr(d.name),
                maker: cstr(d.maker),
                audio_in: ai,
                audio_out: ao,
                controls,
            });
        }
    }
    None
}

/// A running plugin: one handle per channel (mono plugins) or one stereo handle.
pub struct Instance {
    _lib: Arc<libloading::Library>,
    desc: *const Descriptor,
    handles: Vec<Handle>,
    stereo: bool,
    audio_in: Vec<usize>,
    audio_out: Vec<usize>,
    /// Control values live here; their addresses are given to the plugin,
    /// which reads them through those pointers (so Rust never does).
    #[allow(dead_code)]
    controls: Box<[Data]>,
    /// Output control ports (meters etc.) still need somewhere to write.
    #[allow(dead_code)]
    sinks: Box<[Data]>,
    inbuf: Vec<Vec<Data>>,
    outbuf: Vec<Vec<Data>>,
}

// The plugin is only ever used from the audio thread that created it.
unsafe impl Send for Instance {}

const BLOCK: usize = 4096;

impl Instance {
    /// Load and start a plugin for this rate and channel count (one instance per channel for mono plugins).
    pub fn new(slot: &PluginSlot, rate: u32, channels: usize) -> Result<Instance> {
        let (lib, f) = open(Path::new(&slot.path))?;
        let mut found = std::ptr::null();
        for i in 0..1024 {
            let d = unsafe { f(i) };
            if d.is_null() {
                break;
            }
            if cstr(unsafe { (*d).label }) == slot.label {
                found = d;
                break;
            }
        }
        if found.is_null() {
            bail!("plugin {} not found in {}", slot.label, slot.path);
        }
        let d = unsafe { &*found };
        let (mut audio_in, mut audio_out, mut ctl_ports, mut out_ctl) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for p in 0..d.port_count as usize {
            let pd = unsafe { *d.port_descriptors.add(p) };
            match (pd & PORT_AUDIO != 0, pd & PORT_INPUT != 0) {
                (true, true) => audio_in.push(p),
                (true, false) => audio_out.push(p),
                (false, true) => ctl_ports.push(p),
                (false, false) => out_ctl.push(p),
            }
        }
        let stereo = audio_in.len() == 2 && audio_out.len() == 2;
        if !(stereo || (audio_in.len() == 1 && audio_out.len() == 1)) {
            bail!("only mono and stereo effects are supported");
        }
        let (_, _, info) = controls_of(d, rate as f32);
        let mut controls: Box<[Data]> = info.iter().map(|c| c.default).collect();
        for (i, v) in slot.controls.iter().enumerate().take(controls.len()) {
            let c = &info[i];
            controls[i] = v.clamp(c.min, c.max);
        }
        let mut sinks: Box<[Data]> = vec![0.0; out_ctl.len()].into_boxed_slice();
        let n_handles = if stereo { 1 } else { channels.max(1) };
        let (instantiate, connect) =
            (d.instantiate.ok_or_else(|| anyhow!("no instantiate"))?, d.connect_port.ok_or_else(|| anyhow!("no connect_port"))?);
        // `run` is looked up again on every block; check now that it exists,
        // so a broken plugin is refused when it's added rather than later.
        d.run.ok_or_else(|| anyhow!("no run"))?;
        let mut handles = Vec::new();
        for _ in 0..n_handles {
            let h = unsafe { instantiate(found, rate as c_ulong) };
            if h.is_null() {
                bail!("the plugin could not start");
            }
            for (i, &p) in ctl_ports.iter().enumerate() {
                unsafe { connect(h, p as c_ulong, controls.as_mut_ptr().add(i)) };
            }
            for (i, &p) in out_ctl.iter().enumerate() {
                unsafe { connect(h, p as c_ulong, sinks.as_mut_ptr().add(i)) };
            }
            if let Some(a) = d.activate {
                unsafe { a(h) };
            }
            handles.push(h);
        }
        let n_bufs = if stereo { 2 } else { 1 };
        Ok(Instance {
            _lib: lib,
            desc: found,
            handles,
            stereo,
            audio_in,
            audio_out,
            controls,
            sinks,
            inbuf: vec![vec![0.0; BLOCK]; n_bufs],
            outbuf: vec![vec![0.0; BLOCK]; n_bufs],
        })
    }

    /// Process planar audio in place.
    #[allow(clippy::needless_range_loop, reason = "the index walks several per-channel arrays in step")]
    pub fn run(&mut self, planes: &mut [Vec<f32>]) {
        let d = unsafe { &*self.desc };
        let (Some(connect), Some(run)) = (d.connect_port, d.run) else { return };
        let frames = planes.first().map(|p| p.len()).unwrap_or(0);
        let mut start = 0;
        while start < frames {
            let n = (frames - start).min(BLOCK);
            if self.stereo {
                if planes.len() < 2 {
                    return;
                }
                let h = self.handles[0];
                for k in 0..2 {
                    self.inbuf[k][..n].copy_from_slice(&planes[k][start..start + n]);
                    unsafe {
                        connect(h, self.audio_in[k] as c_ulong, self.inbuf[k].as_mut_ptr());
                        connect(h, self.audio_out[k] as c_ulong, self.outbuf[k].as_mut_ptr());
                    }
                }
                unsafe { run(h, n as c_ulong) };
                for k in 0..2 {
                    planes[k][start..start + n].copy_from_slice(&self.outbuf[k][..n]);
                }
            } else {
                for (c, &h) in self.handles.iter().enumerate() {
                    let Some(plane) = planes.get_mut(c) else { break };
                    self.inbuf[0][..n].copy_from_slice(&plane[start..start + n]);
                    unsafe {
                        connect(h, self.audio_in[0] as c_ulong, self.inbuf[0].as_mut_ptr());
                        connect(h, self.audio_out[0] as c_ulong, self.outbuf[0].as_mut_ptr());
                        run(h, n as c_ulong);
                    }
                    plane[start..start + n].copy_from_slice(&self.outbuf[0][..n]);
                }
            }
            start += n;
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let d = unsafe { &*self.desc };
        for &h in &self.handles {
            unsafe {
                if let Some(f) = d.deactivate {
                    f(h);
                }
                if let Some(f) = d.cleanup {
                    f(h);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_values_follow_the_hints() {
        let h = RangeHint { hint: HINT_BOUNDED_BELOW | HINT_BOUNDED_ABOVE | 0xC0, lower: -12.0, upper: 12.0 };
        assert_eq!(control_from_hint("Gain".into(), &h, 48000.0).default, 0.0);
        let h = RangeHint { hint: HINT_BOUNDED_BELOW | HINT_BOUNDED_ABOVE | HINT_LOGARITHMIC | 0xC0, lower: 20.0, upper: 20000.0 };
        let c = control_from_hint("Freq".into(), &h, 48000.0);
        assert!((c.default - 632.46).abs() < 1.0, "{}", c.default);
    }

    /// Runs a real plugin when one is installed (e.g. swh-plugins' "amp").
    #[test]
    fn runs_an_installed_plugin_if_present() {
        let plugins = scan();
        let Some(p) = plugins.iter().find(|p| p.usable() && p.controls.len() == 1 && p.name.to_lowercase().contains("amplifier")) else {
            return;
        };
        let slot = PluginSlot { enabled: true, path: p.path.clone(), label: p.label.clone(), name: p.name.clone(), controls: vec![] };
        let mut inst = Instance::new(&slot, 44100, 2).expect("instantiate");
        let mut planes = vec![vec![0.25f32; 10_000], vec![-0.25f32; 10_000]];
        inst.run(&mut planes);
        assert!(planes[0].iter().all(|x| x.is_finite()));
    }
}
