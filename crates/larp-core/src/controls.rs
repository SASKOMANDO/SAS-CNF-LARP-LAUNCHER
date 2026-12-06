//! The keyboard and mouse controls, one table per kind of vehicle
//! (`controls.ini` in `%LOCALAPPDATA%\sas`; `SAS_CONTROLS`: another
//! file). The launcher's Controls tab writes it; the game reads it at start
//! and again within a second of a change.
//!
//! Each table gives every control of the stand-in pad up to [`SLOTS`] keys
//! (keyboard keys or mouse buttons). The mouse's movement always turns the
//! camera; in aircraft, while [`Mouse::steer_key`] is held, it moves the
//! left stick instead (as GTA V's mouse flight).

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Instant, SystemTime};

use crate::pad::PadControl;

/// Where the player is: which table is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Context {
    Foot,
    Car,
    Motorcycle,
    Bicycle,
    Air,
    Construction,
    Boat,
    /// A menu with tabs (pause menu, map, settings).
    Menu,
}

impl Context {
    pub const ALL: [Self; 8] =
        [Self::Foot, Self::Car, Self::Motorcycle, Self::Bicycle, Self::Air, Self::Construction, Self::Boat, Self::Menu];

    /// The section's name in the file.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Foot => "foot",
            Self::Car => "car",
            Self::Motorcycle => "motorcycle",
            Self::Bicycle => "bicycle",
            Self::Air => "air",
            Self::Construction => "construction",
            Self::Boat => "boat",
            Self::Menu => "menu",
        }
    }

    /// What the launcher calls it.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Foot => "On foot",
            Self::Car => "Cars",
            Self::Motorcycle => "Motorcycles",
            Self::Bicycle => "Bicycles",
            Self::Air => "Aircraft (helicopters, planes)",
            Self::Construction => "Construction & utility",
            Self::Boat => "Boats & water",
            Self::Menu => "Menus & map",
        }
    }

    const fn index(self) -> usize {
        self as usize
    }

    fn from_index(i: u8) -> Self {
        Self::ALL.get(usize::from(i)).copied().unwrap_or(Self::Foot)
    }
}

/// Keys per control.
pub const SLOTS: usize = 3;
/// The keys of a control (0: none).
pub type Keys = [u8; SLOTS];
/// Controls of the pad.
pub const CONTROLS: usize = PadControl::ALL.len();

/// Stands for the mouse's movement (not a Windows key code).
pub const MOUSE_MOVE: u8 = 0xFF;

/// Mouse settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Mouse {
    /// Camera turn speed, times the default.
    pub look: f32,
    /// Times `look` while aiming (right button).
    pub aim: f32,
    /// Times `aim` in a zoomed scope (a sniper's), which also turns slower
    /// the further it zooms (by its field of view).
    pub scope: f32,
    /// Times `look` in vehicles.
    pub vehicle: f32,
    /// The mouse in minigames (hotwiring and the like), times the default.
    pub minigame: f32,
    /// Mouse up looks down.
    pub invert_y: bool,
    /// Held in aircraft: the mouse moves the left stick (0: never; the
    /// middle button by default, as the left one shoots).
    pub steer_key: u8,
    /// Mouse flight speed, times the default.
    pub steer: f32,
    /// Mouse flight: mouse forward lifts the nose (instead of lowering it).
    pub steer_invert: bool,
}

impl Default for Mouse {
    fn default() -> Self {
        Self { look: 1.0, aim: 0.5, scope: 0.75, vehicle: 1.0, minigame: 1.0, invert_y: false, steer_key: 0x01, steer: 1.0, steer_invert: false }
    }
}

/// The defaults' layout: a file written for an older one gets the tables
/// (and the mouse flight key) of this one. 2: GTA V on PC (the Vertex kit's
/// table), with the menu table and three keys a control. 4: Caps Lock is
/// L3 and R3 at once (the special ability) outside menus, added to a file
/// of layout 3 where it keeps the rest.
pub const LAYOUT: u32 = 4;

/// Everything in the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Controls {
    /// The keyboard and mouse layout is on.
    pub enabled: bool,
    /// The mouse turns the camera itself (no stick emulation).
    pub direct_mouse: bool,
    /// Key caps in the game's button prompts.
    pub key_prompts: bool,
    /// The on-screen key display (F12) starts shown.
    pub keys_overlay: bool,
    pub mouse: Mouse,
    tables: [[Keys; CONTROLS]; Context::ALL.len()],
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            enabled: true,
            direct_mouse: true,
            key_prompts: true,
            keys_overlay: false,
            mouse: Mouse::default(),
            tables: Context::ALL.map(default_table),
        }
    }
}

const LSHIFT: u8 = 0xA0;
const LCTRL: u8 = 0xA2;
const LALT: u8 = 0xA4;
const LMB: u8 = 0x01;
const RMB: u8 = 0x02;
const MMB: u8 = 0x04;
const MOUSE4: u8 = 0x05;
const MOUSE5: u8 = 0x06;
const CAPS: u8 = 0x14;

/// The defaults: the title's pad layout with keys as GTA V (Enhanced) on PC,
/// as the Vertex native KBM kit's table (`native-keys.default.txt`) binds
/// them, each key on the pad control of the title's own action for it.
#[must_use]
pub fn default_table(context: Context) -> [Keys; CONTROLS] {
    use PadControl as P;
    let mut t = [[0u8; SLOTS]; CONTROLS];
    let mut set = |c: P, keys: Keys| t[c as usize] = keys;
    // What every table starts from: on foot.
    set(P::Menu, [0x1B, b'P', 0]);
    set(P::View, [b'M', 0, 0]);
    set(P::A, [0x20, 0x0D, 0]);
    set(P::B, [LCTRL, 0x08, 0]);
    set(P::X, [b'R', b'X', 0]);
    set(P::Y, [b'E', 0, 0]);
    set(P::Up, [b'T', 0x26, 0]);
    set(P::Down, [b'Z', 0x28, 0]);
    set(P::Left, [0x25, 0, 0]);
    set(P::Right, [0x27, 0, 0]);
    set(P::LeftShoulder, [0x09, 0, 0]);
    set(P::RightShoulder, [b'Q', 0, 0]);
    // Caps Lock: L3 and R3 together, the special ability (Shift + C works too).
    set(P::LeftStick, [LSHIFT, CAPS, 0]);
    set(P::RightStick, [b'C', MMB, CAPS]);
    set(P::LeftTrigger, [RMB, 0, 0]);
    set(P::RightTrigger, [LMB, b'F', 0]);
    set(P::LeftStickUp, [b'W', 0, 0]);
    set(P::LeftStickDown, [b'S', 0, 0]);
    set(P::LeftStickLeft, [b'A', 0, 0]);
    set(P::LeftStickRight, [b'D', 0, 0]);
    set(P::RightStickUp, [MOUSE_MOVE, b'I', 0]);
    set(P::RightStickDown, [MOUSE_MOVE, b'K', 0]);
    set(P::RightStickLeft, [MOUSE_MOVE, b'J', 0]);
    set(P::RightStickRight, [MOUSE_MOVE, b'L', 0]);
    match context {
        Context::Foot => {}
        Context::Car | Context::Motorcycle | Context::Bicycle | Context::Construction | Context::Boat => {
            // W gas (RT), S brake / reverse (LT), A / D steer, Space handbrake
            // (A), H headlights (B), E exit (Y), Shift horn (L3), LMB shoot
            // (RB); Alt / Ctrl the left stick up / down: lean forward / back
            // on a motorcycle (a wheelie), an excavator's arm.
            set(P::B, [b'H', 0x08, 0]);
            set(P::RightShoulder, [LMB, b'Q', 0]);
            set(P::LeftTrigger, [b'S', 0, 0]);
            set(P::RightTrigger, [b'W', 0, 0]);
            set(P::LeftStickUp, [LALT, 0, 0]);
            set(P::LeftStickDown, [LCTRL, 0, 0]);
            if context == Context::Bicycle {
                // Shift pedals (A, tapped), Space jumps (B), H rings (L3).
                set(P::A, [LSHIFT, 0, 0]);
                set(P::B, [0x20, 0x08, 0]);
                set(P::LeftStick, [b'H', CAPS, 0]);
            }
        }
        Context::Air => {
            // W / S throttle up / down (RT / LT); A / D and the number pad
            // steer (left stick: LB in the air opens the game's wheel menu,
            // so nothing is on it), and the left mouse button held: the
            // mouse is the left stick.
            // Tab the weapon wheel (LB), Space fires (RB), Enter A.
            set(P::A, [0x0D, 0, 0]);
            set(P::B, [b'H', 0x08, 0]);
            set(P::LeftShoulder, [0x09, 0, 0]);
            set(P::RightShoulder, [0x20, 0, 0]);
            set(P::LeftTrigger, [b'S', 0, 0]);
            set(P::RightTrigger, [b'W', 0, 0]);
            set(P::LeftStickUp, [0x68, 0x26, 0]);
            set(P::LeftStickDown, [0x65, 0x28, 0]);
            set(P::LeftStickLeft, [b'A', 0x64, 0]);
            set(P::LeftStickRight, [b'D', 0x66, 0]);
            set(P::Left, [0, 0, 0]);
            set(P::Right, [0, 0, 0]);
            set(P::Up, [b'T', 0, 0]);
            set(P::Down, [b'Z', 0, 0]);
        }
        Context::Menu => {
            // A menu with tabs (pause menu, map, a shop with tabs: shops
            // without keep the on-foot table so E stays their Y): the on-foot
            // keys, but Q / E step the tabs (LB / RB), and Tab is Y.
            set(P::Y, [0x09, 0, 0]);
            set(P::LeftShoulder, [b'Q', 0, 0]);
            set(P::RightShoulder, [b'E', 0, 0]);
            // No special ability in a menu.
            set(P::LeftStick, [LSHIFT, 0, 0]);
            set(P::RightStick, [b'C', MMB, 0]);
        }
    }
    t
}

impl Controls {
    /// The keys of `control` in `context`.
    #[must_use]
    pub fn keys(&self, context: Context, control: PadControl) -> Keys {
        self.tables[context.index()][control as usize]
    }

    pub fn set_keys(&mut self, context: Context, control: PadControl, keys: Keys) {
        self.tables[context.index()][control as usize] = keys;
    }

    /// Layout 3 to 4: Caps Lock on L3 and R3 in each table but the menu's,
    /// in a free slot, where the table binds Caps Lock to nothing yet.
    fn add_ability_caps(&mut self) {
        for context in Context::ALL.into_iter().filter(|&c| c != Context::Menu) {
            let table = &mut self.tables[context.index()];
            if table.iter().flatten().any(|&k| k == CAPS) {
                continue;
            }
            for control in [PadControl::LeftStick, PadControl::RightStick] {
                if let Some(slot) = table[control as usize].iter_mut().find(|k| **k == 0) {
                    *slot = CAPS;
                }
            }
        }
    }

    /// `context`'s table back to its defaults.
    pub fn reset(&mut self, context: Context) {
        self.tables[context.index()] = default_table(context);
    }

    /// Whether a key of `control` is held, by `down` (a key code: true while
    /// held). Left and right Shift, Ctrl and Alt count as one.
    pub fn held(&self, context: Context, control: PadControl, down: &impl Fn(u8) -> bool) -> bool {
        self.keys(context, control).iter().any(|&k| k != 0 && k != MOUSE_MOVE && held_key(k, down))
    }

    /// The file's text.
    #[must_use]
    pub fn to_text(&self) -> String {
        let b = |v: bool| if v { "1" } else { "0" };
        let m = &self.mouse;
        let mut s = String::from(
            "# SAS keyboard and mouse controls (the launcher's Controls tab writes this).\n\
             # Each control: up to three keys, comma separated; '-' for none. Mouse: LMB RMB MMB Mouse4 Mouse5,\n\
             # 'Mouse' its movement. Changes apply while playing within a second.\n\n[general]\n",
        );
        s += &format!(
            "layout = {LAYOUT}\nenabled = {}\ndirect_mouse = {}\nkey_prompts = {}\nkeys_overlay = {}\n\n[mouse]\n",
            b(self.enabled),
            b(self.direct_mouse),
            b(self.key_prompts),
            b(self.keys_overlay)
        );
        s += &format!(
            "look = {}\naim = {}\nscope = {}\nvehicle = {}\nminigame = {}\ninvert_y = {}\nsteer_key = {}\nsteer = {}\nsteer_invert = {}\n",
            m.look,
            m.aim,
            m.scope,
            m.vehicle,
            m.minigame,
            b(m.invert_y),
            key_name(m.steer_key).unwrap_or("-"),
            m.steer,
            b(m.steer_invert)
        );
        for context in Context::ALL {
            s += &format!("\n[{}]\n", context.key());
            for &control in PadControl::ALL {
                let keys: Vec<&str> = self.keys(context, control).iter().filter(|&&k| k != 0).filter_map(|&k| key_name(k)).collect();
                let keys = if keys.is_empty() { "-".to_owned() } else { keys.join(", ") };
                s += &format!("{} = {keys}\n", control_key(control));
            }
        }
        s
    }

    /// Read from the file's text; what is missing or wrong keeps its default.
    #[must_use]
    pub fn from_text(text: &str) -> Self {
        let mut c = Self::default();
        let mut section = String::new();
        let mut layout = 1;
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                section = name.trim().to_ascii_lowercase();
                continue;
            }
            let Some((name, value)) = line.split_once('=') else { continue };
            let (name, value) = (name.trim(), value.trim());
            let flag = matches!(value, "1" | "true" | "yes" | "on");
            let number = value.parse::<f32>().ok().filter(|v| v.is_finite() && *v > 0.0 && *v <= 20.0);
            match (section.as_str(), name) {
                ("general", "layout") => layout = value.parse().unwrap_or(1),
                ("general", "enabled") => c.enabled = flag,
                ("general", "direct_mouse") => c.direct_mouse = flag,
                ("general", "key_prompts") => c.key_prompts = flag,
                ("general", "keys_overlay") => c.keys_overlay = flag,
                ("mouse", "look") => c.mouse.look = number.unwrap_or(c.mouse.look),
                ("mouse", "aim") => c.mouse.aim = number.unwrap_or(c.mouse.aim),
                ("mouse", "scope") => c.mouse.scope = number.unwrap_or(c.mouse.scope),
                ("mouse", "vehicle") => c.mouse.vehicle = number.unwrap_or(c.mouse.vehicle),
                ("mouse", "minigame") => c.mouse.minigame = number.unwrap_or(c.mouse.minigame),
                ("mouse", "invert_y") => c.mouse.invert_y = flag,
                ("mouse", "steer_key") => c.mouse.steer_key = key_code(value).unwrap_or(0),
                ("mouse", "steer") => c.mouse.steer = number.unwrap_or(c.mouse.steer),
                ("mouse", "steer_invert") => c.mouse.steer_invert = flag,
                (table, name) => {
                    let Some(context) = Context::ALL.into_iter().find(|c| c.key() == table) else { continue };
                    let Some(&control) = PadControl::ALL.iter().find(|&&p| control_key(p) == name) else { continue };
                    let mut keys = [0u8; SLOTS];
                    for (slot, key) in value.split(',').filter_map(|k| key_code(k.trim())).take(SLOTS).enumerate() {
                        keys[slot] = key;
                    }
                    c.set_keys(context, control, keys);
                }
            }
        }
        if layout == 3 {
            c.add_ability_caps();
        } else if layout < LAYOUT {
            // An older layout's tables: this one's defaults.
            let fresh = Self::default();
            c.tables = fresh.tables;
            c.mouse.steer_key = fresh.mouse.steer_key;
        }
        c
    }

    /// Writes the file.
    ///
    /// # Errors
    /// When the file cannot be written.
    pub fn save(&self) -> std::io::Result<()> {
        let path = path().ok_or_else(|| std::io::Error::other("no user folder"))?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, self.to_text())
    }

    /// Reads the file (the defaults when there is none).
    #[must_use]
    pub fn load() -> Self {
        path().and_then(|p| std::fs::read_to_string(p).ok()).map_or_else(Self::default, |t| Self::from_text(&t))
    }
}

fn held_key(key: u8, down: &impl Fn(u8) -> bool) -> bool {
    match key {
        0xA0 | 0xA1 => down(0xA0) || down(0xA1),
        0xA2 | 0xA3 => down(0xA2) || down(0xA3),
        0xA4 | 0xA5 => down(0xA4) || down(0xA5),
        k => down(k),
    }
}

/// The file: `SAS_CONTROLS`, else `%LOCALAPPDATA%\sas\controls.ini`.
#[must_use]
pub fn path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("SAS_CONTROLS").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let base = std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("XDG_CONFIG_HOME"))?;
    Some(PathBuf::from(base).join("sas").join("controls.ini"))
}

struct Live {
    controls: Controls,
    modified: Option<SystemTime>,
    looked: Instant,
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);
static FIXED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Puts `controls` in force and never reads the file (tests).
pub fn fix(controls: Controls) {
    FIXED.store(true, Ordering::Relaxed);
    *LIVE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
        Some(Live { controls, modified: None, looked: Instant::now() });
}

/// Runs `f` on the controls in force, read again from the file when it
/// changed (looked at once a second at most).
pub fn with<R>(f: impl FnOnce(&Controls) -> R) -> R {
    let mut live = LIVE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let modified = || path().and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok());
    match live.as_mut() {
        None => {
            *live = Some(Live { controls: Controls::load(), modified: modified(), looked: Instant::now() });
        }
        Some(l) if !FIXED.load(Ordering::Relaxed) && l.looked.elapsed().as_millis() >= 1000 => {
            l.looked = Instant::now();
            let now = modified();
            if now != l.modified {
                l.modified = now;
                l.controls = Controls::load();
                tracing::info!("controls: read again (controls.ini changed)");
            }
        }
        Some(_) => {}
    }
    f(&live.as_ref().expect("set above").controls)
}

static CONTEXT: AtomicU8 = AtomicU8::new(0);

/// Where the player is now (set by the input poll).
pub fn set_context(context: Context) {
    let was = CONTEXT.swap(context.index() as u8, Ordering::Relaxed);
    if was != context.index() as u8 {
        tracing::info!(context = context.key(), "controls: the table in use");
    }
}

#[must_use]
pub fn context() -> Context {
    Context::from_index(CONTEXT.load(Ordering::Relaxed))
}

/// A control's name in the file.
#[must_use]
pub const fn control_key(control: PadControl) -> &'static str {
    match control {
        PadControl::Menu => "menu",
        PadControl::View => "view",
        PadControl::A => "a",
        PadControl::B => "b",
        PadControl::X => "x",
        PadControl::Y => "y",
        PadControl::Up => "dpad_up",
        PadControl::Down => "dpad_down",
        PadControl::Left => "dpad_left",
        PadControl::Right => "dpad_right",
        PadControl::LeftShoulder => "lb",
        PadControl::RightShoulder => "rb",
        PadControl::LeftStick => "l3",
        PadControl::RightStick => "r3",
        PadControl::LeftTrigger => "lt",
        PadControl::RightTrigger => "rt",
        PadControl::LeftStickUp => "left_stick_up",
        PadControl::LeftStickDown => "left_stick_down",
        PadControl::LeftStickLeft => "left_stick_left",
        PadControl::LeftStickRight => "left_stick_right",
        PadControl::RightStickUp => "right_stick_up",
        PadControl::RightStickDown => "right_stick_down",
        PadControl::RightStickLeft => "right_stick_left",
        PadControl::RightStickRight => "right_stick_right",
    }
}

/// The pad control's name, as the launcher shows it.
#[must_use]
pub const fn control_pad_name(control: PadControl) -> &'static str {
    match control {
        PadControl::Menu => "Menu",
        PadControl::View => "View",
        PadControl::A => "A",
        PadControl::B => "B",
        PadControl::X => "X",
        PadControl::Y => "Y",
        PadControl::Up => "D-pad up",
        PadControl::Down => "D-pad down",
        PadControl::Left => "D-pad left",
        PadControl::Right => "D-pad right",
        PadControl::LeftShoulder => "LB",
        PadControl::RightShoulder => "RB",
        PadControl::LeftStick => "L3",
        PadControl::RightStick => "R3",
        PadControl::LeftTrigger => "LT",
        PadControl::RightTrigger => "RT",
        PadControl::LeftStickUp => "Left stick up",
        PadControl::LeftStickDown => "Left stick down",
        PadControl::LeftStickLeft => "Left stick left",
        PadControl::LeftStickRight => "Left stick right",
        PadControl::RightStickUp => "Right stick up",
        PadControl::RightStickDown => "Right stick down",
        PadControl::RightStickLeft => "Right stick left",
        PadControl::RightStickRight => "Right stick right",
    }
}

/// What a control does in `context` (the title's own layout).
#[must_use]
pub fn action(context: Context, control: PadControl) -> &'static str {
    use Context as C;
    use PadControl as P;
    if context == C::Menu {
        return match control {
            P::Menu => "Pause menu",
            P::View => "Map",
            P::A => "Accept",
            P::B => "Back",
            P::X => "Option",
            P::Y => "Extra option",
            P::Up => "Up",
            P::Down => "Down",
            P::Left => "Left",
            P::Right => "Right",
            P::LeftShoulder => "Tab left",
            P::RightShoulder => "Tab right",
            P::LeftStick => "Left stick click",
            P::RightStick => "Right stick click",
            P::LeftTrigger => "Second tabs left",
            P::RightTrigger => "Second tabs right / zoom",
            P::LeftStickUp => "Move up",
            P::LeftStickDown => "Move down",
            P::LeftStickLeft => "Move left",
            P::LeftStickRight => "Move right",
            P::RightStickUp => "Scroll / rotate up",
            P::RightStickDown => "Scroll / rotate down",
            P::RightStickLeft => "Rotate left",
            P::RightStickRight => "Rotate right",
        };
    }
    match (context, control) {
        (_, P::Menu) => "Pause menu",
        (_, P::View) => "Map",
        (C::Foot, P::A) => "Jump / climb",
        (C::Bicycle, P::A) => "Pedal (tap)",
        (C::Bicycle, P::B) => "Jump",
        (C::Air, P::A) => "Special / strafe",
        (_, P::A) => "Handbrake",
        (C::Foot, P::B) => "Crouch",
        (C::Air, P::B) => "Yaw right",
        (_, P::B) => "Headlights / boost",
        (C::Foot, P::X) => "Reload / melee",
        (C::Air, P::X) => "Yaw left",
        (_, P::X) => "Reload",
        (C::Foot, P::Y) => "Interact / enter vehicle",
        (_, P::Y) => "Exit vehicle",
        (_, P::Up) => "Phone",
        (_, P::Down) => "Objective / minimap",
        (C::Foot, P::Left) => "Radio / weapon wheel left",
        (C::Air, P::Left) => "Radio",
        (_, P::Left) => "Radio",
        (C::Foot, P::Right) => "Partner menu / talk",
        (_, P::Right) => "Headlights / next weapon",
        (C::Foot, P::LeftShoulder) => "Weapon wheel",
        (_, P::LeftShoulder) => "Weapons (hold; mouse buttons step)",
        (C::Foot, P::RightShoulder) => "Take cover",
        (_, P::RightShoulder) => "Shoot",
        (C::Foot, P::LeftStick) => "Sprint",
        (C::Air, P::LeftStick) => "Left stick click",
        (C::Bicycle, P::LeftStick) => "Bell / horn",
        (_, P::LeftStick) => "Horn",
        (_, P::RightStick) => "Look behind / camera",
        (C::Foot, P::LeftTrigger) => "Aim",
        (C::Air, P::LeftTrigger) => "Throttle down / descend",
        (_, P::LeftTrigger) => "Brake / reverse",
        (C::Foot, P::RightTrigger) => "Shoot / attack",
        (C::Air, P::RightTrigger) => "Throttle up / climb",
        (_, P::RightTrigger) => "Accelerate",
        (C::Foot, P::LeftStickUp) => "Move forward",
        (C::Foot, P::LeftStickDown) => "Move back",
        (C::Foot, P::LeftStickLeft) => "Move left",
        (C::Foot, P::LeftStickRight) => "Move right",
        (C::Air, P::LeftStickUp) => "Pitch down (nose down)",
        (C::Air, P::LeftStickDown) => "Pitch up (nose up)",
        (C::Air, P::LeftStickLeft) => "Roll left",
        (C::Air, P::LeftStickRight) => "Roll right",
        (C::Motorcycle, P::LeftStickUp) => "Lean forward",
        (C::Motorcycle, P::LeftStickDown) => "Lean back (wheelie)",
        (C::Construction, P::LeftStickUp) => "Arm / lift up",
        (C::Construction, P::LeftStickDown) => "Arm / lift down",
        (_, P::LeftStickUp) => "Lean forward / up",
        (_, P::LeftStickDown) => "Lean back / down",
        (_, P::LeftStickLeft) => "Steer left",
        (_, P::LeftStickRight) => "Steer right",
        (_, P::RightStickUp) => "Camera up",
        (_, P::RightStickDown) => "Camera down",
        (_, P::RightStickLeft) => "Camera left",
        (_, P::RightStickRight) => "Camera right",
    }
}

const NAMES: &[(u8, &str)] = &[
    (0x01, "LMB"),
    (0x02, "RMB"),
    (0x04, "MMB"),
    (0x05, "Mouse4"),
    (0x06, "Mouse5"),
    (MOUSE_MOVE, "Mouse"),
    (0x08, "Backspace"),
    (0x09, "Tab"),
    (0x0D, "Enter"),
    (0x13, "Pause"),
    (0x14, "CapsLock"),
    (0x1B, "Esc"),
    (0x20, "Space"),
    (0x21, "PageUp"),
    (0x22, "PageDown"),
    (0x23, "End"),
    (0x24, "Home"),
    (0x25, "Left"),
    (0x26, "Up"),
    (0x27, "Right"),
    (0x28, "Down"),
    (0x2D, "Insert"),
    (0x2E, "Delete"),
    (0x60, "Num0"),
    (0x61, "Num1"),
    (0x62, "Num2"),
    (0x63, "Num3"),
    (0x64, "Num4"),
    (0x65, "Num5"),
    (0x66, "Num6"),
    (0x67, "Num7"),
    (0x68, "Num8"),
    (0x69, "Num9"),
    (0x6A, "Num*"),
    (0x6B, "Num+"),
    (0x6D, "Num-"),
    (0x6E, "Num."),
    (0x6F, "Num/"),
    (0x70, "F1"),
    (0x71, "F2"),
    (0x72, "F3"),
    (0x73, "F4"),
    (0x74, "F5"),
    (0x75, "F6"),
    (0x76, "F7"),
    (0x77, "F8"),
    (0x78, "F9"),
    (0x79, "F10"),
    (0x7A, "F11"),
    (0x7B, "F12"),
    (0xA0, "Shift"),
    (0xA1, "RShift"),
    (0xA2, "Ctrl"),
    (0xA3, "RCtrl"),
    (0xA4, "Alt"),
    (0xA5, "RAlt"),
    (0xBA, ";"),
    (0xBB, "="),
    (0xBC, ","),
    (0xBD, "Minus"),
    (0xBE, "."),
    (0xBF, "/"),
    (0xC0, "`"),
    (0xDB, "["),
    (0xDC, "\\"),
    (0xDD, "]"),
    (0xDE, "'"),
];

const LETTERS: [&str; 26] =
    ["A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z"];
const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

/// A key's name (`None`: one not offered).
#[must_use]
pub fn key_name(key: u8) -> Option<&'static str> {
    match key {
        b'A'..=b'Z' => Some(LETTERS[usize::from(key - b'A')]),
        b'0'..=b'9' => Some(DIGITS[usize::from(key - b'0')]),
        _ => NAMES.iter().find(|(k, _)| *k == key).map(|(_, n)| *n),
    }
}

/// A key by its name (case ignored; `-` is the minus key only as `Minus`,
/// alone it is none).
#[must_use]
pub fn key_code(name: &str) -> Option<u8> {
    let name = name.trim();
    if name.is_empty() || name == "-" || name.eq_ignore_ascii_case("none") {
        return None;
    }
    if name.eq_ignore_ascii_case("minus") {
        return Some(0xBD);
    }
    if let [c] = name.as_bytes() {
        let c = c.to_ascii_uppercase();
        if c.is_ascii_uppercase() || c.is_ascii_digit() {
            return Some(c);
        }
    }
    NAMES.iter().find(|(_, n)| n.eq_ignore_ascii_case(name)).map(|(k, _)| *k)
}

/// Whether `key` may be bound (the launcher's capture).
#[must_use]
pub fn bindable(key: u8) -> bool {
    key != MOUSE_MOVE && key_name(key).is_some()
}

#[cfg(test)]
mod tests {
    #[test]
    fn caps_is_the_special_ability_outside_menus() {
        use super::*;
        let has = |c: &Controls, context, control| c.keys(context, control).contains(&CAPS);
        let d = Controls::default();
        for context in Context::ALL {
            let want = context != Context::Menu;
            assert_eq!(has(&d, context, PadControl::LeftStick), want, "{}", context.key());
            assert_eq!(has(&d, context, PadControl::RightStick), want, "{}", context.key());
        }
        // A layout 3 file keeps its own keys and gains Caps Lock.
        let mut old = Controls::default();
        for context in Context::ALL {
            old.set_keys(context, PadControl::LeftStick, [LSHIFT, 0, 0]);
            old.set_keys(context, PadControl::RightStick, [b'C', MMB, 0]);
        }
        old.set_keys(Context::Foot, PadControl::Y, [b'G', 0, 0]);
        let text = old.to_text().replace(&format!("layout = {LAYOUT}"), "layout = 3");
        let read = Controls::from_text(&text);
        assert_eq!(read.keys(Context::Foot, PadControl::Y), [b'G', 0, 0]);
        assert_eq!(read.keys(Context::Foot, PadControl::LeftStick), [LSHIFT, CAPS, 0]);
        assert_eq!(read.keys(Context::Car, PadControl::RightStick), [b'C', MMB, CAPS]);
        assert_eq!(read.keys(Context::Menu, PadControl::LeftStick), [LSHIFT, 0, 0]);
    }

    use super::*;

    #[test]
    fn the_text_reads_back_the_same() {
        let mut c = Controls::default();
        c.mouse.look = 1.7;
        c.mouse.steer_key = 0x02;
        c.set_keys(Context::Air, PadControl::A, [b'G', 0xBD, 0]);
        assert_eq!(Controls::from_text(&c.to_text()), c);
    }

    #[test]
    fn every_key_name_reads_back() {
        for k in 0..=255u8 {
            if let Some(n) = key_name(k) {
                let back = key_code(n);
                assert_eq!(back, Some(k), "{n}");
            }
        }
    }

    #[test]
    fn an_older_layouts_tables_become_the_defaults() {
        let mut c = Controls::default();
        c.mouse.look = 1.5;
        c.set_keys(Context::Car, PadControl::A, [b'G', 0, 0]);
        let old = c.to_text().replace(&format!("layout = {LAYOUT}
"), "");
        let read = Controls::from_text(&old);
        assert_eq!(read.keys(Context::Car, PadControl::A), [0x20, 0x0D, 0]);
        assert_eq!(read.mouse.look, 1.5);
        assert_eq!(Controls::from_text(&c.to_text()).keys(Context::Car, PadControl::A), [b'G', 0, 0]);
    }

    #[test]
    fn the_known_keys_with_menu_tabs() {
        let c = Controls::default();
        let on = |context, control, key: u8| c.held(context, control, &|k| k == key);
        // Cars: LMB shoots (RB), Space the handbrake (A), E exits (Y), F not.
        for context in [Context::Car, Context::Motorcycle, Context::Boat] {
            assert!(on(context, PadControl::RightShoulder, LMB));
            assert!(on(context, PadControl::A, 0x20));
            assert!(on(context, PadControl::Y, b'E'));
            assert!(!on(context, PadControl::Y, b'F'));
        }
        // Bicycles: Shift pedals, Space jumps, H the horn; E exits.
        assert!(on(Context::Bicycle, PadControl::A, LSHIFT));
        assert!(on(Context::Bicycle, PadControl::B, 0x20));
        assert!(!on(Context::Bicycle, PadControl::A, 0x20));
        assert!(on(Context::Bicycle, PadControl::LeftStick, b'H'));
        assert!(on(Context::Bicycle, PadControl::Y, b'E'));
        // On foot: E is Y, F the right trigger (grab), Tab / Q the shoulders.
        assert!(on(Context::Foot, PadControl::Y, b'E'));
        assert!(on(Context::Foot, PadControl::RightTrigger, b'F'));
        assert!(on(Context::Foot, PadControl::LeftShoulder, 0x09));
        // Menus with tabs: Q / E.
        assert!(on(Context::Menu, PadControl::LeftShoulder, b'Q'));
        assert!(on(Context::Menu, PadControl::RightShoulder, b'E'));
        // Aircraft: Space fires, LMB held flies with the mouse.
        assert!(on(Context::Air, PadControl::RightShoulder, 0x20));
        assert_eq!(c.mouse.steer_key, LMB);
    }

    #[test]
    fn either_shift_holds_a_shift_binding() {
        let c = Controls::default();
        assert!(c.held(Context::Foot, PadControl::LeftStick, &|k| k == 0xA1));
        assert!(!c.held(Context::Foot, PadControl::RightStickUp, &|k| k == MOUSE_MOVE));
    }
}
