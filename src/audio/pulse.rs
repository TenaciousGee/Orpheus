// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 The Orpheus contributors

//! Listing PulseAudio (and PipeWire's pulse server) outputs through libpulse
//! directly, for when the `pactl` program isn't there, as inside a Flatpak.
//! libpulse is loaded at run time, so it's never a build requirement.

use super::devices::OutDevice;
use std::ffi::{c_char, c_int, c_void, CStr};
use std::time::{Duration, Instant};

const CONTEXT_READY: c_int = 4;
const CONTEXT_FAILED: c_int = 5;
const CONTEXT_TERMINATED: c_int = 6;
const OPERATION_RUNNING: c_int = 0;
/// A server that hasn't answered by then isn't going to.
const REPLY_TIMEOUT_MS: u64 = 2000;
/// Pause between polls of the (non-blocking) main loop.
const POLL_INTERVAL_MS: u64 = 2;
/// Our name in the server's client list.
const CLIENT_NAME: &std::ffi::CStr = c"Orpheus";

/// The start of `pa_sink_info`: only these fields are read.
#[repr(C)]
struct SinkInfo {
    name: *const c_char,
    index: u32,
    description: *const c_char,
}

type SinkCb = extern "C" fn(*mut c_void, *const SinkInfo, c_int, *mut c_void);

extern "C" fn on_sink(_c: *mut c_void, info: *const SinkInfo, eol: c_int, user: *mut c_void) {
    if eol != 0 || info.is_null() || user.is_null() {
        return;
    }
    let out = unsafe { &mut *(user as *mut Vec<OutDevice>) };
    let s = |p: *const c_char| if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() };
    let info = unsafe { &*info };
    let id = s(info.name);
    if id.is_empty() {
        return;
    }
    let name = s(info.description);
    out.push(OutDevice { name: if name.is_empty() { id.clone() } else { name }, detail: id.clone(), id });
}

/// The server's sinks (outputs), or an empty list if libpulse or the server
/// isn't available.
pub fn sinks() -> Vec<OutDevice> {
    unsafe { list().unwrap_or_default() }
}

unsafe fn list() -> Option<Vec<OutDevice>> {
    let lib = ["libpulse.so.0", "libpulse.so"].iter().find_map(|n| libloading::Library::new(n).ok())?;
    macro_rules! f {
        ($n:literal, $t:ty) => {
            *lib.get::<$t>(concat!($n, "\0").as_bytes()).ok()?
        };
    }
    let ml_new = f!("pa_mainloop_new", unsafe extern "C" fn() -> *mut c_void);
    let ml_api = f!("pa_mainloop_get_api", unsafe extern "C" fn(*mut c_void) -> *mut c_void);
    let ml_iter = f!("pa_mainloop_iterate", unsafe extern "C" fn(*mut c_void, c_int, *mut c_int) -> c_int);
    let ml_free = f!("pa_mainloop_free", unsafe extern "C" fn(*mut c_void));
    let ctx_new = f!("pa_context_new", unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void);
    let ctx_connect = f!("pa_context_connect", unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *const c_void) -> c_int);
    let ctx_state = f!("pa_context_get_state", unsafe extern "C" fn(*mut c_void) -> c_int);
    let ctx_disconnect = f!("pa_context_disconnect", unsafe extern "C" fn(*mut c_void));
    let ctx_unref = f!("pa_context_unref", unsafe extern "C" fn(*mut c_void));
    let get_sinks = f!("pa_context_get_sink_info_list", unsafe extern "C" fn(*mut c_void, SinkCb, *mut c_void) -> *mut c_void);
    let op_state = f!("pa_operation_get_state", unsafe extern "C" fn(*mut c_void) -> c_int);
    let op_unref = f!("pa_operation_unref", unsafe extern "C" fn(*mut c_void));

    let ml = ml_new();
    if ml.is_null() {
        return None;
    }
    let ctx = ctx_new(ml_api(ml), CLIENT_NAME.as_ptr());
    let mut out: Vec<OutDevice> = Vec::new();
    let deadline = Instant::now() + Duration::from_millis(REPLY_TIMEOUT_MS);
    // Step the loop without blocking, so a server that never answers can't hang us.
    let step = || {
        if ml_iter(ml, 0, std::ptr::null_mut()) == 0 {
            std::thread::sleep(Duration::from_millis(POLL_INTERVAL_MS));
        }
    };
    let mut ok = false;
    if !ctx.is_null() && ctx_connect(ctx, std::ptr::null(), 0, std::ptr::null()) >= 0 {
        loop {
            let st = ctx_state(ctx);
            if st == CONTEXT_READY {
                ok = true;
                break;
            }
            if st == CONTEXT_FAILED || st == CONTEXT_TERMINATED || Instant::now() > deadline {
                break;
            }
            step();
        }
    }
    if ok {
        let op = get_sinks(ctx, on_sink, &mut out as *mut Vec<OutDevice> as *mut c_void);
        if !op.is_null() {
            while op_state(op) == OPERATION_RUNNING && Instant::now() < deadline {
                step();
            }
            op_unref(op);
        }
    }
    if !ctx.is_null() {
        ctx_disconnect(ctx);
        ctx_unref(ctx);
    }
    ml_free(ml);
    Some(out)
}

#[cfg(test)]
mod tests {
    /// Needs a running PulseAudio or PipeWire server (ORPHEUS_PULSE_TEST=1).
    #[test]
    #[ignore]
    fn lists_the_same_sinks_as_pactl() {
        if std::env::var("ORPHEUS_PULSE_TEST").is_err() {
            return;
        }
        let native = super::sinks();
        let via_pactl = super::super::devices::pulse_sinks_pactl();
        eprintln!("libpulse: {:?}", native.iter().map(|d| (&d.id, &d.name)).collect::<Vec<_>>());
        assert!(!native.is_empty());
        assert_eq!(
            native.iter().map(|d| (&d.id, &d.name)).collect::<Vec<_>>(),
            via_pactl.iter().map(|d| (&d.id, &d.name)).collect::<Vec<_>>()
        );
    }
}
