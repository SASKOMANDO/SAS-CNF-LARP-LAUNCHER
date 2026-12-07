//! The UPDATES tab: the version installed, the button that brings a newer
//! one, and what each version changed, the newest first.

use std::sync::atomic::{AtomicI32, Ordering};

use super::*;

const SIDE_W: i32 = 300;
pub(super) const BUTTON: [i32; 4] = [24, 178, 252, 46];
pub(super) const CHECK: [i32; 4] = [12, 496, 276, 50];
const NOTES_X: i32 = 340;
const NOTES_W: i32 = 770;
/// The height of the notes as drawn last, for the wheel.
static NOTES_H: AtomicI32 = AtomicI32::new(0);

/// Whether the launcher looks for new versions when it starts.
pub(super) const LOOK: Row = row(File::Launcher, "check", "Look for new versions", "", "", OFF_ON, 1);

/// What the button says, and whether it does something.
fn button(s: &State) -> (String, bool) {
    match &s.update {
        Update::Ready(release) => (format!("UPDATE TO {}", release.version), true),
        Update::Loading(release, came) => (format!("DOWNLOADING {}%", part(release, *came)), false),
        Update::Installing => ("INSTALLING".to_owned(), false),
        Update::Asking => ("LOOKING...".to_owned(), false),
        Update::NotAsked | Update::Newest | Update::NoAnswer(_) => ("CHECK NOW".to_owned(), true),
    }
}

fn part(release: &Release, came: u64) -> u64 {
    (came * 100 / release.size.max(1)).min(100)
}

pub(super) fn under(s: &State, x: i32, y: i32) -> Option<Hot> {
    s.package.as_ref()?;
    if inside(BUTTON, x, y) && button(s).1 {
        return Some(Hot::Update);
    }
    inside(CHECK, x, y).then_some(Hot::Look)
}

/// The wheel over the notes; whether they moved.
pub(super) fn wheel(s: &mut State, step: i32) -> bool {
    let max = (NOTES_H.load(Ordering::Relaxed) - (DOCK_Y - TOP_H)).max(0);
    let next = (s.scroll as i32 + step * 60).clamp(0, max) as usize;
    std::mem::replace(&mut s.scroll, next) != next
}

pub(super) fn draw(c: &Canvas, s: &State) {
    c.fill_rect_argb([0, TOP_H, WIDTH, DOCK_Y - TOP_H], STAGE_BG_ARGB);
    draw_notes(c, s);
    draw_side(c, s);
}

fn draw_side(c: &Canvas, s: &State) {
    c.fill_rect_argb([0, TOP_H, SIDE_W, DOCK_Y - TOP_H], SIDEBAR_BG_ARGB);
    c.line_argb(SIDE_W, TOP_H, SIDE_W, DOCK_Y, 1.0, HAIRLINE_ARGB);
    c.text("INSTALLED", [24, 66, 252, 16], 10, 700, DIM, LINE);
    c.text(concat!("Version ", env!("CARGO_PKG_VERSION")), [24, 84, 252, 30], 20, 700, INK, LINE);
    let (said, colour) = match &s.update {
        Update::NotAsked => ("Not looked for a newer one yet.".to_owned(), DIM),
        Update::Asking => ("Asking GitHub...".to_owned(), DIM),
        Update::Newest => ("This is the newest version.".to_owned(), GOOD),
        Update::NoAnswer(why) => (format!("Could not look: {why}."), AMBER),
        Update::Ready(release) | Update::Loading(release, _) => {
            (format!("Version {} is out ({} MB).", release.version, release.size.div_ceil(1 << 20)), AMBER)
        }
        Update::Installing => ("Replacing the files...".to_owned(), AMBER),
    };
    c.text(&said, [24, 122, 252, 48], 12, 600, colour, DT_WORDBREAK | DT_END_ELLIPSIS);

    let (label, on) = button(s);
    let hot = on && s.hot == Some(Hot::Update);
    let [x, y, w, h] = BUTTON;
    if matches!(s.update, Update::Ready(_)) {
        c.round_argb(BUTTON, 2, 0xff00_0000 | if hot { ACCENT_HOT } else { ACCENT });
        c.text(&label, BUTTON, 14, 800, INK_DARK, LINE | DT_CENTER);
    } else {
        c.slate_panel(BUTTON, if hot { PANEL_HOVER_ARGB } else { PANEL_BG_ARGB }, if hot { BORDER_HOT_ARGB } else { BORDER_CRISP_ARGB });
        let done = match &s.update {
            Update::Loading(release, came) => part(release, *came),
            Update::Installing => 100,
            _ => 0,
        };
        if done > 0 {
            c.fill_rect_argb([x + 1, y + h - 5, (w - 2) * done as i32 / 100, 4], 0xff00_0000 | ACCENT);
        }
        c.text(&label, BUTTON, 12, 700, if on || done > 0 { INK } else { FAINT }, LINE | DT_CENTER);
    }
    let how = "One click downloads the new version, installs it and starts the launcher again, in the new version.\n\n\
        Your saves, settings, keys and shaders stay. The game must be closed.\n\n\
        Only GitHub is asked; nothing about you or your PC is sent.";
    c.text(how, [24, 240, 252, 200], 11, 400, SUBTEXT, DT_WORDBREAK);

    // The switch, as the settings rows have it.
    let Some(p) = &s.package else { return };
    let [x, y, w, h] = CHECK;
    c.line_argb(24, y - 6, SIDE_W - 24, y - 6, 1.0, HAIRLINE_SOFT_ARGB);
    let hot = s.hot == Some(Hot::Look);
    if hot {
        c.fill_rect_argb(CHECK, PANEL_BG_ARGB);
    }
    c.text(LOOK.label, [24, y + 6, 160, 20], 12, 600, if hot { 0xffffff } else { INK }, LINE);
    c.text("When the launcher starts.", [24, y + 26, 160, 18], 11, 400, DIM, LINE);
    switch(c, [x + w - 12 - 84, y + (h - 26) / 2, 84, 26], p.current(&LOOK) == 1, true, hot);
}

fn draw_notes(c: &Canvas, s: &State) {
    let mut y = TOP_H + 22 - s.scroll as i32;
    let top = y;
    let mine = update::history();
    let installed = mine.first().map(|n| n.version.as_str());
    for (i, notes) in s.news.iter().chain(mine).enumerate() {
        if i > 0 {
            c.line_argb(NOTES_X, y, NOTES_X + NOTES_W, y, 1.0, HAIRLINE_ARGB);
            y += 18;
        }
        c.text(&notes.version, [NOTES_X, y, 60, 26], 18, 700, INK, LINE);
        if i < s.news.len() {
            c.round_argb([NOTES_X + 60, y + 4, 42, 18], 2, 0xff00_0000 | ACCENT);
            c.text("NEW", [NOTES_X + 60, y + 4, 42, 18], 10, 700, INK_DARK, LINE | DT_CENTER);
        } else if Some(notes.version.as_str()) == installed {
            c.text("INSTALLED", [NOTES_X + 60, y + 4, 90, 18], 10, 700, GOOD, LINE);
        }
        y += 34;
        for line in &notes.lines {
            let h = c.text_height(line, NOTES_W - 18, 13, 400);
            c.fill_rect_argb([NOTES_X + 3, y + 7, 4, 4], 0xff00_0000 | ACCENT);
            c.text(line, [NOTES_X + 18, y, NOTES_W - 18, h], 13, 400, SUBTEXT, DT_WORDBREAK);
            y += h + 7;
        }
        y += 12;
    }
    let height = y - top + 22;
    NOTES_H.store(height, Ordering::Relaxed);
    // How far it is scrolled.
    let view = DOCK_Y - TOP_H;
    if height > view {
        let thumb = (view * view / height).max(24);
        let at = TOP_H + (view - thumb) * (s.scroll as i32).min(height - view) / (height - view);
        c.fill_rect_argb([WIDTH - 8, at, 3, thumb], 0xff3a4151);
    }
}
