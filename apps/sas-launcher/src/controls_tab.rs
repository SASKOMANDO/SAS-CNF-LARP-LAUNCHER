//! The launcher's CONTROLS tab: the keyboard and mouse tables of
//! `controls.ini` (larp_core::controls), one per kind of vehicle, and the
//! mouse settings. A key is changed by clicking it and pressing a key or a
//! mouse button; right-click clears it. Every change is saved at once (a
//! running game reads it again within a second).

use std::sync::Mutex;

use larp_core::controls::{self, CONTROLS, Context, Controls, SLOTS};
use larp_core::pad::PadControl;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_SYSKEYDOWN,
    WM_XBUTTONDOWN,
};

use super::{
    ACCENT, Canvas, DIM, DOCK_Y, FAINT, GOOD, HAIRLINE_ARGB, HAIRLINE_SOFT_ARGB, INK, LINE, PANEL_BG_ARGB, SIDEBAR_BG_ARGB,
    STAGE_BG_ARGB, SUBTEXT, TOP_H, WIDTH, again, status,
};
use windows_sys::Win32::Graphics::Gdi::{DT_CENTER, DT_RIGHT, DT_WORDBREAK};

/// The pages of the left rail: the tables, the mouse and general settings,
/// then the keys that are not in a table.
const PAGES: usize = Context::ALL.len() + 2;
const MOUSE_PAGE: usize = Context::ALL.len();
const KEYS_PAGE: usize = Context::ALL.len() + 1;
const RAIL_Y: i32 = 86;
const RAIL_H: i32 = 34;
const ROW_Y: i32 = 132;
const ROW_H: i32 = 24;
const VISIBLE: usize = ((DOCK_Y - 10 - ROW_Y) / ROW_H) as usize;
const KEY_X: [i32; SLOTS] = [722, 852, 982];
const KEY_W: i32 = 126;
const SET_Y: i32 = 106;
const SET_H: i32 = 34;

/// The keys the game reads apart from the tables (fixed), as on the page.
const OTHER_KEYS: &[(&str, &str)] = &[
    ("F2", "Lock / free the mouse cursor"),
    ("F6", "Teleport to the map waypoint"),
    ("F7", "Menyoo trainer: player, vehicles, world, weapons, teleports (on in Settings)"),
    ("F9", "Performance panel (fps, frame generation, video memory)"),
    ("F10", "Layer menu: resolution, upscaler, frame generation, graphics"),
    ("V", "First-person view on / off"),
    ("[ / ]", "Camera sensitivity down / up (saved)"),
    ("Alt + Enter", "Borderless fullscreen on / off"),
    ("N  /  Right Alt (hold)", "On foot: walk on / off  /  walk while held"),
    ("Tab (hold) + E / Q", "Weapon wheel: Weapons / Items tab / adrenaline (on foot)"),
    ("Tab (hold) + LMB / RMB", "Vehicles: step through the weapons"),
    ("Left arrow", "Vehicles: the radio; Q / E stations, Up / Down its tabs"),
    ("Mouse / wheel", "Map: move it / zoom in and out"),
    ("Mouse flight key (hold)", "Aircraft: the mouse flies (Mouse & general page)"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    Rail(usize),
    Key(usize, usize),
    Reset,
    Setting(usize),
    Minus(usize),
    Plus(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Target {
    Key(Context, usize, usize),
    Steer,
}

struct Ui {
    controls: Controls,
    page: usize,
    scroll: usize,
    capture: Option<Target>,
    hot: Option<Hit>,
}

static UI: Mutex<Option<Ui>> = Mutex::new(None);

fn ui<R>(f: impl FnOnce(&mut Ui) -> R) -> R {
    let mut ui = UI.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let ui = ui.get_or_insert_with(|| Ui { controls: Controls::load(), page: 0, scroll: 0, capture: None, hot: None });
    f(ui)
}

/// A mouse-page row: what it is.
#[derive(Clone, Copy)]
enum Setting {
    Flag(&'static str, &'static str, fn(&mut Controls) -> &mut bool),
    Number(&'static str, &'static str, fn(&mut Controls) -> &mut f32),
    SteerKey(&'static str, &'static str),
}

const SETTINGS: [Setting; 13] = [
    Setting::Flag("Keyboard & mouse controls", "The PC layout of this page; off: the game's own keyboard table only.", |c| &mut c.enabled),
    Setting::Flag("Mouse turns the camera directly", "No stick emulation: 1:1 camera like a PC game (recommended).", |c| &mut c.direct_mouse),
    Setting::Flag("Key icons in the game's prompts", "Button prompts show your keys (restart the game after changing keys).", |c| &mut c.key_prompts),
    Setting::Flag("Show the key display at start", "The on-screen keys and mouse (F12 toggles it in game).", |c| &mut c.keys_overlay),
    Setting::Number("Camera sensitivity", "How fast the mouse turns the camera.", |c| &mut c.mouse.look),
    Setting::Number("Aim sensitivity", "Times the camera's while aiming (right mouse button).", |c| &mut c.mouse.aim),
    Setting::Number("Scope sensitivity", "Times the aim's in a sniper scope (slower still the further it zooms).", |c| &mut c.mouse.scope),
    Setting::Number("Vehicle camera sensitivity", "Times the camera's in every vehicle.", |c| &mut c.mouse.vehicle),
    Setting::Flag("Invert mouse Y", "Mouse up looks down.", |c| &mut c.mouse.invert_y),
    Setting::SteerKey("Mouse flight key (hold)", "Aircraft: while held the mouse is the left stick (pitch and roll), as GTA V."),
    Setting::Number("Mouse flight sensitivity", "How far the mouse pushes the stick in mouse flight.", |c| &mut c.mouse.steer),
    Setting::Flag("Invert mouse flight pitch", "Mouse forward lifts the nose instead of lowering it.", |c| &mut c.mouse.steer_invert),
    Setting::Number("Minigame mouse", "Hotwiring, safes and the like: how far the mouse moves the stick.", |c| &mut c.mouse.minigame),
];

fn rail_rect(i: usize) -> [i32; 4] {
    [0, RAIL_Y + i as i32 * RAIL_H, 226, RAIL_H]
}

fn key_rect(row: usize, slot: usize) -> [i32; 4] {
    [KEY_X[slot], ROW_Y + row as i32 * ROW_H + 2, KEY_W, ROW_H - 4]
}

fn setting_rect(i: usize) -> [i32; 4] {
    [260, SET_Y + i as i32 * SET_H, 856, SET_H]
}

/// The control box (value / toggle / key) at the right of a setting row.
fn setting_box(i: usize) -> [i32; 4] {
    let r = setting_rect(i);
    [976, r[1] + 6, 140, r[3] - 12]
}

const RESET: [i32; 4] = [976, 63, 140, 24];

fn inside(at: [i32; 4], x: i32, y: i32) -> bool {
    x >= at[0] && x < at[0] + at[2] && y >= at[1] && y < at[1] + at[3]
}

fn hit(u: &Ui, x: i32, y: i32) -> Option<Hit> {
    if let Some(i) = (0..PAGES).find(|&i| inside(rail_rect(i), x, y)) {
        return Some(Hit::Rail(i));
    }
    if u.page == KEYS_PAGE {
        return None;
    }
    if u.page == MOUSE_PAGE {
        for i in 0..SETTINGS.len() {
            let b = setting_box(i);
            match SETTINGS[i] {
                Setting::Number(..) => {
                    if inside([b[0], b[1], 36, b[3]], x, y) {
                        return Some(Hit::Minus(i));
                    }
                    if inside([b[0] + b[2] - 36, b[1], 36, b[3]], x, y) {
                        return Some(Hit::Plus(i));
                    }
                }
                _ if inside(b, x, y) => return Some(Hit::Setting(i)),
                _ => {}
            }
        }
        return None;
    }
    if inside(RESET, x, y) {
        return Some(Hit::Reset);
    }
    for row in 0..VISIBLE.min(CONTROLS - u.scroll) {
        for slot in 0..SLOTS {
            if inside(key_rect(row, slot), x, y) {
                return Some(Hit::Key(u.scroll + row, slot));
            }
        }
    }
    None
}

fn key_text(key: u8) -> &'static str {
    if key == 0 { "\u{2014}" } else { controls::key_name(key).unwrap_or("?") }
}

fn save(window: HWND, c: &Controls) {
    match c.save() {
        Ok(()) => status(window, "Controls saved (controls.ini). A running game uses them within a second."),
        Err(e) => status(window, &format!("Controls not saved: {e}")),
    }
}

pub(super) fn draw(c: &Canvas) {
    ui(|u| draw_ui(c, u));
}

fn draw_ui(c: &Canvas, u: &Ui) {
    c.fill_rect_argb([0, TOP_H, WIDTH, DOCK_Y - TOP_H], STAGE_BG_ARGB);
    c.fill_rect_argb([0, TOP_H, 226, DOCK_Y - TOP_H], SIDEBAR_BG_ARGB);
    c.line_argb(226, TOP_H, 226, DOCK_Y, 1.0, HAIRLINE_ARGB);
    c.text("KEYBOARD & MOUSE", [20, 62, 186, 16], 10, 700, FAINT, LINE);
    for i in 0..PAGES {
        let at = rail_rect(i);
        let label = match i {
            MOUSE_PAGE => "Mouse & general",
            KEYS_PAGE => "Other keys",
            _ => Context::ALL[i].title(),
        };
        let hot = u.hot == Some(Hit::Rail(i));
        if u.page == i {
            c.fill_rect_argb(at, 0xff151922);
            c.fill_rect_argb([at[0], at[1], 2, at[3]], 0xff00_0000 | ACCENT);
            c.text(label, [at[0] + 20, at[1], at[2] - 30, at[3]], 13, 600, INK, LINE);
        } else {
            if hot {
                c.fill_rect_argb(at, 0xff12151c);
            }
            c.text(label, [at[0] + 20, at[1], at[2] - 30, at[3]], 13, 400, if hot { INK } else { SUBTEXT }, LINE);
        }
    }
    let note = [20, RAIL_Y + PAGES as i32 * RAIL_H + 12, 190, DOCK_Y - (RAIL_Y + PAGES as i32 * RAIL_H + 12) - 6];
    c.text(
        "Click a key, then press the new key or mouse button. Right-click a key to clear it. Esc cancels. Saved at once; a running game picks changes up within a second.",
        note,
        11,
        400,
        DIM,
        DT_WORDBREAK,
    );
    if u.page == MOUSE_PAGE {
        draw_mouse_page(c, u);
    } else if u.page == KEYS_PAGE {
        draw_keys_page(c);
    } else {
        draw_table(c, u, Context::ALL[u.page]);
    }
}

fn draw_table(c: &Canvas, u: &Ui, context: Context) {
    c.text(&context.title().to_uppercase(), [260, 62, 520, 22], 12, 700, ACCENT, LINE);
    c.line_argb(260, 94, 1116, 94, 1.0, HAIRLINE_ARGB);
    let reset_hot = u.hot == Some(Hit::Reset);
    c.round_argb(RESET, 4, if reset_hot { 0xff222836 } else { 0xff181c25 });
    c.stroke_round_argb(RESET, 4, 1.0, 0xff2e3442);
    c.text("RESET THIS TABLE", RESET, 10, 700, if reset_hot { INK } else { SUBTEXT }, LINE | DT_CENTER);
    c.text("ACTION", [260, 104, 300, 22], 10, 700, FAINT, LINE);
    c.text("PAD", [604, 104, 110, 22], 10, 700, FAINT, LINE);
    for (slot, title) in ["KEY 1", "KEY 2", "KEY 3"].into_iter().enumerate() {
        c.text(title, [KEY_X[slot], 104, KEY_W, 22], 10, 700, FAINT, LINE | DT_CENTER);
    }
    for row in 0..VISIBLE.min(CONTROLS - u.scroll) {
        let i = u.scroll + row;
        let control = PadControl::ALL[i];
        let y = ROW_Y + row as i32 * ROW_H;
        if row % 2 == 1 {
            c.fill_rect_argb([260, y, 856, ROW_H], 0xff11141a);
        }
        c.text(controls::action(context, control), [268, y, 332, ROW_H], 12, 500, INK, LINE);
        c.text(controls::control_pad_name(control), [604, y, 114, ROW_H], 11, 400, DIM, LINE);
        let keys = u.controls.keys(context, control);
        for slot in 0..SLOTS {
            let at = key_rect(row, slot);
            let capturing = u.capture == Some(Target::Key(context, i, slot));
            let hot = u.hot == Some(Hit::Key(i, slot));
            let fill = if capturing { 0xff3a2f14 } else if hot { 0xff1f2430 } else { PANEL_BG_ARGB };
            c.round_argb(at, 3, fill);
            c.stroke_round_argb(at, 3, 1.0, if capturing { 0xff00_0000 | ACCENT } else { 0xff2a303c });
            let key = keys[slot];
            let label = if capturing {
                "press a key\u{2026}"
            } else if key == controls::MOUSE_MOVE {
                "Mouse (camera)"
            } else {
                key_text(key)
            };
            let colour = if capturing { ACCENT } else if key == 0 { FAINT } else { INK };
            c.text(label, at, 11, 600, colour, LINE | DT_CENTER);
        }
    }
    if CONTROLS > VISIBLE {
        let track = [1120, ROW_Y, 3, VISIBLE as i32 * ROW_H];
        c.fill_rect_argb(track, 0xff1b1e26);
        let h = track[3] * VISIBLE as i32 / CONTROLS as i32;
        let top = track[1] + (track[3] - h) * u.scroll as i32 / (CONTROLS - VISIBLE) as i32;
        c.fill_rect_argb([track[0], top, 3, h], 0xff00_0000 | ACCENT);
    }
}

fn draw_keys_page(c: &Canvas) {
    c.text("OTHER KEYS", [260, 62, 520, 22], 12, 700, ACCENT, LINE);
    c.text("Fixed: not in a table", [620, 62, 496, 22], 11, 400, DIM, LINE | DT_RIGHT);
    c.line_argb(260, 94, 1116, 94, 1.0, HAIRLINE_ARGB);
    c.text("KEY", [268, 104, 300, 22], 10, 700, FAINT, LINE);
    c.text("WHAT IT DOES", [604, 104, 500, 22], 10, 700, FAINT, LINE);
    for (row, (key, what)) in OTHER_KEYS.iter().enumerate() {
        let y = ROW_Y + row as i32 * 28;
        if row % 2 == 1 {
            c.fill_rect_argb([260, y, 856, 28], 0xff11141a);
        }
        c.text(key, [268, y, 330, 28], 12, 600, INK, LINE);
        c.text(what, [604, y, 510, 28], 12, 400, SUBTEXT, LINE);
    }
}

fn draw_mouse_page(c: &Canvas, u: &Ui) {
    c.text("MOUSE & GENERAL", [260, 62, 520, 22], 12, 700, ACCENT, LINE);
    c.text("Sensitivities are times the default (1.00)", [620, 62, 496, 22], 11, 400, DIM, LINE | DT_RIGHT);
    c.line_argb(260, 94, 1116, 94, 1.0, HAIRLINE_ARGB);
    let mut cc = u.controls.clone();
    for (i, setting) in SETTINGS.iter().enumerate() {
        let r = setting_rect(i);
        c.line_argb(r[0], r[1] + r[3], r[0] + r[2], r[1] + r[3], 1.0, HAIRLINE_SOFT_ARGB);
        let (label, help) = match *setting {
            Setting::Flag(l, h, _) | Setting::Number(l, h, _) | Setting::SteerKey(l, h) => (l, h),
        };
        c.text(label, [r[0] + 8, r[1], 300, r[3]], 13, 500, INK, LINE);
        c.text(help, [r[0] + 316, r[1], 390, r[3]], 11, 400, DIM, LINE);
        let b = setting_box(i);
        match *setting {
            Setting::Flag(_, _, get) => {
                let on = *get(&mut cc);
                let hot = u.hot == Some(Hit::Setting(i));
                c.round_argb(b, 4, if on { 0xff1d3a2a } else if hot { 0xff1f2430 } else { PANEL_BG_ARGB });
                c.stroke_round_argb(b, 4, 1.0, if on { 0xff00_0000 | GOOD } else { 0xff2a303c });
                c.text(if on { "ON" } else { "OFF" }, b, 11, 700, if on { GOOD } else { SUBTEXT }, LINE | DT_CENTER);
            }
            Setting::Number(_, _, get) => {
                let v = *get(&mut cc);
                c.round_argb(b, 4, PANEL_BG_ARGB);
                c.stroke_round_argb(b, 4, 1.0, 0xff2a303c);
                for (hit, at, t) in [(Hit::Minus(i), [b[0], b[1], 36, b[3]], "\u{2212}"), (Hit::Plus(i), [b[0] + b[2] - 36, b[1], 36, b[3]], "+")] {
                    let hot = u.hot == Some(hit);
                    if hot {
                        c.round_argb(at, 4, 0xff222836);
                    }
                    c.text(t, at, 13, 700, if hot { INK } else { ACCENT }, LINE | DT_CENTER);
                }
                c.text(&format!("{v:.2}"), [b[0] + 36, b[1], b[2] - 72, b[3]], 12, 700, INK, LINE | DT_CENTER);
            }
            Setting::SteerKey(..) => {
                let capturing = u.capture == Some(Target::Steer);
                let hot = u.hot == Some(Hit::Setting(i));
                c.round_argb(b, 4, if capturing { 0xff3a2f14 } else if hot { 0xff1f2430 } else { PANEL_BG_ARGB });
                c.stroke_round_argb(b, 4, 1.0, if capturing { 0xff00_0000 | ACCENT } else { 0xff2a303c });
                let t = if capturing { "press a key\u{2026}" } else { key_text(u.controls.mouse.steer_key) };
                c.text(t, b, 11, 600, if capturing { ACCENT } else { INK }, LINE | DT_CENTER);
            }
        }
    }
}

/// The key a key message names (left and right Shift, Ctrl and Alt apart).
fn key_of(w: WPARAM, l: LPARAM) -> u8 {
    let extended = (l >> 24) & 1 != 0;
    match w as u8 {
        0x10 => {
            // SAFETY: a plain query.
            if unsafe { GetKeyState(0xA1) } < 0 { 0xA1 } else { 0xA0 }
        }
        0x11 => if extended { 0xA3 } else { 0xA2 },
        0x12 => if extended { 0xA5 } else { 0xA4 },
        k => k,
    }
}

fn bind(window: HWND, key: u8) {
    let saved = ui(|u| {
        let target = u.capture.take()?;
        match target {
            Target::Key(context, i, slot) => {
                let control = PadControl::ALL[i];
                let mut keys = u.controls.keys(context, control);
                keys[slot] = key;
                u.controls.set_keys(context, control, keys);
                let others: Vec<&str> = PadControl::ALL
                    .iter()
                    .filter(|&&p| p != control && key != 0 && u.controls.keys(context, p).contains(&key))
                    .map(|&p| controls::action(context, p))
                    .collect();
                Some((u.controls.clone(), others))
            }
            Target::Steer => {
                u.controls.mouse.steer_key = key;
                Some((u.controls.clone(), Vec::new()))
            }
        }
    });
    if let Some((c, others)) = saved {
        save(window, &c);
        if !others.is_empty() {
            status(window, &format!("Saved. {} is also bound to: {}", key_text(key), others.join(", ")));
        }
    }
    again(window);
}

/// The tab's messages, before the window's own: `Some` when handled.
pub(super) fn message(window: HWND, message: u32, w: WPARAM, l: LPARAM, (x, y): (i32, i32)) -> Option<LRESULT> {
    let capturing = ui(|u| u.capture.is_some());
    if capturing {
        let key = match message {
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let k = key_of(w, l);
                if k == 0x1B {
                    ui(|u| u.capture = None);
                    again(window);
                    return Some(0);
                }
                k
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => 0x01,
            WM_RBUTTONDOWN => 0x02,
            WM_MBUTTONDOWN => 0x04,
            WM_XBUTTONDOWN => {
                if (w >> 16) & 0xffff == 1 { 0x05 } else { 0x06 }
            }
            _ => return None,
        };
        if controls::bindable(key) {
            bind(window, key);
        }
        return Some(0);
    }
    match message {
        WM_MOUSEMOVE => {
            let changed = ui(|u| {
                let h = hit(u, x, y);
                let changed = h != u.hot;
                u.hot = h;
                changed
            });
            if changed {
                again(window);
            }
            None
        }
        WM_MOUSEWHEEL => {
            let step: i32 = if ((w >> 16) as u16 as i16) > 0 { -3 } else { 3 };
            ui(|u| u.scroll = (u.scroll as i32 + step).clamp(0, CONTROLS.saturating_sub(VISIBLE) as i32) as usize);
            again(window);
            Some(0)
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN => {
            let back = message == WM_RBUTTONDOWN;
            let h = ui(|u| hit(u, x, y))?;
            let saved = ui(|u| {
                match h {
                    Hit::Rail(i) => {
                        u.page = i;
                        u.scroll = 0;
                        None
                    }
                    Hit::Key(i, slot) => {
                        let context = Context::ALL[u.page];
                        if back {
                            let control = PadControl::ALL[i];
                            let mut keys = u.controls.keys(context, control);
                            keys[slot] = 0;
                            u.controls.set_keys(context, control, keys);
                            Some(u.controls.clone())
                        } else {
                            u.capture = Some(Target::Key(context, i, slot));
                            None
                        }
                    }
                    Hit::Reset => {
                        u.controls.reset(Context::ALL[u.page]);
                        Some(u.controls.clone())
                    }
                    Hit::Setting(i) => match SETTINGS[i] {
                        Setting::Flag(_, _, get) => {
                            let v = get(&mut u.controls);
                            *v = !*v;
                            Some(u.controls.clone())
                        }
                        Setting::SteerKey(..) if back => {
                            u.controls.mouse.steer_key = 0;
                            Some(u.controls.clone())
                        }
                        Setting::SteerKey(..) => {
                            u.capture = Some(Target::Steer);
                            None
                        }
                        Setting::Number(..) => None,
                    },
                    Hit::Minus(i) | Hit::Plus(i) => {
                        let Setting::Number(_, _, get) = SETTINGS[i] else { return None };
                        let v = get(&mut u.controls);
                        let step = if matches!(h, Hit::Plus(_)) { 0.05 } else { -0.05 };
                        *v = ((*v + step) * 100.0).round().clamp(5.0, 500.0) / 100.0;
                        Some(u.controls.clone())
                    }
                }
            });
            if let Some(c) = saved {
                save(window, &c);
            }
            again(window);
            Some(0)
        }
        _ => None,
    }
}
