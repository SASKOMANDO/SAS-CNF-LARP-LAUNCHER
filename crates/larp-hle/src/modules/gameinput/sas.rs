//! SAS keyboard and mouse, ported from SAS ReVIctory: the keys by the
//! controls file's table of where the player is (on foot, a car, an
//! aircraft...; `larp_core::controls`), the mouse turning the title's camera
//! itself (`larp_loader::cam_mouse`), F2 locking the mouse to the game.
//!
//! On unless the controls file says `enabled = false`, `SAS_KBM=0` is set,
//! or Darner's mouse and keyboard (`LARP_MNK=1`) is asked for; in its place
//! larp's own mouse and keyboard (`gameinput::mouse`) stays off.

use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use larp_core::controls::{self, Context};
use larp_core::pad::PadControl;

use super::{
    A, B, DOWN, KeyState, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER, RIGHT_STICK, UP,
    VIEW, X, Y, lock,
};
#[cfg(windows)]
use super::{POLL, mouse_raw};

fn parse_env_flag(value: &str) -> bool {
    matches!(value.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on")
}

/// Whether our keyboard and mouse drive the stand-in pad.
pub fn enabled() -> bool {
    static ENABLED: LazyLock<bool> = LazyLock::new(|| match std::env::var("SAS_KBM") {
        Ok(v) => parse_env_flag(&v),
        Err(_) => !cfg!(test) && !super::mnk::enabled() && controls::with(|c| c.enabled),
    });
    // Darner's mouse and keyboard, switched on in the F10 menu, takes over until it is off.
    *ENABLED && !super::mnk::enabled()
}

/// Starts the raw mouse reader (the direct camera turns by its counts).
pub fn start() {
    #[cfg(windows)]
    if enabled() {
        mouse_raw::start_if_asked();
    }
}

/// The stand-in pad of this poll: the keys' and the mouse's.
pub(super) fn pad(keys: &[KeyState]) -> PadState {
    #[cfg(windows)]
    look_sens_keys(keys);
    let keys_pad = keys_pad(keys);
    #[cfg(windows)]
    {
        merged(keys_pad, lock(&MOUSE).pad(true))
    }
    #[cfg(not(windows))]
    {
        keys_pad
    }
}

/// The keys' share: the controls file's table where the player is; the
/// mouse's buttons come with the mouse.
fn keys_pad(keys: &[KeyState]) -> PadState {
    let down = |vk: u8| !is_mouse_key(vk) && keys.iter().any(|k| k.virtual_key == vk);
    let context = controls::context();
    let mut pad = bound_pad(context, &down);
    feel(context, &down, &mut pad, Instant::now());
    radio(context, &down, &mut pad, Instant::now());
    wheel_keys(context, &down, &mut pad);
    // The pause / map button: the frontend opening shows the menu keys.
    larp_core::frontend::note_opener(pad.buttons & (MENU | VIEW) != 0);
    pad
}

/// On foot: N toggles walking, Right Alt held walks (the left stick at
/// [`WALK`]). In vehicles: A / D (the left stick's x) bite at
/// [`STEER_BITE`] and reach full lock over `VICTORY_STEER_RAMP_MS` (110 ms;
/// 0: at once), straight again at once.
fn feel(context: Context, down: &impl Fn(u8) -> bool, pad: &mut PadState, now: Instant) {
    const WALK: f32 = 0.42;
    const STEER_BITE: f32 = 0.28;
    static WALKING: AtomicBool = AtomicBool::new(false);
    static N_WAS: AtomicBool = AtomicBool::new(false);
    static STEER: Mutex<Option<(f32, Instant)>> = Mutex::new(None);
    static RAMP_MS: LazyLock<f32> = LazyLock::new(|| {
        std::env::var("VICTORY_STEER_RAMP_MS")
            .ok()
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v >= 0.0)
            .unwrap_or(110.0)
    });
    let n = down(b'N');
    // (Noted at every poll, let go too, or N would act only once.)
    let pressed = !N_WAS.swap(n, Ordering::Relaxed) && n;
    if context == Context::Foot {
        if pressed {
            WALKING.fetch_xor(true, Ordering::Relaxed);
        }
        if WALKING.load(Ordering::Relaxed) || down(0xA5) {
            pad.left_x *= WALK;
            pad.left_y *= WALK;
        }
    } else {
        WALKING.store(false, Ordering::Relaxed);
    }
    let mut steer = lock(&STEER);
    if matches!(context, Context::Car | Context::Motorcycle | Context::Bicycle | Context::Boat | Context::Construction)
        && *RAMP_MS > 0.0
        && pad.left_x != 0.0
    {
        let sign = pad.left_x.signum();
        let since = match *steer {
            Some((s, at)) if s == sign => at,
            _ => {
                *steer = Some((sign, now));
                now
            }
        };
        let t = now.saturating_duration_since(since).as_secs_f32() * 1000.0 / *RAMP_MS;
        pad.left_x = sign * (STEER_BITE + (1.0 - STEER_BITE) * t.min(1.0)) * pad.left_x.abs();
    } else {
        *steer = None;
    }
}

/// The radio (the left arrow, D-pad left, in a ground vehicle or a boat) is
/// taken to be open this long after the last key used in it: the title says
/// nothing of it, and on a pad it closes by itself.
const RADIO_IDLE: Duration = Duration::from_secs(5);

/// While the radio is open: Q / E step its stations (LB / RB; Q is no fire
/// then, E no exit) and the up / down arrows its rows (the right stick, which
/// the mouse cannot reach in a vehicle, its camera being turned directly).
/// Tab, H, Backspace and Esc close it.
fn radio(context: Context, down: &impl Fn(u8) -> bool, pad: &mut PadState, now: Instant) {
    static OPEN_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);
    static WAS: AtomicU16 = AtomicU16::new(0);
    // Left (opens it); Q, E, Up, Down (used in it); Tab, H, Backspace, Esc (close it).
    const KEYS: [u8; 9] = [0x25, b'Q', b'E', 0x26, 0x28, 0x09, b'H', 0x08, 0x1B];
    let held = KEYS.iter().enumerate().fold(0u16, |all, (i, &k)| all | (u16::from(down(k)) << i));
    let pressed = held & !WAS.swap(held, Ordering::Relaxed);
    let mut open = lock(&OPEN_UNTIL);
    if !matches!(context, Context::Car | Context::Motorcycle | Context::Bicycle | Context::Construction | Context::Boat)
        || pressed & 0b1_1110_0000 != 0
    {
        *open = None;
        return;
    }
    if pressed & 1 != 0 {
        *open = Some(now + RADIO_IDLE);
    }
    let Some(until) = *open else { return };
    if until <= now {
        *open = None;
        return;
    }
    if held & 0b1_1111 != 0 {
        *open = Some(now + RADIO_IDLE);
    }
    pad.buttons &= !(LEFT_SHOULDER | RIGHT_SHOULDER | Y | UP | DOWN);
    if down(b'Q') {
        pad.buttons |= LEFT_SHOULDER;
    }
    if down(b'E') {
        pad.buttons |= RIGHT_SHOULDER;
    }
    let rows = f32::from(u8::from(down(0x26))) - f32::from(u8::from(down(0x28)));
    if rows != 0.0 {
        pad.right_y = rows;
    }
}

/// With Tab held (the weapon wheel): E steps its Weapons / Items tabs (RB),
/// and on foot Q takes the adrenaline (Y). The wheel shares its key caps
/// with the radio's movie, whose RB is E, so the wheel's tab key is E too.
fn wheel_keys(context: Context, down: &impl Fn(u8) -> bool, pad: &mut PadState) {
    let foot = context == Context::Foot;
    let vehicle = matches!(context, Context::Car | Context::Motorcycle | Context::Bicycle | Context::Construction | Context::Boat);
    if !(foot || vehicle) || !down(0x09) {
        return;
    }
    pad.buttons &= !(RIGHT_SHOULDER | Y);
    if down(b'E') {
        pad.buttons |= RIGHT_SHOULDER;
    }
    if foot && down(b'Q') {
        pad.buttons |= Y;
    }
}

/// Windows' codes of the mouse's buttons.
fn is_mouse_key(vk: u8) -> bool {
    matches!(vk, 0x01 | 0x02 | 0x04 | 0x05 | 0x06)
}

/// The pad that the keys held (`down`) make in `context`, by the controls
/// file's table.
fn bound_pad(context: Context, down: &impl Fn(u8) -> bool) -> PadState {
    use PadControl as P;
    const BITS: [(P, u32); 14] = [
        (P::Menu, MENU),
        (P::View, VIEW),
        (P::A, A),
        (P::B, B),
        (P::X, X),
        (P::Y, Y),
        (P::Up, UP),
        (P::Down, DOWN),
        (P::Left, LEFT),
        (P::Right, RIGHT),
        (P::LeftShoulder, LEFT_SHOULDER),
        (P::RightShoulder, RIGHT_SHOULDER),
        (P::LeftStick, LEFT_STICK),
        (P::RightStick, RIGHT_STICK),
    ];
    controls::with(|c| {
        let h = |control| if c.held(context, control, down) { 1.0 } else { 0.0 };
        PadState {
            buttons: BITS.iter().filter(|(control, _)| h(*control) != 0.0).fold(0, |all, (_, bit)| all | bit),
            left_trigger: h(P::LeftTrigger),
            right_trigger: h(P::RightTrigger),
            left_x: h(P::LeftStickRight) - h(P::LeftStickLeft),
            left_y: h(P::LeftStickUp) - h(P::LeftStickDown),
            right_x: h(P::RightStickRight) - h(P::RightStickLeft),
            right_y: h(P::RightStickUp) - h(P::RightStickDown),
        }
    })
}

/// Two pads as one: buttons of both, and of each axis and trigger the one
/// pushed further.
fn merged(a: PadState, b: PadState) -> PadState {
    let further = |x: f32, y: f32| if y.abs() > x.abs() { y } else { x };
    PadState {
        buttons: a.buttons | b.buttons,
        left_trigger: further(a.left_trigger, b.left_trigger),
        right_trigger: further(a.right_trigger, b.right_trigger),
        left_x: further(a.left_x, b.left_x),
        left_y: further(a.left_y, b.left_y),
        right_x: further(a.right_x, b.right_x),
        right_y: further(a.right_y, b.right_y),
    }
}

/// Whether the title is looking behind: its control is held, or was let go
/// just now (the frames in which the title turns the camera back to the front).
#[cfg(windows)]
fn looking_behind(last: &mut Option<Instant>, held: bool, now: Instant) -> bool {
    const BACK: Duration = Duration::from_millis(150);
    if held {
        *last = Some(now);
    }
    last.is_some_and(|at| now.saturating_duration_since(at) < BACK)
}

/// Whether the mouse is locked to the game (F2); the window then hides the
/// cursor over its client area. Never while larp's settings menu is open.
#[cfg(windows)]
static CURSOR_LOCKED: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
pub fn cursor_locked() -> bool {
    enabled() && CURSOR_LOCKED.load(Ordering::Relaxed) && !crate::settings::is_open() && !crate::trainer::panel::is_open()
}

/// In a vehicle with Tab held (its weapon row) the mouse's buttons step
/// through the weapons: the row's arrows are the triggers (RMB the left, LMB
/// the right). A click that began there is not its binding until let go.
#[cfg(windows)]
static WHEEL_PICKED: AtomicBool = AtomicBool::new(false);

/// Whether our mouse turns the camera through the title's look hook
/// (Darner's camera, `crate::mousehook`) instead of our own turn hook: only with
/// `SAS_MOUSE_CAMERA=look`. Our own camera is the default, because it keeps the
/// aim and scope speeds apart and can look around from a car.
pub fn look_camera_asked() -> bool {
    enabled()
        && larp_loader::cam_mouse::asked()
        && std::env::var("SAS_MOUSE_CAMERA").is_ok_and(|v| v.trim().eq_ignore_ascii_case("look"))
}

/// Whether the look hook only tells the title the player looks (its "looked
/// lately" fields, as Darner's camera does), so it does not swing the camera back
/// behind them on foot, with no stick nudge; our own hook still turns the camera.
/// On with our camera unless `SAS_MOUSE_HOLD=0`.
pub fn look_hold_asked() -> bool {
    enabled()
        && larp_loader::cam_mouse::asked()
        && !look_camera_asked()
        && std::env::var("SAS_MOUSE_HOLD").map_or(true, |v| v.trim() != "0")
}

/// What the look hook last handed out: the counts so far, which camera
/// asked and when, and what it got (both of the title's look cameras may
/// ask within one frame: the second gets the same).
#[cfg(windows)]
struct Look {
    seen: (i64, i64),
    block: usize,
    at: Option<Instant>,
    given: (i32, i32),
}

#[cfg(windows)]
static LOOK: Mutex<Look> = Mutex::new(Look { seen: (0, 0), block: 0, at: None, given: (0, 0) });

/// The mouse's counts since the look hook last asked, while the mouse is
/// locked to the game and turns the camera (else none, and they are dropped).
#[cfg(windows)]
pub fn take_look_delta(block: usize) -> (i32, i32) {
    let totals = larp_loader::cam_mouse::totals();
    let mut l = lock(&LOOK);
    if !larp_loader::cam_mouse::active() {
        l.seen = totals;
        l.given = (0, 0);
        return (0, 0);
    }
    let now = Instant::now();
    if block != 0
        && l.block != 0
        && block != l.block
        && l.at.is_some_and(|t| now.saturating_duration_since(t) < Duration::from_micros(1500))
    {
        return l.given;
    }
    let clamp = |d: i64| d.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    let given = (clamp(totals.0 - l.seen.0), clamp(totals.1 - l.seen.1));
    *l = Look { seen: totals, block, at: Some(now), given };
    given
}

/// Radians a count turns the camera: ours (`VICTORY_MOUSE_DIRECT_SENS`,
/// 0.0008, about half of Darner's 0.0015) times controls.ini's `look` (and
/// `vehicle` in a car); the title's zoom slows it while aiming.
#[cfg(windows)]
pub fn look_sensitivity() -> f32 {
    larp_loader::cam_mouse::sens()
}

#[cfg(windows)]
pub fn look_invert_y() -> bool {
    mouse_invert_y()
}

/// `[` and `]`: the look camera's sensitivity 15% down or up, written to
/// controls.ini's `look` at once (the launcher's Controls tab shows it).
#[cfg(windows)]
fn look_sens_keys(keys: &[KeyState]) {
    static HELD: AtomicU16 = AtomicU16::new(0);
    let down = |vk: u8| keys.iter().any(|k| k.virtual_key == vk);
    let now = u16::from(down(0xDB)) | (u16::from(down(0xDD)) << 1);
    let pressed = now & !HELD.swap(now, Ordering::Relaxed);
    if pressed == 0 || !larp_loader::cam_mouse::look_camera() {
        return;
    }
    let factor = if pressed & 1 != 0 { 1.0 / 1.15 } else { 1.15 };
    let mut c = controls::with(Clone::clone);
    c.mouse.look = (c.mouse.look * factor).clamp(0.05, 10.0);
    match c.save() {
        Ok(()) => tracing::info!(look = format_args!("{:.3}", c.mouse.look), radians_per_count = format_args!("{:.6}", larp_loader::cam_mouse::sens() * factor), "SAS mouse: sensitivity, saved to controls.ini"),
        Err(e) => tracing::warn!(error = %e, "SAS mouse: sensitivity not saved"),
    }
}

#[cfg(windows)]
fn mouse_sens() -> f32 {
    static SENS: LazyLock<f32> = LazyLock::new(|| {
        std::env::var("VICTORY_MOUSE_SENS")
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(1.0)
    });
    let (look, vehicle) = controls::with(|c| (c.mouse.look, c.mouse.vehicle));
    *SENS * look * if larp_loader::cam_mouse::in_car() { vehicle } else { 1.0 }
}

#[cfg(windows)]
fn mouse_invert_y() -> bool {
    static INVERT: LazyLock<bool> =
        LazyLock::new(|| std::env::var("VICTORY_MOUSE_INVERT_Y").is_ok_and(|v| parse_env_flag(&v)));
    *INVERT || controls::with(|c| c.mouse.invert_y)
}

/// Exponentially smoothed mouse-delta to right-stick velocity (the cursor
/// read every poll), for when the raw reader does not run.
#[cfg(windows)]
#[derive(Default)]
struct MouseLook {
    vx: f32,
    vy: f32,
}

#[cfg(windows)]
impl MouseLook {
    const BASE_SENS: f32 = 0.022;
    const HALF_LIFE_SECS: f32 = 0.045;
    const DEADZONE: f32 = 0.015;

    fn reset(&mut self) {
        self.vx = 0.0;
        self.vy = 0.0;
        if mouse_raw::on() {
            mouse_raw::reset();
        }
    }

    fn step(&mut self, dx: i32, dy: i32, dt: Duration, sens: f32, invert_y: bool) -> (f32, f32) {
        let dt_secs = dt.as_secs_f32().clamp(0.001, 0.25);
        let decay = 0.5_f32.powf(dt_secs / Self::HALF_LIFE_SECS);
        let scale = Self::BASE_SENS * sens;
        let y_sign = if invert_y { 1.0 } else { -1.0 };
        self.vx = (self.vx * decay + dx as f32 * scale).clamp(-1.0, 1.0);
        self.vy = (self.vy * decay + dy as f32 * scale * y_sign).clamp(-1.0, 1.0);
        if dx == 0 && self.vx.abs() < Self::DEADZONE {
            self.vx = 0.0;
        }
        if dy == 0 && self.vy.abs() < Self::DEADZONE {
            self.vy = 0.0;
        }
        (self.vx, self.vy)
    }
}

/// Edge-captured state for `[LMB, RMB, MMB]` so that a button held on the
/// window's frame or in another program and dragged into the client area
/// presses nothing.
#[cfg(windows)]
#[derive(Default)]
struct MouseButtons {
    seeded: bool,
    prev: [bool; 3],
    captured: [bool; 3],
}

#[cfg(windows)]
impl MouseButtons {
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn update(&mut self, down: [bool; 3], eligible: bool) -> [bool; 3] {
        if !self.seeded {
            self.seeded = true;
            self.prev = down;
            self.captured = [false; 3];
            return self.captured;
        }
        for ((&is_down, prev), captured) in down.iter().zip(&mut self.prev).zip(&mut self.captured) {
            if !is_down {
                *captured = false;
            } else if !*prev && eligible {
                *captured = true;
            }
            *prev = is_down;
        }
        self.captured
    }
}

#[cfg(windows)]
static MOUSE: LazyLock<Mutex<Mouse>> = LazyLock::new(|| Mutex::new(Mouse::default()));

#[cfg(windows)]
#[derive(Default)]
struct Mouse {
    mouse_locked: bool,
    just_locked: bool,
    toggle_was_down: bool,
    anchor: (i32, i32),
    mouse_last_poll: Option<Instant>,
    mouse_look: MouseLook,
    mouse_buttons: MouseButtons,
}

#[cfg(windows)]
mod win {
    use windows_sys::Win32::Foundation::{HWND, POINT};
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetForegroundWindow, GetWindowInfo, GetWindowThreadProcessId, HTCLIENT, PostMessageW,
        SetCursorPos, WINDOWINFO, WM_MOUSEMOVE, WM_SETCURSOR,
    };

    pub(super) use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

    /// The foreground window if it belongs to our process.
    pub(super) fn foreground_window() -> Option<HWND> {
        let mut process = 0;
        // SAFETY: plain queries; a null window gives process 0.
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_null() {
                return None;
            }
            GetWindowThreadProcessId(hwnd, &mut process);
            (process == GetCurrentProcessId()).then_some(hwnd)
        }
    }

    /// Has the window's thread run `WM_SETCURSOR` now, so that the cursor
    /// hides or shows the moment the lock changes.
    pub(super) fn refresh_cursor(hwnd: HWND) {
        let lparam = (HTCLIENT as isize) | ((WM_MOUSEMOVE as isize) << 16);
        // SAFETY: asynchronous post to our own process's foreground window.
        unsafe {
            let _ = PostMessageW(hwnd, WM_SETCURSOR, hwnd as usize, lparam);
        }
    }

    pub(super) fn cursor() -> Option<(i32, i32)> {
        let mut pos = POINT::default();
        // SAFETY: valid pointer to our POINT.
        (unsafe { GetCursorPos(&mut pos) } != 0).then_some((pos.x, pos.y))
    }

    /// Recenters the cursor at `(cx, cy)` and reads back where it is, so
    /// that fractional DPI scaling never drifts.
    pub(super) fn recenter_cursor(cx: i32, cy: i32) -> Option<(i32, i32)> {
        // SAFETY: moves the cursor inside our own foreground window.
        if unsafe { SetCursorPos(cx, cy) } == 0 {
            return None;
        }
        cursor()
    }

    /// The client area in screen coordinates.
    pub(super) fn client_rect_screen(hwnd: HWND) -> Option<(i32, i32, i32, i32)> {
        let mut info = WINDOWINFO { cbSize: size_of::<WINDOWINFO>() as u32, ..Default::default() };
        // SAFETY: an initialized WINDOWINFO with its size set.
        if unsafe { GetWindowInfo(hwnd, &mut info) } == 0 {
            return None;
        }
        let rc = info.rcClient;
        if rc.right - rc.left < 64 || rc.bottom - rc.top < 64 {
            return None;
        }
        Some((rc.left, rc.top, rc.right, rc.bottom))
    }
}

#[cfg(windows)]
impl Mouse {
    fn set_mouse_locked(&mut self, locked: bool, hwnd: Option<windows_sys::Win32::Foundation::HWND>) {
        if self.mouse_locked == locked {
            return;
        }
        self.mouse_locked = locked;
        CURSOR_LOCKED.store(locked, Ordering::Release);
        if let Some(hwnd) = hwnd {
            win::refresh_cursor(hwnd);
        }
    }

    fn disarm_mouse(&mut self, hwnd: Option<windows_sys::Win32::Foundation::HWND>, reason: &'static str) {
        if self.mouse_locked {
            self.set_mouse_locked(false, hwnd);
            tracing::info!(reason, "mouse look unlocked");
        }
        larp_loader::cam_mouse::set_active(false);
        self.just_locked = false;
        self.mouse_look.reset();
        self.mouse_last_poll = None;
        self.toggle_was_down = false;
        self.mouse_buttons.reset();
    }

    /// The mouse's share of the stand-in pad.
    fn pad(&mut self, active: bool) -> PadState {
        use larp_loader::{cam_mouse, game_context};
        // larp's settings menu, or the layer holding the title at its menu:
        // the cursor stays free and nothing is pressed.
        // An app open on the phone has the mouse too.
        if crate::settings::is_open()
            || crate::trainer::panel::is_open()
            || larp_gpu::pipeline::holding_input()
            || super::phone::holding()
        {
            self.mouse_look.reset();
            self.mouse_last_poll = None;
            self.just_locked = self.mouse_locked;
            cam_mouse::set_active(false);
            return PadState::default();
        }
        if !enabled() || !active {
            self.disarm_mouse(win::foreground_window(), "stand-in inactive");
            return PadState::default();
        }
        let Some(hwnd) = win::foreground_window() else {
            self.disarm_mouse(None, "focus lost");
            return PadState::default();
        };
        // SAFETY: a plain query.
        let key_down = |vk: i32| unsafe { win::GetAsyncKeyState(vk) < 0 };

        // F2 locks and unlocks the mouse.
        let toggle_down = key_down(0x71);
        if toggle_down && !self.toggle_was_down {
            let next = !self.mouse_locked;
            self.set_mouse_locked(next, Some(hwnd));
            self.just_locked = next;
            self.mouse_look.reset();
            tracing::info!(locked = next, "mouse look toggled");
        }
        self.toggle_was_down = toggle_down;

        // The pause key frees the mouse, so the player is never trapped.
        let context = cam_mouse::context();
        controls::set_context(context);
        let bound = |control| controls::with(|c| c.held(context, control, &|vk| key_down(i32::from(vk))));
        if self.mouse_locked && bound(PadControl::Menu) {
            self.set_mouse_locked(false, Some(hwnd));
            self.just_locked = false;
            self.mouse_look.reset();
            tracing::info!("mouse look unlocked (menu key)");
        }

        let Some((c_left, c_top, c_right, c_bottom)) = win::client_rect_screen(hwnd) else {
            self.disarm_mouse(Some(hwnd), "client unavailable");
            return PadState::default();
        };
        let Some(pos) = win::cursor() else {
            self.disarm_mouse(Some(hwnd), "cursor query failed");
            return PadState::default();
        };

        let now = Instant::now();
        let dt = self.mouse_last_poll.replace(now).map_or(POLL, |prev| now.saturating_duration_since(prev));

        let mut flight: Option<(f32, f32, i64, i64, Instant)> = None;
        // The map open: the mouse pans it (the left stick).
        let mut map_pan: Option<(f32, f32)> = None;
        let (right_x, right_y) = if self.mouse_locked {
            let cx = c_left + (c_right - c_left) / 2;
            let cy = c_top + (c_bottom - c_top) / 2;
            let (dx, dy) = if self.just_locked {
                self.just_locked = false;
                if let Some(anchor) = win::recenter_cursor(cx, cy) {
                    self.anchor = anchor;
                } else {
                    self.set_mouse_locked(false, Some(hwnd));
                    self.mouse_look.reset();
                    tracing::warn!("mouse look unlocked (cursor warp failed)");
                }
                (0, 0)
            } else {
                let dx = pos.0 - self.anchor.0;
                let dy = pos.1 - self.anchor.1;
                if dx != 0 || dy != 0 {
                    if let Some(anchor) = win::recenter_cursor(cx, cy) {
                        self.anchor = anchor;
                        (dx, dy)
                    } else {
                        self.set_mouse_locked(false, Some(hwnd));
                        self.mouse_look.reset();
                        tracing::warn!("mouse look unlocked (cursor warp failed)");
                        (0, 0)
                    }
                } else {
                    (0, 0)
                }
            };
            // Mouse flight (aircraft, the steer key held): the mouse is the left stick.
            let (steer_key, steer_speed, steer_invert, minigame) =
                controls::with(|c| (c.mouse.steer_key, c.mouse.steer, c.mouse.steer_invert, c.mouse.minigame));
            let steering = self.mouse_locked && context == Context::Air && steer_key != 0 && key_down(i32::from(steer_key));
            // The weapon wheel is no camera: there the mouse moves the stick.
            // In vehicles LB is also the aim (RMB): there Tab alone is the wheel.
            let wheel_key = match context {
                Context::Foot => bound(PadControl::LeftShoulder),
                Context::Menu => false,
                _ => key_down(0x09),
            };
            // Hotwiring, or a car's door (the slim jim, the key cloner): the
            // mouse is the right stick, held where it was pushed.
            let stick_game = game_context::seat_minigame() || (game_context::door_minigame() && !wheel_key);
            let direct = cam_mouse::hooked()
                && !wheel_key
                && !steering
                && !game_context::in_wheel()
                && !stick_game
                && cam_mouse::known_camera();
            // Looking behind (R3 held, C) is the title's own turn of the camera:
            // while it lasts the mouse turns nothing, the stick is not nudged
            // and no change of the title's is dropped, or the two fight over
            // the camera and it shakes. Aiming, R3 is something else.
            static BEHIND: Mutex<Option<Instant>> = Mutex::new(None);
            let behind = {
                let held = !key_down(0x02) && !matches!(context, Context::Menu) && bound(PadControl::RightStick);
                looking_behind(&mut lock(&BEHIND), held, now)
            };
            cam_mouse::set_active(self.mouse_locked && direct && !behind);
            cam_mouse::set_aim(key_down(0x02));
            let firing = context == Context::Foot && key_down(0x01);
            cam_mouse::set_fire(firing);
            // The right stick's keys (I J K L) are there for minigames: what the
            // title has live then is logged, once for each press.
            static STICK_KEYS: AtomicBool = AtomicBool::new(false);
            let stick_keys = self.mouse_locked && context == Context::Foot && [0x49, 0x4a, 0x4b, 0x4c].into_iter().any(key_down);
            if stick_keys && !STICK_KEYS.swap(stick_keys, Ordering::Relaxed) {
                game_context::dump_live();
            } else if !stick_keys {
                STICK_KEYS.store(false, Ordering::Relaxed);
            }
            static HELD: Mutex<Option<(f32, f32, i64, i64)>> = Mutex::new(None);
            let stick_game = self.mouse_locked && stick_game;
            let mut held = lock(&HELD);
            if !stick_game {
                *held = None;
            }
            static STEER: Mutex<Option<(f32, f32, i64, i64, Instant)>> = Mutex::new(None);
            let mut steer = lock(&STEER);
            if steering {
                // As GTA V's mouse flight: the mouse pushes the stick, which
                // springs back to the middle (half way in 90 ms) when it stops.
                let (tx, ty) = cam_mouse::totals();
                let (mut x, mut y, lx, ly, at) = steer.unwrap_or((0.0, 0.0, tx, ty, now));
                let back = 0.5f32.powf(now.saturating_duration_since(at).as_secs_f32() / 0.09);
                let k = 0.02 * steer_speed;
                x = x * back + (tx - lx) as f32 * k;
                let dy = (ty - ly) as f32 * k;
                y = y * back + if steer_invert { dy } else { -dy };
                let len = (x * x + y * y).sqrt();
                if len > 1.0 {
                    (x, y) = (x / len, y / len);
                }
                *steer = Some((x, y, tx, ty, now));
            } else {
                *steer = None;
            }
            flight = *steer;
            drop(steer);
            if stick_game {
                // Hotwiring, a car's door and the like: the mouse holds the right stick where it was
                // pushed (no camera, no keepalive), as a pad's stick held at an angle.
                let (tx, ty) = cam_mouse::totals();
                let (mut x, mut y, lx, ly) = held.unwrap_or((0.0, 0.0, tx, ty));
                x += (tx - lx) as f32 * 0.004 * minigame;
                y -= (ty - ly) as f32 * 0.004 * minigame;
                let len = (x * x + y * y).sqrt();
                if len > 1.0 {
                    (x, y) = (x / len, y / len);
                }
                *held = Some((x, y, tx, ty));
                (x, y)
            } else if steering {
                // Mouse flight: the mouse is on the left stick, the camera stays.
                let _ = mouse_raw::poll(mouse_sens(), mouse_invert_y());
                (0.0, 0.0)
            } else if self.mouse_locked && behind {
                let _ = mouse_raw::poll(mouse_sens(), mouse_invert_y());
                (0.0, 0.0)
            } else if self.mouse_locked && direct {
                // The mouse turns the camera itself.
                let polled = mouse_raw::poll(mouse_sens(), mouse_invert_y());
                if game_context::in_map() {
                    map_pan = Some(polled);
                }
                // Not while aiming: the title reads the stick held as the aim
                // moving and keeps the reticle open.
                let aiming = key_down(0x02) || firing || bound(PadControl::LeftTrigger);
                // Nor in a menu (a barber's, a shop's), nor with the player still
                // and the mouse at rest.
                use PadControl as P;
                static MOUSE_AT: Mutex<Option<((i64, i64), Instant)>> = Mutex::new(None);
                let mouse_moved = {
                    let totals = cam_mouse::totals();
                    let mut at = lock(&MOUSE_AT);
                    if at.is_none_or(|(t, _)| t != totals) {
                        *at = Some((totals, now));
                    }
                    at.is_some_and(|(_, when)| now.saturating_duration_since(when) < Duration::from_millis(1500))
                };
                let moving = [P::LeftStickUp, P::LeftStickDown, P::LeftStickLeft, P::LeftStickRight, P::RightTrigger]
                    .into_iter()
                    .any(bound);
                if cam_mouse::keepalive()
                    // On foot the look hook holds the camera (`look_hold_asked`).
                    && (!cam_mouse::look_hold() || cam_mouse::in_car())
                    && !aiming
                    && !game_context::in_menu()
                    // In a vehicle always: its camera swings back behind it on its own.
                    && (moving || mouse_moved || cam_mouse::in_car())
                {
                    static FLIP: AtomicBool = AtomicBool::new(false);
                    let left = FLIP.fetch_xor(true, Ordering::Relaxed);
                    (if left { -0.35 } else { 0.35 }, 0.0)
                } else {
                    (0.0, 0.0)
                }
            } else if self.mouse_locked && mouse_raw::on() {
                mouse_raw::poll(mouse_sens(), mouse_invert_y())
            } else if self.mouse_locked {
                self.mouse_look.step(dx, dy, dt, mouse_sens(), mouse_invert_y())
            } else {
                (0.0, 0.0)
            }
        } else {
            cam_mouse::set_active(false);
            self.mouse_look.reset();
            (0.0, 0.0)
        };

        let in_client = (c_left..c_right).contains(&pos.0) && (c_top..c_bottom).contains(&pos.1);
        let [lmb, rmb, mmb] =
            self.mouse_buttons.update([key_down(0x01), key_down(0x02), key_down(0x04)], self.mouse_locked || in_client);
        let (x1, x2) = if self.mouse_locked || in_client { (key_down(0x05), key_down(0x06)) } else { (false, false) };
        // While steering an aircraft the steer key is not its binding too.
        let steer_held = flight.is_some().then(|| controls::with(|c| c.mouse.steer_key));
        let vehicle_wheel = !matches!(context, Context::Foot | Context::Menu) && key_down(0x09);
        let picked = if vehicle_wheel && (lmb || rmb) {
            WHEEL_PICKED.store(true, Ordering::Relaxed);
            true
        } else if !vehicle_wheel && !lmb && !rmb {
            WHEEL_PICKED.store(false, Ordering::Relaxed);
            false
        } else {
            WHEEL_PICKED.load(Ordering::Relaxed)
        };
        let mouse_down = |vk: u8| {
            Some(vk) != steer_held
                && !((vehicle_wheel || picked) && matches!(vk, 0x01 | 0x02))
                && match vk {
                    0x01 => lmb,
                    0x02 => rmb,
                    0x04 => mmb,
                    0x05 => x1,
                    0x06 => x2,
                    _ => false,
                }
        };
        let mut pad = bound_pad(context, &mouse_down);
        if vehicle_wheel {
            if lmb {
                pad.right_trigger = 1.0;
            }
            if rmb {
                pad.left_trigger = 1.0;
            }
        }
        pad.right_x = right_x;
        pad.right_y = right_y;
        if let Some((x, y, ..)) = flight {
            pad.left_x = x;
            pad.left_y = y;
        }
        if let Some((x, y)) = map_pan {
            pad.left_x = x;
            pad.left_y = y;
        }
        // The wheel zooms the map: up in (RT), down out (LT), each notch the
        // trigger held a while; elsewhere it is let go.
        {
            const NOTCH: Duration = Duration::from_millis(140);
            static ZOOM: Mutex<Option<(bool, Instant)>> = Mutex::new(None);
            let notches = mouse_raw::take_wheel();
            let mut zoom = lock(&ZOOM);
            if game_context::in_map() {
                if notches != 0 {
                    let zoom_in = notches > 0;
                    let from = match *zoom {
                        Some((was_in, until)) if was_in == zoom_in && until > now => until,
                        _ => now,
                    };
                    *zoom = Some((zoom_in, from + NOTCH * notches.unsigned_abs()));
                }
                match *zoom {
                    Some((true, until)) if until > now => pad.right_trigger = 1.0,
                    Some((false, until)) if until > now => pad.left_trigger = 1.0,
                    _ => *zoom = None,
                }
            } else {
                *zoom = None;
            }
        }
        pad
    }
}
