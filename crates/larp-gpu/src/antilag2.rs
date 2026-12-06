//! AMD Radeon Anti-Lag 2, ported from SAS ReVIctory: the driver holds each
//! new frame of the title back until just before the card can take it, so
//! the controls are read later and what they do reaches the screen sooner.
//! AMD's counterpart of [`crate::reflex`], with its own setting (the menu's
//! "AMD Anti-Lag 2", `anti_lag`; off by default; `SAS_ANTILAG2` sets it too).
//!
//! The delay is asked for once per frame of the title, as the SDK wants,
//! where the frame begins: [`crate::frame`]'s origin wait, before the title
//! reads its controls (where SAS ReVIctory called it). Called at the game
//! tick instead (2026-12-06) it held ticks 25-50 ms each on an RDNA 4 card
//! and halved the frame rate: the ticks do not follow the presents.
//! `SAS_ANTILAG2_FPS=<n>` also caps the frame rate in the driver (0 or
//! unset: no cap).
//!
//! From AMD's Anti-Lag 2 SDK (`ffx_antilag2_dx12.h`, MIT,
//! github.com/GPUOpen-LibrariesAndSDKs/AntiLag2-SDK): the driver's
//! `IAmdExtAntiLagApi` from `amdxc64.dll` (`AmdExtD3DCreateInterface`), set
//! up with the host device once, then called once per frame.
//!
//! Only on AMD cards with a driver that has it (Adrenalin 24.7.1 or later,
//! RDNA 1 and later); elsewhere the menu says why and it does nothing.

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
use windows::core::{GUID, HRESULT, Interface, s};

/// `IAmdExtAntiLagApi` (the driver's interface).
const IID_ANTI_LAG_API: GUID = GUID::from_u128(0x44085fbe_e839_40c5_bf38_0ebc5ab4d0a6);

const MODE_ENABLED: u32 = 1;
const MODE_DISABLED: u32 = 2;

/// `APIData_v1`: the state (on / off, frame cap).
#[repr(C)]
struct ApiDataV1 {
    size: u32,
    version: u32,
    mode: u32,
    control: *const u8,
    control_len: u32,
    max_fps: u32,
}
const _: () = assert!(size_of::<ApiDataV1>() == 32);

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Untried,
    /// The driver's interface, and the mode last given to it (on, frame cap).
    Ready { api: usize, on: bool, max_fps: u32 },
    /// Why not (for the menu).
    Unavailable(&'static str),
}

static STATE: Mutex<State> = Mutex::new(State::Untried);
/// Whether the setting asks for it.
static WANTED: AtomicBool = AtomicBool::new(false);
/// Whether the driver has it on now.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Ticks it held back, and the time it held them in all (us).
static HELD: AtomicU64 = AtomicU64::new(0);
static HELD_US: AtomicU64 = AtomicU64::new(0);

/// The setting: on or off, from any thread at any time (taken at the next
/// frame of the title).
pub fn ask(on: bool) {
    WANTED.store(on, Ordering::Relaxed);
}

fn max_fps() -> u32 {
    static FPS: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *FPS.get_or_init(|| {
        std::env::var("SAS_ANTILAG2_FPS").ok().and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(0).min(1000)
    })
}

/// Whether Anti-Lag 2 is on now.
pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

/// For the settings menu: how it stands, empty with nothing to say.
pub fn status() -> String {
    let wanted = WANTED.load(Ordering::Relaxed);
    match *STATE.lock().unwrap_or_else(|e| e.into_inner()) {
        State::Unavailable(why) if wanted => format!("Not there: {why}."),
        State::Ready { on: true, max_fps: 0, .. } if wanted && active() => "On: each frame starts as late as the card allows.".to_owned(),
        State::Ready { on: true, max_fps, .. } if wanted && active() => format!("On, capped at {max_fps} fps by the driver."),
        _ if wanted => "Taken at the next frame.".to_owned(),
        _ => String::new(),
    }
}

type UpdateFn = unsafe extern "system" fn(*mut c_void, *const c_void) -> HRESULT;
type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;

/// The interface's `UpdateAntiLagState` (after IUnknown's three).
///
/// # Safety
/// `api` is the live interface.
unsafe fn update_state(api: *mut c_void, data: *const c_void) -> HRESULT {
    // SAFETY: by the caller; the vtable's fourth entry.
    unsafe {
        let vtable = *(api as *const *const usize);
        let f: UpdateFn = std::mem::transmute(*vtable.add(3));
        f(api, data)
    }
}

/// # Safety
/// `api` is the live interface.
unsafe fn give(api: usize, on: bool, max_fps: u32) -> HRESULT {
    let data = ApiDataV1 {
        size: size_of::<ApiDataV1>() as u32,
        version: 1,
        mode: if on { MODE_ENABLED } else { MODE_DISABLED },
        control: std::ptr::null(),
        control_len: 0,
        max_fps: if on { max_fps } else { 0 },
    };
    // SAFETY: by the caller, and a v1 state.
    unsafe { update_state(api as *mut c_void, (&raw const data).cast()) }
}

/// Sets the interface up with the host device (once).
fn init() -> State {
    let Some(host) = crate::host::host() else { return State::Untried };
    // SAFETY: only reads a module the driver loaded already, and calls its
    // documented export with the live host device.
    unsafe {
        let Ok(module) = GetModuleHandleA(s!("amdxc64.dll")) else {
            tracing::info!("AMD Anti-Lag 2: not an AMD driver (no amdxc64.dll); off");
            return State::Unavailable("not an AMD card's driver");
        };
        let Some(create) = GetProcAddress(module, s!("AmdExtD3DCreateInterface")) else {
            tracing::info!("AMD Anti-Lag 2: the driver has no AmdExtD3DCreateInterface; off");
            return State::Unavailable("the driver has no AMD extensions");
        };
        type Create = unsafe extern "C" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;
        let create: Create = std::mem::transmute(create);
        let mut api: *mut c_void = std::ptr::null_mut();
        let hr = create(host.device.as_raw(), &IID_ANTI_LAG_API, &mut api);
        if hr.is_err() || api.is_null() {
            tracing::info!(
                hr = format_args!("{:#010x}", hr.0 as u32),
                "AMD Anti-Lag 2: the driver does not offer it (Adrenalin 24.7.1+ on RDNA 1+ needed); off"
            );
            return State::Unavailable("the driver does not offer it (Adrenalin 24.7.1 or later, RX 5000 or later)");
        }
        let hr = give(api as usize, false, 0);
        if hr.is_err() {
            let vtable = *(api as *const *const usize);
            let release: ReleaseFn = std::mem::transmute(*vtable.add(2));
            release(api);
            tracing::info!(hr = format_args!("{:#010x}", hr.0 as u32), "AMD Anti-Lag 2: the driver refused its first state; off");
            return State::Unavailable("the driver refused it");
        }
        State::Ready { api: api as usize, on: false, max_fps: 0 }
    }
}

/// A frame of the title begins (the origin wait), before it reads its
/// controls: while the setting asks for it the driver may hold it back here.
pub(crate) fn frame_begins() {
    let wanted = WANTED.load(Ordering::Relaxed);
    let api = {
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if *state == State::Untried {
            if !wanted {
                return;
            }
            *state = init();
        }
        let State::Ready { api, on, max_fps: given } = *state else { return };
        let fps = max_fps();
        if on != wanted || (wanted && given != fps) {
            // SAFETY: the live interface.
            let hr = unsafe { give(api, wanted, fps) };
            ACTIVE.store(wanted && hr.is_ok(), Ordering::Relaxed);
            if hr.is_err() {
                tracing::warn!(hr = format_args!("{:#010x}", hr.0 as u32), wanted, "AMD Anti-Lag 2: the driver refused the mode");
            } else {
                tracing::info!(on = wanted, max_fps = fps, "AMD Anti-Lag 2: each frame of the title starts as late as the card allows");
            }
            *state = State::Ready { api, on: wanted, max_fps: fps };
        }
        if !ACTIVE.load(Ordering::Relaxed) {
            return;
        }
        api
    };
    // The delay itself, outside the lock (it may sleep most of a frame).
    let _zone = larp_tracy::zone!("Anti-Lag 2: the driver's delay before the title's frame");
    let began = std::time::Instant::now();
    // SAFETY: the live interface; a null state inserts the delay.
    let _ = unsafe { update_state(api as *mut c_void, std::ptr::null()) };
    HELD.fetch_add(1, Ordering::Relaxed);
    HELD_US.fetch_add(began.elapsed().as_micros() as u64, Ordering::Relaxed);
    report();
}

/// Every 10 s: how long frames were held back on average.
fn report() {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let now = std::time::Instant::now();
    match *last {
        Some(then) if now.duration_since(then).as_secs() < 10 => {}
        Some(_) => {
            *last = Some(now);
            let n = HELD.swap(0, Ordering::Relaxed).max(1);
            let us = HELD_US.swap(0, Ordering::Relaxed);
            tracing::info!(frames = n, held_ms = format_args!("{:.2}", us as f64 / n as f64 / 1000.0), "AMD Anti-Lag 2: frames held back on average");
        }
        None => *last = Some(now),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_structures_are_the_sdks() {
        assert_eq!(std::mem::offset_of!(ApiDataV1, control), 16);
        assert_eq!(std::mem::offset_of!(ApiDataV1, max_fps), 28);
    }
}
