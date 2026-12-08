//! `VICTORY_MOUSE_DIRECT=1`: the mouse turns the title's camera itself, as on PC.
//!
//! The title's `+0x8f3830(current, out, _, _, heading_change, pitch_change)`
//! adds a frame's turn to a camera's angles (heading wrapped to +-pi, pitch
//! clamped): the follow camera calls it from `+0x8f3757` with the changes its
//! stick smoothing made. Its first bytes become a jump to a stub that calls
//! ours with the stack, where the two changes are, and `rdx` (the camera's
//! angles): ours adds the raw mouse counts since that camera's last call, in
//! radians, so the mouse skips the stick, its dead zone and its smoothing.

#![cfg(windows)]

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

const AT: usize = 0x8f_3830;
/// push rsi; push rdi; push rbx; sub rsp, 30h
const HEAD: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30];

static BASE: AtomicUsize = AtomicUsize::new(0);
static TOTAL_X: AtomicI64 = AtomicI64::new(0);
static TOTAL_Y: AtomicI64 = AtomicI64::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static HOOKED: AtomicBool = AtomicBool::new(false);
/// The title's look hook turns the camera (`larp_hle::mousehook`, Darner's
/// 1:1 camera): this hook then only follows the cameras (which one, in a
/// car or not) and turns nothing itself.
static LOOK: AtomicBool = AtomicBool::new(false);

/// Another hook turns the camera from now on ([`LOOK`]).
pub fn set_look_camera(on: bool) {
    LOOK.store(on, Ordering::Relaxed);
}

/// Whether the look hook turns the camera.
pub fn look_camera() -> bool {
    LOOK.load(Ordering::Relaxed)
}

/// The look hook tells the title the player looks, on foot, instead of the
/// stick nudge ([`keepalive`]); this hook still turns the camera.
static HOLD: AtomicBool = AtomicBool::new(false);

/// The look hook holds the camera from now on ([`HOLD`]).
pub fn set_look_hold(on: bool) {
    HOLD.store(on, Ordering::Relaxed);
}

/// Whether the look hook tells the title the player looks (on foot).
pub fn look_hold() -> bool {
    HOLD.load(Ordering::Relaxed)
}

/// Whether the mouse is locked to the game and turns the camera now.
pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}
/// A self test turns without the mouse being locked.
pub static FORCE: AtomicBool = AtomicBool::new(false);

pub fn asked() -> bool {
    match std::env::var_os("VICTORY_MOUSE_DIRECT") {
        Some(v) => v == "1",
        None => larp_core::controls::with(|c| c.enabled && c.direct_mouse),
    }
}

/// Which controls table is in force: on foot, or the kind of vehicle (the
/// title's actions for aircraft and boats, the follow camera's mode for cars
/// and motorcycles; a vehicle with another camera, an excavator's: construction).
pub fn context() -> larp_core::controls::Context {
    use larp_core::controls::Context;
    if crate::game_context::tab_menu() {
        return Context::Menu;
    }
    if !in_car() {
        return Context::Foot;
    }
    if crate::game_context::in_air() {
        return Context::Air;
    }
    if crate::game_context::in_boat() {
        return Context::Boat;
    }
    if crate::game_context::on_bicycle() {
        return Context::Bicycle;
    }
    match mode() {
        3 => Context::Motorcycle,
        2 => Context::Car,
        _ => Context::Construction,
    }
}

/// Whether the hook is in (the mouse then should not move the stick).
pub fn hooked() -> bool {
    HOOKED.load(Ordering::Relaxed)
}

/// Raw mouse counts, from the raw input thread.
pub fn add(dx: i32, dy: i32) {
    TOTAL_X.fetch_add(i64::from(dx), Ordering::Relaxed);
    TOTAL_Y.fetch_add(i64::from(dy), Ordering::Relaxed);
}

static AIM: AtomicBool = AtomicBool::new(false);

/// The right button is held (aiming): turns are scaled by `VICTORY_MOUSE_AIM_SENS`.
pub fn set_aim(on: bool) {
    if AIM.swap(on, Ordering::Relaxed) != on {
        *AIM_EDGE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        if !on {
            *AIM_END.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        }
        watch_release(on);
    }
}

static FIRE: AtomicBool = AtomicBool::new(false);

/// Aiming, or firing from the hip.
pub fn aiming() -> bool {
    AIM.load(Ordering::Relaxed) || FIRE.load(Ordering::Relaxed)
}

/// The left button is held on foot (firing from the hip): the title goes into its aim
/// camera and, when firing stops, re-aligns the follow camera as after aim. Marks the
/// edge so that re-alignment is skipped too; turns keep the plain speed.
pub fn set_fire(on: bool) {
    if FIRE.swap(on, Ordering::Relaxed) != on {
        let now = Instant::now();
        *AIM_EDGE.lock().unwrap_or_else(|e| e.into_inner()) = Some(now);
        if !on {
            *FIRE_END.lock().unwrap_or_else(|e| e.into_inner()) = Some(now);
        }
    }
}

/// When firing from the hip last ended. The player keeps the gun up a while
/// after (a few seconds), and the title re-aligns the follow camera only
/// when it comes down: after the aim edge's window, so the camera stood
/// still a moment whatever the mouse did (the user, 2026-12-06).
static FIRE_END: Mutex<Option<Instant>> = Mutex::new(None);

/// How long after a shot from the hip a re-alignment counts as the gun
/// coming down.
const AFTER_FIRE_MS: u128 = 5000;

/// ReVIctory traced the code writing the follow camera here (`look_probe`);
/// larp has no such probe, so aim's end is not traced.
fn watch_release(_aiming: bool) {}

/// When the right button last went down or up, for `VICTORY_MOUSE_TRACE=1`.
static AIM_EDGE: Mutex<Option<Instant>> = Mutex::new(None);

fn tracing_now(now: Instant) -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var_os("VICTORY_MOUSE_TRACE").is_some_and(|v| v == "1"));
    *ON && AIM_EDGE.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| now.duration_since(t).as_millis() < 1500)
}

fn aim_scale() -> f32 {
    static V: std::sync::LazyLock<Option<f32>> =
        std::sync::LazyLock::new(|| std::env::var("VICTORY_MOUSE_AIM_SENS").ok().and_then(|s| s.trim().parse().ok()));
    V.unwrap_or_else(|| larp_core::controls::with(|c| c.mouse.aim))
}

/// The mouse is locked to the game (turns apply) or not.
pub fn set_active(on: bool) {
    ACTIVE.store(on, Ordering::Relaxed);
}

/// Radians a mouse count turns the camera (the look hook uses it too).
pub fn sens() -> f32 {
    static V: std::sync::LazyLock<f32> = std::sync::LazyLock::new(|| {
        std::env::var("VICTORY_MOUSE_DIRECT_SENS").ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0.0008)
    });
    // The launcher's Controls tab: look, and times that in vehicles.
    let (look, vehicle) = larp_core::controls::with(|c| (c.mouse.look, c.mouse.vehicle));
    *V * look * if in_car() { vehicle } else { 1.0 }
}

/// The camera's vertical field of view (degrees, `f32` bits; 0: not known),
/// each frame from the title's camera frame.
static VIEW_FOV: AtomicU32 = AtomicU32::new(0);

/// The way the camera looks (heading, `f32` bits; NaN: not known).
static VIEW_HEADING: AtomicU32 = AtomicU32::new(f32::NAN.to_bits());

/// The camera of this frame: its forward (z up), and its vertical field of
/// view in degrees. From the title's camera frame, before it is drawn.
pub fn set_view(forward: [f32; 3], degrees: f32) {
    if degrees.is_finite() && (1.0..=160.0).contains(&degrees) {
        let before = f32::from_bits(VIEW_FOV.swap(degrees.to_bits(), Ordering::Relaxed));
        log_aim(before, degrees);
    }
    // Straight up or down has no heading.
    let heading = if forward[0].hypot(forward[1]) > 0.05 { (-forward[0]).atan2(forward[1]) } else { f32::NAN };
    VIEW_HEADING.store(heading.to_bits(), Ordering::Relaxed);
}

/// An angle in -pi..=pi.
fn wrapped(angle: f32) -> f32 {
    use std::f32::consts::PI;
    (angle + PI).rem_euclid(2.0 * PI) - PI
}

/// How long after first person ended the follow camera is held to where the
/// player looked: the title makes a new one, or two, behind a short cut.
const LEFT_MS: u128 = 600;
/// And how long the first-person camera may still be the one turned.
const LEFT_FIRST_MS: u128 = 150;

/// Leaving first person on foot, the title's follow camera started out
/// looking the other way (the user, 2026-12-08): it is turned to where the
/// first-person one looked. What a follow camera's heading is next to the
/// way it looks is learned from it while the view is the follow camera's.
struct Leaving {
    /// First person is on, and the camera whose turn was last called in it.
    first: bool,
    first_out: usize,
    /// When it ended, and the heading the follow camera is to have.
    left: Option<(Instant, f32)>,
    /// When it last ended.
    ended: Option<Instant>,
    /// The follow camera's heading less the view's: learned, and the one
    /// that was seen so many times in a row.
    offset: Option<f32>,
    seen: (f32, u32),
    logged: bool,
}

static LEAVING: Mutex<Leaving> =
    Mutex::new(Leaving { first: false, first_out: 0, left: None, ended: None, offset: None, seen: (0.0, 0), logged: true });

impl Leaving {
    fn set_first(&mut self, on: bool, on_foot: bool, view: f32, now: Instant) {
        if std::mem::replace(&mut self.first, on) == on {
            return;
        }
        self.seen.1 = 0;
        self.left = None;
        if !on {
            self.ended = Some(now);
            self.left = self.offset.filter(|_| on_foot && view.is_finite()).map(|o| (now, wrapped(view + o)));
            self.logged = false;
        }
    }

    /// A follow camera at `out` is turned: it had `had` while the view
    /// looked `view`, and is about to have `to`, the mouse's `turn` in it.
    /// What to add.
    fn turn(&mut self, out: usize, had: f32, view: f32, to: f32, turn: f32, on_foot: bool, now: Instant) -> f32 {
        if self.first {
            self.first_out = out;
            return 0.0;
        }
        if !(had.is_finite() && to.is_finite()) {
            return 0.0;
        }
        if let Some((since, wanted)) = self.left {
            let ms = now.duration_since(since).as_millis();
            if ms >= LEFT_MS || !on_foot {
                self.left = None;
                return 0.0;
            }
            if out == self.first_out && ms < LEFT_FIRST_MS {
                return 0.0;
            }
            let wanted = wrapped(wanted + turn);
            self.left = Some((since, wanted));
            return wrapped(wanted - to);
        }
        let settled = self.ended.is_none_or(|t| now.duration_since(t).as_secs() >= 2);
        let offset = wrapped(had - view);
        if !on_foot || !settled || !offset.is_finite() {
            self.seen.1 = 0;
        } else if self.seen.1 == 0 || wrapped(offset - self.seen.0).abs() > 0.05 {
            self.seen = (offset, 1);
        } else {
            self.seen.1 += 1;
            // A convention is a whole number of quarter turns; the rest is
            // the camera standing beside the player.
            let quarter = (offset / std::f32::consts::FRAC_PI_2).round() * std::f32::consts::FRAC_PI_2;
            if self.seen.1 >= 20 && wrapped(offset - quarter).abs() < 0.35 && self.offset != Some(quarter) {
                tracing::info!(offset = quarter, seen = offset, "mouse direct: the follow camera's heading next to the view's");
                self.offset = Some(quarter);
            }
        }
        0.0
    }
}

/// The title's first-person view is on or off, from its camera thread.
pub fn set_first_person(on: bool) {
    let mut l = LEAVING.lock().unwrap_or_else(|e| e.into_inner());
    if l.first != on {
        let view = f32::from_bits(VIEW_HEADING.load(Ordering::Relaxed));
        l.set_first(on, !in_car(), view, Instant::now());
        tracing::info!(on, view, to = l.left.map(|l| l.1), "mouse direct: first person");
    }
}

/// How long after the right button went down the title's aim camera is there.
const AIMED_MS: u128 = 700;

/// Whether an aim brings the title's aim camera, which is closer: the field of view as the right
/// button went down and [`AIMED_MS`] later, with the follow camera's mode (2 on foot: inside a
/// shop, where the user saw only half an aim on 2026-12-08). The first 60 aims.
fn log_aim(before: f32, now: f32) {
    static FROM: Mutex<Option<(Instant, f32)>> = Mutex::new(None);
    static LOGGED: AtomicUsize = AtomicUsize::new(0);
    let mut from = FROM.lock().unwrap_or_else(|e| e.into_inner());
    if !AIM.load(Ordering::Relaxed) {
        *from = None;
        return;
    }
    let (since, was) = *from.get_or_insert((Instant::now(), before));
    if was == 0.0 || since.elapsed().as_millis() < AIMED_MS {
        return;
    }
    // Once for each time the button is held.
    *from = Some((since, 0.0));
    if LOGGED.fetch_add(1, Ordering::Relaxed) < 60 {
        tracing::info!(mode = mode(), fov_before = was, fov_now = now, "mouse direct: an aim");
    }
}

/// The field of view of a plain aim (degrees; a submachine gun's was 35.1, 2026-12-08).
const AIM_FOV: f32 = 35.0;
/// Below this one the aim is a zoomed scope's: well under a plain aim's, so no gun's falls on both sides.
const SCOPE_FOV: f32 = 25.0;

/// The aim's speed: in a zoomed scope times the launcher's scope setting
/// and the zoom (a 10 degree scope turns at 10/35 of a 35 degree one), so
/// the picture moves alike at every zoom.
fn aim_speed() -> f32 {
    let fov = f32::from_bits(VIEW_FOV.load(Ordering::Relaxed));
    let aim = sens() * aim_scale();
    if fov.is_finite() && fov > 1.0 && fov < SCOPE_FOV {
        aim * larp_core::controls::with(|c| c.mouse.scope) * fov / AIM_FOV
    } else {
        aim
    }
}

fn invert_y() -> bool {
    std::env::var_os("VICTORY_MOUSE_INVERT_Y").is_some_and(|v| v == "1") || larp_core::controls::with(|c| c.mouse.invert_y)
}

/// Where the follow camera's call to the turn returns (`+0x8f3757` + 5).
const FOLLOW_CALL_RETURN: usize = 0x8f_375c;

/// Where the aim camera's call to the turn returns (`+0x37fd88` + 5).
const AIM_CALL_RETURN: usize = 0x37_fd8d;

/// `VICTORY_MOUSE_KEEPALIVE` (on unless `0`): while the mouse looks, the right stick is
/// held a little left and right in turns, so the title sees a player looking and does
/// not turn the camera back behind them; its turn is dropped here.
pub fn keepalive() -> bool {
    static V: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var_os("VICTORY_MOUSE_KEEPALIVE").is_none_or(|v| v != "0"));
    // The look hook tells the title the player looks itself.
    *V && !look_camera()
}

/// `VICTORY_MOUSE_NO_RECENTER=1`: the title does not turn the camera back sideways while
/// walking. Off by default: its pitch argument is not a plain change (zeroing it pointed
/// the camera at the sky), only the heading one is cleared.
fn no_recenter() -> bool {
    static V: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var_os("VICTORY_MOUSE_NO_RECENTER").is_some_and(|v| v == "1"));
    *V
}

/// A camera's angles that the first turn of a frame writes ([`FOLLOW_CALL_RETURN`]),
/// and those of the second ([`AIM_CALL_RETURN`]), from the camera's start.
const FIRST_ANGLES: usize = 0x10;
const SECOND_ANGLES: usize = 0x1c70;
/// The camera's look input (heading and pitch change of the frame, radians:
/// the block `+0xe4e3d0` fills), and its "the player looks" byte.
const LOOK_INPUT: usize = 0xa70;
const LOOKS: usize = LOOK_INPUT + 0x94;

thread_local! {
    /// The camera the first turn of the frame was called for, and what the
    /// mouse turned it. The title calls both turns one after the other.
    static TURNED: std::cell::Cell<(usize, f32, f32)> = const { std::cell::Cell::new((0, 0.0, 0.0)) };
    /// The same for the turn of [`Leaving`], which both turns take.
    static CARRIED: std::cell::Cell<(usize, f32)> = const { std::cell::Cell::new((0, 0.0)) };
}

/// When the title last wanted to keep a camera on its point ([`KEEP_POINT_RETURN`]).
static KEPT: AtomicU64 = AtomicU64::new(0);

/// Aim, or a shot from the hip, began or ended a moment ago.
fn near_edge(now: Instant) -> bool {
    AIM_EDGE.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| now.duration_since(t).as_millis() < 1500)
        || FIRE_END.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| now.duration_since(t).as_millis() < AFTER_FIRE_MS)
}

/// While the title keeps a camera on a point of the world, tells it what the
/// mouse turned: it then moves the point along (`+0x4200b40`) instead of
/// turning the camera back. Only then: at other times the title would take
/// it for a stick that moves the aim and open the reticle. Both turns of the
/// frame have read the input by now, so nothing turns twice.
///
/// # Safety
/// `camera` is the camera whose second turn is being called.
unsafe fn tell_point(camera: usize, now: Instant) {
    let (turned, dh, dp) = TURNED.take();
    if turned != camera || (dh == 0.0 && dp == 0.0) {
        return;
    }
    let kept = KEPT.load(Ordering::Relaxed);
    if !near_edge(now) && (kept == 0 || now_ms().saturating_sub(kept) > 300) {
        return;
    }
    // SAFETY: the caller's promise; the camera is far larger than these offsets.
    unsafe {
        let h = (camera + LOOK_INPUT) as *mut f32;
        let p = (camera + LOOK_INPUT + 4) as *mut f32;
        h.write(h.read() + dh);
        p.write(p.read() + dp);
        ((camera + LOOKS) as *mut u8).write(1);
    }
}

struct Camera {
    out: usize,
    seen: (i64, i64),
    last: Instant,
    calls: u64,
}

static CAMERAS: Mutex<Vec<Camera>> = Mutex::new(Vec::new());

/// The follow camera's angles (`camera + 0x10`), as its turn was last called.
static FOLLOW_OUT: AtomicUsize = AtomicUsize::new(0);
const CAMERA_BYTES: usize = 0x2000;

/// The follow camera object's bytes, for telling on foot from in a car.
pub fn camera_bytes() -> Option<Vec<u8>> {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let out = FOLLOW_OUT.load(Ordering::Relaxed);
    if out == 0 {
        return None;
    }
    let mut b = vec![0u8; CAMERA_BYTES];
    let mut got = 0usize;
    // SAFETY: our own process; a page gone makes it fail, not fault.
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), (out - 0x10) as *const _, b.as_mut_ptr().cast(), b.len(), &mut got) };
    (ok != 0 && got == b.len()).then_some(b)
}

/// Whether the player is in a vehicle: the follow camera's `+0x53c` is 1 on foot and
/// 2 in a car (F8 car probe, 2026-12-03).
pub fn in_car() -> bool {
    let camera = mode();
    if let Some(vehicle) = crate::game_context::in_vehicle() {
        return vehicle;
    }
    // 2: a car, 3: a motorcycle (F8 probe, 2026-12-04).
    matches!(camera, 2 | 3)
}

/// The follow camera's mode (+0x53c: 1 on foot, 2 car, 3 motorcycle, 4 bicycle, 5 boat; 0: not read).
fn mode() -> u32 {
    let out = FOLLOW_OUT.load(Ordering::Relaxed);
    if out == 0 || !hooked() {
        return 0;
    }
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut v = 0u32;
    let mut got = 0usize;
    // SAFETY: our own process; a page gone makes it fail, not fault.
    let ok = unsafe {
        ReadProcessMemory(GetCurrentProcess(), (out - 0x10 + 0x53c) as *const _, (&mut v as *mut u32).cast(), 4, &mut got)
    };
    let v = if ok != 0 && got == 4 { v } else { u32::MAX };
    static SEEN: Mutex<(usize, u32)> = Mutex::new((0, 0));
    if let Ok(mut seen) = SEEN.lock()
        && *seen != (out, v)
    {
        tracing::info!(out = format_args!("{out:#x}"), mode = v, "mouse direct: the follow camera's mode (1 on foot, 2 car, 3 motorcycle)");
        *seen = (out, v);
    }
    v
}

/// Calls per caller site in the last two seconds, logged when they change
/// (which cameras run on foot, in a car, aiming).
static SITES: Mutex<(Option<Instant>, Vec<(usize, u32)>, String)> = Mutex::new((None, Vec::new(), String::new()));

fn count_site(sp: usize, now: Instant) {
    // SAFETY: the return address the call pushed.
    let site = unsafe { (sp as *const usize).read() }.wrapping_sub(BASE.load(Ordering::Relaxed));
    let mut s = SITES.lock().unwrap_or_else(|e| e.into_inner());
    match s.1.iter_mut().find(|e| e.0 == site) {
        Some(e) => e.1 += 1,
        None => s.1.push((site, 1)),
    }
    let start = *s.0.get_or_insert(now);
    if now.duration_since(start).as_secs() >= 2 {
        let mut list: Vec<(usize, u32)> = std::mem::take(&mut s.1);
        list.sort();
        let shown: Vec<String> = list.iter().map(|e| format!("{:#x}x{}", e.0, e.1)).collect();
        tracing::info!(sites = %shown.join(" "), "mouse direct: cameras running");
        s.0 = Some(now);
    }
}

extern "system" fn on_angles(sp: usize, out: usize, current: usize) {
    let (tx, ty) = (TOTAL_X.load(Ordering::Relaxed), TOTAL_Y.load(Ordering::Relaxed));
    let now = Instant::now();
    count_site(sp, now);
    // SAFETY: the return address the call pushed.
    let site = unsafe { (sp as *const usize).read() }.wrapping_sub(BASE.load(Ordering::Relaxed));
    if site == FOLLOW_CALL_RETURN {
        FOLLOW_RAN.store(now_ms(), Ordering::Relaxed);
        TURNED.set((0, 0.0, 0.0));
    }
    let mut cams = CAMERAS.lock().unwrap_or_else(|e| e.into_inner());
    let i = match cams.iter().position(|c| c.out == out) {
        Some(i) => i,
        None => {
            if cams.len() >= 16 {
                cams.remove(0);
            }
            // SAFETY: the return address the call pushed.
            let ret = unsafe { (sp as *const usize).read() };
            tracing::info!(
                out = format_args!("{out:#x}"),
                from = format_args!("{:#x}", ret.wrapping_sub(BASE.load(Ordering::Relaxed))),
                "mouse direct: a camera turns"
            );
            cams.push(Camera { out, seen: (tx, ty), last: now, calls: 0 });
            cams.len() - 1
        }
    };
    let c = &mut cams[i];
    let (dx, dy) = (tx - c.seen.0, ty - c.seen.1);
    c.seen = (tx, ty);
    // A camera not called for a while starts afresh, not with all the mouse since.
    let fresh = now.duration_since(c.last).as_millis() < 250;
    c.last = now;
    c.calls += 1;
    if !(ACTIVE.load(Ordering::Relaxed) || FORCE.load(Ordering::Relaxed)) {
        return;
    }
    // The follow camera's own change, with the stick still, is its turning back
    // behind the player while walking: PC players turn it themselves.
    if site == FOLLOW_CALL_RETURN {
        FOLLOW_OUT.store(out, Ordering::Relaxed);
    }
    // Only the player's cameras (follow, aim); the third site turns other things.
    // With the look hook in, it turns them.
    if (site != FOLLOW_CALL_RETURN && site != AIM_CALL_RETURN) || look_camera() {
        return;
    }
    if site == AIM_CALL_RETURN {
        // SAFETY: the second turn's angles lie in the camera it is called for.
        unsafe { tell_point(out - SECOND_ANGLES, now) };
    }
    if no_recenter() || keepalive() {
        // The stick then only says "the player looks" (`keepalive`): its turn,
        // and the camera's turning back behind the player, are not kept.
        // SAFETY: the fifth argument, a float in the caller's frame.
        unsafe {
            ((sp + 0x28) as *mut f32).write(0.0);
        }
    }
    if tracing_now(now) {
        // SAFETY: the angles the call reads and the changes it was given.
        let (cur, gh) = unsafe { (((sp + 0x8) as *const usize).read(), ((sp + 0x28) as *const f32).read()) };
        let _ = cur;
        // SAFETY: the out angles, alive (the call writes them).
        let heading = unsafe { (out as *const f32).read_volatile() };
        let edge = AIM_EDGE.lock().unwrap_or_else(|e| e.into_inner()).map(|t| now.duration_since(t).as_millis());
        tracing::info!(
            ms = edge,
            aim = AIM.load(Ordering::Relaxed),
            site = format_args!("{site:#x}"),
            out = format_args!("{out:#x}"),
            dx,
            fresh,
            game_dh = gh,
            heading,
            "mouse trace"
        );
    }
    // The turn's fifth argument, a float in the caller's frame.
    let heading_change = (sp + 0x28) as *mut f32;
    let moved = fresh && (dx != 0 || dy != 0);
    if site == FOLLOW_CALL_RETURN {
        let turn = if moved { -(dx as f32) * if AIM.load(Ordering::Relaxed) { aim_speed() } else { sens() } } else { 0.0 };
        let view = f32::from_bits(VIEW_HEADING.load(Ordering::Relaxed));
        // SAFETY: the angles the turn starts from and those it writes, and the change it is given.
        let (had, to) = unsafe { ((out as *const f32).read_volatile(), (current as *const f32).read() + heading_change.read() + turn) };
        let on_foot = !in_car();
        let mut l = LEAVING.lock().unwrap_or_else(|e| e.into_inner());
        let more = l.turn(out, had, view, to, turn, on_foot, now);
        if more != 0.0 && !std::mem::replace(&mut l.logged, true) {
            tracing::info!(had, to, turned = more, "mouse direct: out of first person, the follow camera is turned to where the player looked");
        }
        drop(l);
        CARRIED.set((out - FIRST_ANGLES, more));
        // SAFETY: the fifth argument.
        unsafe { heading_change.write(heading_change.read() + more) };
    } else {
        let (camera, more) = CARRIED.take();
        if camera == out - SECOND_ANGLES {
            // SAFETY: the fifth argument.
            unsafe { heading_change.write(heading_change.read() + more) };
        }
    }
    if !moved {
        return;
    }
    let k = if AIM.load(Ordering::Relaxed) { aim_speed() } else { sens() };
    let dh = -(dx as f32) * k;
    let dp = if invert_y() { dy as f32 * k } else { -(dy as f32) * k };
    if site == FOLLOW_CALL_RETURN {
        TURNED.set((out - FIRST_ANGLES, dh, dp));
    }
    // SAFETY: the fifth and sixth arguments, floats in the caller's frame.
    unsafe {
        let h = (sp + 0x28) as *mut f32;
        let p = (sp + 0x30) as *mut f32;
        h.write(h.read() + dh);
        p.write(p.read() + dp);
    }
}

fn stub(stub: usize, function: usize, head: &[u8], callback: usize, skippable: bool) -> Option<Vec<u8>> {
    // push rcx, rdx, r8, r9, r10, r11, rax
    let mut c = vec![0x51, 0x52, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x53, 0x50];
    // sub rsp, 80h
    c.extend([0x48, 0x81, 0xec, 0x80, 0x00, 0x00, 0x00]);
    // movups [rsp+20h+16*i], xmm0..xmm5
    for i in 0..6u8 {
        c.extend([0x0f, 0x11, 0x44 | (i << 3), 0x24, 0x20 + 16 * i]);
    }
    // mov r8, rcx (the first argument, third for ours)
    c.extend([0x49, 0x89, 0xc8]);
    // lea rcx, [rsp + 80h + 38h] (the stack at the function's entry)
    c.extend([0x48, 0x8d, 0x8c, 0x24]);
    c.extend(0xb8u32.to_le_bytes());
    // mov rax, imm64; call rax
    c.extend([0x48, 0xb8]);
    c.extend((callback as u64).to_le_bytes());
    c.extend([0xff, 0xd0]);
    if skippable {
        // test eax, eax (ours: nonzero skips the function); kept through the restores below.
        c.extend([0x85, 0xc0]);
    }
    for i in 0..6u8 {
        c.extend([0x0f, 0x10, 0x44 | (i << 3), 0x24, 0x20 + 16 * i]);
    }
    // lea rsp, [rsp + 80h] (no flags touched)
    c.extend([0x48, 0x8d, 0xa4, 0x24, 0x80, 0x00, 0x00, 0x00]);
    // pop rax, r11, r10, r9, r8, rdx, rcx
    c.extend([0x58, 0x41, 0x5b, 0x41, 0x5a, 0x41, 0x59, 0x41, 0x58, 0x5a, 0x59]);
    if skippable {
        // jz over the ret: run the function; else return from it untouched.
        c.extend([0x74, 0x01, 0xc3]);
    }
    c.extend(head);
    c.push(0xe9);
    let end = stub + c.len() + 4;
    c.extend(i32::try_from((function + head.len()) as i64 - end as i64).ok()?.to_le_bytes());
    Some(c)
}

/// Puts a jump to a stub calling `callback(entry stack, rdx, rcx)` over `head` at `at`.
///
/// # Safety
/// The image stays mapped, nothing runs its code yet.
unsafe fn hook(base: usize, size: usize, at: usize, head: &[u8], callback: usize, skippable: bool, what: &str) -> bool {
    use crate::sas_code::{matches, write_code};
    // SAFETY: as the caller says.
    match unsafe { matches(base, size, at, head) } {
        Ok(true) => {}
        other => {
            tracing::warn!(?other, what, "mouse direct: bytes differ, not hooked");
            return false;
        }
    }
    let function = base + at;
    let Some(place) = crate::sas_code::near(function) else {
        tracing::warn!(what, "mouse direct: no room near the title's code");
        return false;
    };
    let Some(code) = stub(place, function, head, callback, skippable) else {
        return false;
    };
    let Ok(rel) = i32::try_from(place as i64 - (function + 5) as i64) else {
        return false;
    };
    let mut jump = vec![0xe9];
    jump.extend(rel.to_le_bytes());
    jump.resize(head.len(), 0x90);
    // SAFETY: our fresh code memory; then the function's whole first instructions.
    unsafe {
        std::ptr::copy_nonoverlapping(code.as_ptr(), place as *mut u8, code.len());
        if let Err(why) = write_code(function, &jump) {
            tracing::warn!(why, what, "mouse direct: not hooked");
            return false;
        }
    }
    true
}

/// The title's `+0x5720c90(camera, angles)`: sets a camera's angles from others. With the
/// mouse looking the camera is already where aim left it, so a re-alignment near aim is
/// skipped, except the title's keeping the point looked at ([`KEEP_POINT_RETURN`]).
const SET_AT: usize = 0x572_0c90;
/// push r14; push rsi; push rdi; push rbx; sub rsp, 38h
const SET_HEAD: [u8; 9] = [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x38];

/// Where `+0xed4c80`'s call returns. Going into aim (or a scope) and out of it the view moves
/// from behind the player to the eye and back; for about 0.6 s the title turns the camera to
/// the point of the world that was in the middle of the screen, so it stays there
/// (`+0x123dfe0`). Skipped, a scope opened beside what the player looked at (the user,
/// 2026-12-07: above it and to the left). The point follows the look input, where the
/// mouse's turn was missing: that held the camera still; now see [`tell_point`].
const KEEP_POINT_RETURN: usize = 0xed_4d84;

/// When aim last ended.
static AIM_END: Mutex<Option<Instant>> = Mutex::new(None);

extern "system" fn on_set_angles(sp: usize, angles: usize, camera: usize) -> u32 {
    let out = FOLLOW_OUT.load(Ordering::Relaxed);
    if out == 0 || !ACTIVE.load(Ordering::Relaxed) {
        return 0;
    }
    let now = Instant::now();
    let follow = camera + 0x10 == out;
    // In an aircraft the follow camera swings back behind it at once: with
    // the mouse looking, it stays where the mouse left it.
    if crate::game_context::in_air() {
        static AIR_LOGGED: AtomicUsize = AtomicUsize::new(0);
        if follow && AIR_LOGGED.fetch_add(1, Ordering::Relaxed) < 10 {
            // SAFETY: the return address the call pushed.
            let ret = unsafe { (sp as *const usize).read() };
            tracing::info!(from = format_args!("{:#x}", ret.wrapping_sub(BASE.load(Ordering::Relaxed))), "mouse direct: a re-alignment of the follow camera in an aircraft, skipped");
        }
        return u32::from(follow);
    }
    // SAFETY: the return address the call pushed.
    let from = unsafe { (sp as *const usize).read() }.wrapping_sub(BASE.load(Ordering::Relaxed));
    let keeps_point = from == KEEP_POINT_RETURN;
    if keeps_point && follow {
        KEPT.store(now_ms(), Ordering::Relaxed);
    }
    // Going into aim and out of it.
    if !near_edge(now) {
        return 0;
    }
    static LOGGED: AtomicUsize = AtomicUsize::new(0);
    if LOGGED.fetch_add(1, Ordering::Relaxed) < 40 {
        // SAFETY: the angles the camera has and those the call gives it (heading, pitch).
        let (had, wanted) = unsafe { (((camera + FIRST_ANGLES) as *const [f32; 2]).read(), (angles as *const [f32; 2]).read()) };
        tracing::info!(
            from = format_args!("{from:#x}"),
            follow,
            aim = AIM.load(Ordering::Relaxed),
            camera = format_args!("{camera:#x}"),
            heading = wanted[0] - had[0],
            pitch = wanted[1] - had[1],
            kept = keeps_point || !follow,
            "mouse direct: a camera's re-alignment near an aim edge"
        );
    }
    u32::from(follow && !keeps_point)
}

/// # Safety
/// The image stays mapped, nothing runs its code yet.
pub unsafe fn apply_asked(base: usize, size: usize) {
    if !asked() {
        return;
    }
    BASE.store(base, Ordering::Relaxed);
    // SAFETY: as the caller says.
    if !unsafe { hook(base, size, AT, &HEAD, on_angles as *const () as usize, false, "turn") } {
        return;
    }
    HOOKED.store(true, Ordering::Relaxed);
    // SAFETY: as the caller says.
    let set = unsafe { hook(base, size, SET_AT, &SET_HEAD, on_set_angles as *const () as usize, true, "set angles") };
    tracing::info!(sens = sens(), set, "mouse direct: the camera's turn is hooked (VICTORY_MOUSE_DIRECT)");
}

/// The raw mouse counts so far (x, y).
pub fn totals() -> (i64, i64) {
    (TOTAL_X.load(Ordering::Relaxed), TOTAL_Y.load(Ordering::Relaxed))
}

/// The follow camera ran this long ago at most: it is the one shown.
const RUNNING_MS: u64 = 500;

/// The mouse may turn the camera itself: on foot, in a car and on a
/// motorcycle (0 not read yet) always, in any other vehicle while the follow
/// camera runs. Its mode there is no fixed number (an excavator goes from 3
/// to 4 seconds after getting in, the log of 2026-12-06; bicycles have 4,
/// boats 5), and as a stick the mouse turned the same camera far too slowly.
pub fn known_camera() -> bool {
    direct_in(mode(), in_car(), FOLLOW_RAN.load(Ordering::Relaxed), now_ms())
}

fn direct_in(mode: u32, vehicle: bool, ran: u64, now: u64) -> bool {
    match mode {
        0..=3 => true,
        u32::MAX => false,
        _ => vehicle && ran != 0 && now.saturating_sub(ran) < RUNNING_MS,
    }
}

/// When the follow camera's turn was last called ([`now_ms`]; 0: never).
static FOLLOW_RAN: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    static START: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
    START.elapsed().as_millis() as u64 + 1
}

#[cfg(test)]
mod tests {
    use super::{KEPT, LOOK_INPUT, LOOKS, Leaving, TURNED, direct_in, now_ms, tell_point, wrapped};
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    #[test]
    fn out_of_first_person_the_camera_looks_where_the_player_did() {
        use std::f32::consts::PI;
        let mut l = Leaving { first: false, first_out: 0, left: None, ended: None, offset: None, seen: (0.0, 0), logged: true };
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        // The follow camera's heading is the view's turned round (and it stands a little aside).
        for n in 0..30 {
            let view = n as f32 * 0.3;
            assert_eq!(l.turn(1, wrapped(view + PI + 0.1), view, 0.0, 0.0, true, at(0)), 0.0);
        }
        assert!(wrapped(l.offset.unwrap() - PI).abs() < 1e-5);
        l.set_first(true, true, 0.0, at(100));
        assert_eq!(l.turn(2, 0.5, 0.5, 0.5, 0.0, true, at(200)), 0.0);
        l.set_first(false, true, 1.0, at(300));
        // The first-person camera is left alone, the new one turned, and only once.
        assert_eq!(l.turn(2, 1.0, 1.0, 1.0, 0.0, true, at(310)), 0.0);
        let more = l.turn(3, 0.0, 1.0, 1.0, 0.0, true, at(340));
        assert!(wrapped(1.0 + more - (1.0 + PI)).abs() < 1e-5);
        // The mouse still turns it.
        let to = wrapped(1.0 + PI + 0.2);
        assert!(l.turn(3, 0.0, 1.0, to, 0.2, true, at(370)).abs() < 1e-5);
        assert_eq!(l.turn(3, 0.0, 1.0, 0.0, 0.0, true, at(1000)), 0.0);
        // In a vehicle it is the title's.
        l.set_first(true, false, 0.0, at(2000));
        l.set_first(false, false, 1.0, at(3000));
        assert_eq!(l.turn(4, 0.0, 1.0, 1.0, 0.0, false, at(3100)), 0.0);
    }

    #[test]
    fn the_kept_point_moves_with_the_mouse() {
        let mut camera = vec![0u32; 0x2000 / 4];
        let at = camera.as_mut_ptr() as usize;
        let tell = |turned: (usize, f32, f32)| {
            TURNED.set(turned);
            // SAFETY: the buffer is as large as a camera.
            unsafe { tell_point(at, Instant::now()) };
        };
        // No point is kept, then another camera was turned.
        tell((at, 0.25, -0.5));
        KEPT.store(now_ms(), Ordering::Relaxed);
        tell((at + 0x10, 0.25, -0.5));
        // SAFETY: inside the buffer, which is `u32`s.
        let read = |o: usize| unsafe { ((at + o) as *const u32).read_volatile() };
        assert_eq!((read(LOOK_INPUT), read(LOOK_INPUT + 4), read(LOOKS)), (0, 0, 0));
        tell((at, 0.25, -0.5));
        assert_eq!((f32::from_bits(read(LOOK_INPUT)), f32::from_bits(read(LOOK_INPUT + 4)), read(LOOKS)), (0.25, -0.5, 1));
        // One turn is told once.
        // SAFETY: as above.
        unsafe { tell_point(at, Instant::now()) };
        assert_eq!(f32::from_bits(read(LOOK_INPUT)), 0.25);
    }

    #[test]
    fn the_mouse_turns_every_vehicles_follow_camera() {
        // An excavator's mode changes while it is driven.
        assert!(direct_in(3, true, 1000, 1010));
        assert!(direct_in(4, true, 1000, 1010));
        assert!(direct_in(7, true, 1000, 1010));
        // Another camera is shown, or none of these is in a vehicle.
        assert!(!direct_in(4, true, 1000, 2000));
        assert!(!direct_in(4, true, 0, 10));
        assert!(!direct_in(4, false, 1000, 1010));
        assert!(!direct_in(u32::MAX, true, 1000, 1010));
    }
}
