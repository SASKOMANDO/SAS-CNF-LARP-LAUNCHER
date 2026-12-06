//! Mouse look read raw and turned into the right stick per *title frame*
//! (`VICTORY_MOUSE_RAW=1`, with `VICTORY_KBM_GTA=1`; off by default).
//!
//! The title is a console title: it turns the right stick into a turning
//! *rate* (stick x its maximum rate x its frame time), and it reads the
//! newest reading of the pad once a frame. The older mouse stand-in polls
//! the cursor every 8 ms, recentres it (Windows pointer acceleration and
//! rounding act on that), and smooths the result over ~45 ms because the
//! title only sees one 8 ms sample of every frame. Distance turned then
//! depends on the frame rate and a flick loses most of its counts.
//!
//! Here the counts come from Raw Input (no cursor, no acceleration) and are
//! kept until the title has taken them: every poll offers the counts since
//! the title's last read divided by the time since then, so the reading
//! the title takes at the end of its frame holds exactly that frame's
//! counts over that frame's time, which the title multiplies by its frame
//! time again: the turn is the counts times a constant, at any frame rate.
//! What the stick cannot carry (over its maximum) stays kept for the next
//! frames, so a flick is turned fully, a little later.
//!
//! The title's own dead zone and response curve act on the stick as on any
//! pad: `VICTORY_MOUSE_DEADZONE` (0..0.5, default 0) lifts every value off
//! zero by that much, `VICTORY_MOUSE_CURVE` (0.5..3, default 1) raises
//! |stick| to 1/curve to undo a power curve of that exponent.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::{Duration, Instant};

/// Stick per (count a second), at sensitivity 1.0.
const STICK_PER_COUNT_PER_SEC: f32 = 1.76e-4;
/// A title read this soon after the one before does not consume anything
/// (another thread's look at the same frame).
const MIN_READ_GAP: Duration = Duration::from_millis(6);
/// The longest span counts are spread over (a stalled title does not turn
/// a whole second of movement into one frame).
const MAX_SPAN: Duration = Duration::from_millis(250);
/// The shortest, so that one poll right after a read does not divide by ~0.
const MIN_SPAN: Duration = Duration::from_millis(8);

/// What a poll offered, taken by the title's next read.
#[derive(Clone, Copy, Default)]
struct Offer {
    counts: [f32; 2],
    at: Option<Instant>,
}

pub(crate) struct Integrator {
    /// Counts not yet consumed by a title read.
    kept: [f64; 2],
    /// When the title last consumed (the span starts there).
    since: Option<Instant>,
    offer: Offer,
    /// When the title last read a pad. None or long ago: it does not read by
    /// `GetCurrentReading` (it takes callbacks, or reads rarely), and every
    /// poll consumes what the one before offered.
    read_at: Option<Instant>,
    /// Keep what the stick could not carry ([`carry`]).
    pub(crate) carry: bool,
}

impl Integrator {
    pub(crate) const fn new() -> Self {
        Integrator { kept: [0.0; 2], since: None, offer: Offer { counts: [0.0; 2], at: None }, read_at: None, carry: false }
    }

    pub(crate) fn reset(&mut self) {
        let carry = self.carry;
        *self = Self::new();
        self.carry = carry;
    }

    /// Raw counts arrived.
    pub(crate) fn add(&mut self, dx: i32, dy: i32) {
        self.kept[0] += f64::from(dx);
        self.kept[1] += f64::from(dy);
    }

    /// A poll at `now`: the stick (-1..1 each) for the counts kept since
    /// the title's last read, over the time since then, at `sens`.
    pub(crate) fn offer(&mut self, now: Instant, sens: f32) -> (f32, f32) {
        let stale = self.read_at.is_none_or(|r| now.saturating_duration_since(r) > Duration::from_millis(100));
        if stale {
            self.consume();
        }
        let since = *self.since.get_or_insert(now);
        let span = now.saturating_duration_since(since).clamp(MIN_SPAN, MAX_SPAN).as_secs_f32();
        let k = STICK_PER_COUNT_PER_SEC * sens;
        let mut out = [0.0f32; 2];
        let mut used = [0.0f32; 2];
        for i in 0..2 {
            let want = self.kept[i] as f32 / span * k;
            out[i] = want.clamp(-1.0, 1.0);
            used[i] = out[i] / k * span;
            if !self.carry {
                // What the stick cannot carry is dropped: no turning on
                // after the mouse stopped.
                self.kept[i] = f64::from(used[i]);
            }
        }
        self.offer = Offer { counts: used, at: Some(now) };
        (out[0], out[1])
    }

    /// The title read a pad at `now`: what the last poll offered is taken
    /// (what the stick could not carry stays) and the next span starts where
    /// that poll was.
    pub(crate) fn title_read(&mut self, now: Instant) {
        let first = self.read_at.is_none();
        self.read_at = Some(now);
        if first {
            // Start counting from here: what came before is not a frame's.
            self.kept = [0.0; 2];
            self.since = Some(now);
            self.offer = Offer::default();
            return;
        }
        if self.since.is_some_and(|s| now.saturating_duration_since(s) < MIN_READ_GAP) {
            return;
        }
        self.consume();
    }

    /// Takes what the last poll offered (what the stick could not carry
    /// stays) and starts the next span where that poll was.
    fn consume(&mut self) {
        let Some(at) = self.offer.at else {
            return;
        };
        self.kept[0] -= f64::from(self.offer.counts[0]);
        self.kept[1] -= f64::from(self.offer.counts[1]);
        self.since = Some(at);
        self.offer = Offer::default();
    }
}

static STATE: Mutex<Integrator> = Mutex::new(Integrator::new());
static ASKED: AtomicBool = AtomicBool::new(false);
/// The wheel's turn since the last [`take_wheel`], in notches (up: more).
static WHEEL: AtomicI32 = AtomicI32::new(0);

/// The wheel's notches since the last call (up positive).
pub(crate) fn take_wheel() -> i32 {
    WHEEL.swap(0, Ordering::Relaxed)
}

fn state() -> std::sync::MutexGuard<'static, Integrator> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether `VICTORY_MOUSE_RAW=1` and the raw reader runs.
pub(crate) fn on() -> bool {
    ASKED.load(Ordering::Relaxed)
}

/// `value` lifted off zero by `deadzone` and raised to `1 / curve`.
pub(crate) fn shaped(value: f32, deadzone: f32, curve: f32) -> f32 {
    if value == 0.0 {
        return 0.0;
    }
    let magnitude = value.abs().clamp(0.0, 1.0).powf(1.0 / curve);
    value.signum() * (deadzone + (1.0 - deadzone) * magnitude).clamp(0.0, 1.0)
}

fn env_f32(name: &str, range: std::ops::RangeInclusive<f32>, default: f32) -> f32 {
    std::env::var(name)
        .ok()
        .and_then(|s| s.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite() && range.contains(v))
        .unwrap_or(default)
}

/// `VICTORY_MOUSE_CARRY=1`: keep what the stick could not carry for the
/// next frames (the full distance, turned late) instead of dropping it.
pub(crate) fn carry() -> bool {
    static V: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var_os("VICTORY_MOUSE_CARRY").is_some_and(|v| v == "1"));
    *V
}

pub(crate) fn deadzone() -> f32 {
    static V: std::sync::LazyLock<f32> = std::sync::LazyLock::new(|| env_f32("VICTORY_MOUSE_DEADZONE", 0.0..=0.5, 0.0));
    *V
}

pub(crate) fn curve() -> f32 {
    static V: std::sync::LazyLock<f32> = std::sync::LazyLock::new(|| env_f32("VICTORY_MOUSE_CURVE", 0.5..=3.0, 1.0));
    *V
}

/// The stick for this poll, shaped; `invert_y` as in the older path.
pub(crate) fn poll(sens: f32, invert_y: bool) -> (f32, f32) {
    let (x, y) = state().offer(Instant::now(), sens);
    let y = if invert_y { y } else { -y };
    // The title takes a per-axis dead zone (0.2, rescaled) of its pad report
    // after a radial one of its settings: lift in the reverse order.
    let (x, y) = (shaped(x, deadzone(), curve()), shaped(y, deadzone(), curve()));
    radial_lift(x, y, game_deadzone())
}

/// `(x, y)` moved out from zero by `dz` along its direction (the inverse of
/// a radial dead zone `dz` with a linear rescale).
pub(crate) fn radial_lift(x: f32, y: f32, dz: f32) -> (f32, f32) {
    let m = x.hypot(y);
    if m == 0.0 || dz <= 0.0 {
        return (x, y);
    }
    let lifted = (dz + (1.0 - dz) * m.min(1.0)).min(1.0);
    (x / m * lifted, y / m * lifted)
}

/// `VICTORY_MOUSE_GAME_DZ` (0..0.5, default 0): the title's own radial dead
/// zone of the right stick, cancelled the same way.
pub(crate) fn game_deadzone() -> f32 {
    static V: std::sync::LazyLock<f32> = std::sync::LazyLock::new(|| env_f32("VICTORY_MOUSE_GAME_DZ", 0.0..=0.5, 0.0));
    *V
}

/// The title took a pad reading.
pub(crate) fn title_read() {
    if on() {
        state().title_read(Instant::now());
    }
}

/// Counts to forget (mouse look unlocked, focus lost).
pub(crate) fn reset() {
    state().reset();
}

/// Whether the raw reader runs: as `VICTORY_MOUSE_RAW` says when it is set,
/// else whenever the direct mouse camera is asked (the launcher's Controls
/// tab, controls.ini). That camera turns only by this reader's movement
/// (`cam_mouse::add`), so without it the mouse did nothing from the launcher.
#[cfg(windows)]
fn asked() -> bool {
    match std::env::var("VICTORY_MOUSE_RAW") {
        Ok(v) => matches!(v.trim(), "1" | "on" | "true"),
        Err(_) => larp_loader::cam_mouse::asked(),
    }
}

/// Starts the raw reader if asked ([`asked`]).
#[cfg(windows)]
pub(crate) fn start_if_asked() {
    use std::sync::Once;
    static START: Once = Once::new();
    if !asked() {
        return;
    }
    state().carry = carry();
    START.call_once(|| {
        let spawned = std::thread::Builder::new().name("sas-raw-mouse".into()).spawn(|| {
            if windows::run() {
                ASKED.store(true, Ordering::Relaxed);
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "raw mouse: no thread");
        }
        // The thread flips ASKED once its device is registered; wait a moment
        // so that the first polls already know.
        for _ in 0..50 {
            if on() {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    });
}

#[cfg(windows)]
mod windows {
    use std::ptr::null;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::UI::Input::{
        GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT, RIDEV_INPUTSINK,
        RegisterRawInputDevices,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GWLP_WNDPROC, GetMessageW, HWND_MESSAGE, MSG,
        SetWindowLongPtrW, TranslateMessage, WM_INPUT,
    };

    const RIM_TYPEMOUSE: u32 = 0;
    const MOUSE_MOVE_ABSOLUTE: u16 = 1;
    const RI_MOUSE_WHEEL: u16 = 0x0400;

    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if msg == WM_INPUT {
            let mut raw: RAWINPUT = unsafe { std::mem::zeroed() };
            let mut size = size_of::<RAWINPUT>() as u32;
            // SAFETY: `raw` has room for `size` bytes; the handle is the message's.
            let got = unsafe {
                GetRawInputData(
                    lparam as HRAWINPUT,
                    RID_INPUT,
                    (&mut raw as *mut RAWINPUT).cast(),
                    &mut size,
                    size_of::<RAWINPUTHEADER>() as u32,
                )
            };
            if got != u32::MAX && raw.header.dwType == RIM_TYPEMOUSE {
                // SAFETY: a mouse input fills the `mouse` member.
                let mouse = unsafe { raw.data.mouse };
                // SAFETY: the button flags and data of the same mouse input.
                let (flags, data) = unsafe { (mouse.Anonymous.Anonymous.usButtonFlags, mouse.Anonymous.Anonymous.usButtonData) };
                if flags & RI_MOUSE_WHEEL != 0 {
                    // 120 a notch; up positive.
                    let notches = i32::from(data as i16) / 120;
                    super::WHEEL.fetch_add(if notches == 0 { i32::from(data as i16).signum() } else { notches }, std::sync::atomic::Ordering::Relaxed);
                }
                if mouse.usFlags & MOUSE_MOVE_ABSOLUTE == 0 && (mouse.lLastX != 0 || mouse.lLastY != 0) {
                    super::state().add(mouse.lLastX, mouse.lLastY);
                    larp_loader::cam_mouse::add(mouse.lLastX, mouse.lLastY);
                }
            }
        }
        // SAFETY: the default procedure of the same message.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    /// Makes the message window, registers the mouse and pumps messages;
    /// `false` if it could not start (the pump then never runs).
    pub(super) fn run() -> bool {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: a message-only window of the system's own STATIC class,
        // owned by this thread, whose procedure is replaced below.
        let hwnd = unsafe {
            CreateWindowExW(0, class.as_ptr(), null(), 0, 0, 0, 0, 0, HWND_MESSAGE, std::ptr::null_mut(), std::ptr::null_mut(), null())
        };
        if hwnd.is_null() {
            tracing::warn!("raw mouse: no window");
            return false;
        }
        // SAFETY: our own window; the procedure has the signature it expects.
        unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, proc as *const () as usize as isize) };
        let device = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd };
        // SAFETY: one valid device description.
        if unsafe { RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32) } == 0 {
            tracing::warn!("raw mouse: RegisterRawInputDevices failed");
            return false;
        }
        tracing::info!("raw mouse: reading the mouse by Raw Input (VICTORY_MOUSE_RAW)");
        super::ASKED.store(true, std::sync::atomic::Ordering::Relaxed);
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        // SAFETY: the standard pump of this thread's own window.
        while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: u64, base: Instant) -> Instant {
        base + Duration::from_millis(ms)
    }

    #[test]
    fn a_frame_reads_its_counts_over_its_time_whatever_the_frame_rate() {
        // The same ~625 counts a second, read by the title every 16, 33 and
        // 50 ms: the stick the title takes is the same.
        for frame_ms in [16u64, 33, 50] {
            let base = Instant::now();
            let mut i = Integrator::new();
            i.title_read(at(0, base)); // the title's first read starts the count
            let mut t = 0;
            for frame in 1..=6u64 {
                let end = frame * frame_ms;
                let mut seen = (0.0, 0.0);
                while t + 8 <= end {
                    t += 8;
                    i.add(5, 0);
                    seen = i.offer(at(t, base), 1.0);
                }
                i.title_read(at(t, base));
                if frame >= 2 {
                    assert!((seen.0 - 0.11).abs() < 0.02, "frame {frame_ms} ms, frame {frame}: {seen:?}");
                }
            }
        }
    }

    #[test]
    fn without_title_reads_every_poll_stands_alone() {
        let base = Instant::now();
        let mut i = Integrator::new();
        let mut last = (0.0, 0.0);
        for k in 1..=40u64 {
            i.add(5, 0);
            last = i.offer(at(k * 8, base), 1.0);
        }
        assert!((last.0 - 0.11).abs() < 0.02, "{last:?}");
    }

    #[test]
    fn what_the_stick_cannot_carry_is_kept_for_later() {
        let base = Instant::now();
        let mut i = Integrator::new();
        i.carry = true;
        i.title_read(at(0, base));
        i.offer(base, 1.0);
        i.add(100_000, 0);
        let (x, _) = i.offer(at(16, base), 1.0);
        assert_eq!(x, 1.0);
        i.title_read(at(16, base));
        let (x, _) = i.offer(at(32, base), 1.0);
        assert_eq!(x, 1.0, "the rest is still being turned");
    }

    #[test]
    fn a_second_read_in_the_same_frame_takes_nothing() {
        let base = Instant::now();
        let mut i = Integrator::new();
        i.title_read(at(0, base));
        i.offer(base, 1.0);
        i.add(50, 0);
        i.offer(at(16, base), 1.0);
        i.title_read(at(16, base));
        let kept = i.kept[0];
        i.add(10, 0);
        i.offer(at(18, base), 1.0);
        i.title_read(at(19, base));
        assert_eq!(i.kept[0], kept + 10.0);
    }

    #[test]
    fn shaping_lifts_off_zero_and_undoes_a_power_curve() {
        assert_eq!(shaped(0.0, 0.2, 2.0), 0.0);
        assert!((shaped(0.25, 0.0, 2.0) - 0.5).abs() < 1e-6);
        assert!((shaped(0.01, 0.2, 1.0) - 0.208).abs() < 1e-3);
        assert!(shaped(-0.5, 0.1, 1.0) < 0.0);
        assert_eq!(shaped(1.0, 0.3, 1.0), 1.0);
    }
}
