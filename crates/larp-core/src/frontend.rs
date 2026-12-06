//! Whether the title's frontend (the pause menu, its map, its tabs) is up,
//! for the keys and the key caps alike: the input poll and the title's
//! actions tell it here, and the prompts read it when a movie of the
//! frontend loads the icon movie, which it does each time it opens.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

/// How long after the pause or map button went down a movie that loads the
/// icon movie counts as the frontend's: it opens before the title's actions
/// say so (0.1 to 0.2 s in the log of 2026-12-05).
const OPENING_MS: u64 = 1500;

/// How long the menu table counts after it was last in use: between two
/// screens of the frontend (the pause menu to its map) the title's actions
/// leave the menu for 0.3 s to 1 s, and the next screen loads the icon movie then
/// (the log of 2026-12-05).
const BETWEEN_SCREENS_MS: u64 = 2500;

/// The shortest use of the menu table that counts afterwards: at the
/// start the title's actions say "tab menu" for 30 ms, and the HUD, which
/// loads the icon movie just then and keeps it, got the menu keys (the log
/// of 2026-12-06: its prompts showed Tab for E).
const SHORTEST_MENU_MS: u64 = 250;

static MENU_KEYS: AtomicBool = AtomicBool::new(false);
/// When the menu table last came into use, in ms from [`start`]; 0: long
/// ago.
static MENU_ON_MS: AtomicU64 = AtomicU64::new(0);
/// When the menu table was last in use, in ms from [`start`]; 0: never.
static MENU_KEYS_MS: AtomicU64 = AtomicU64::new(0);
static OPENER_HELD: AtomicBool = AtomicBool::new(false);
/// When the pause or map button last went down, in ms from [`start`]; 0:
/// never.
static OPENED_MS: AtomicU64 = AtomicU64::new(0);

fn start() -> Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    *START.get_or_init(Instant::now)
}

fn now_ms() -> u64 {
    u64::try_from(start().elapsed().as_millis()).unwrap_or(u64::MAX).max(1)
}

/// The menu keys' table is in use now (`game_context::tab_menu()`).
pub fn set_menu_keys(on: bool) {
    let was = MENU_KEYS.swap(on, Ordering::Relaxed);
    if on && !was {
        MENU_ON_MS.store(now_ms(), Ordering::Relaxed);
    } else if was && !on {
        let now = now_ms();
        let on_at = MENU_ON_MS.load(Ordering::Relaxed);
        if on_at == 0 || now.saturating_sub(on_at) >= SHORTEST_MENU_MS {
            MENU_KEYS_MS.store(now, Ordering::Relaxed);
        }
    }
}

/// Whether the stand-in pad holds its pause (Menu) or map (View) button;
/// called by each input poll.
pub fn note_opener(held: bool) {
    if held && !OPENER_HELD.swap(true, Ordering::Relaxed) {
        OPENED_MS.store(now_ms(), Ordering::Relaxed);
    } else if !held {
        OPENER_HELD.store(false, Ordering::Relaxed);
    }
}

/// Whether a movie opening now shows the menu keys: the menu table is in
/// use or has just been, or the pause or map button has just gone down.
#[must_use]
pub fn shows_menu_keys() -> bool {
    if MENU_KEYS.load(Ordering::Relaxed) {
        return true;
    }
    let now = now_ms();
    just_opened(now, OPENED_MS.load(Ordering::Relaxed))
        || within(now, MENU_KEYS_MS.load(Ordering::Relaxed), BETWEEN_SCREENS_MS)
}

/// Whether `at` (0: never) is at most `ms` before `now`.
fn within(now: u64, at: u64, ms: u64) -> bool {
    at != 0 && now.saturating_sub(at) <= ms
}

/// Whether a press at `opened` (0: none) still counts at `now`.
fn just_opened(now: u64, opened: u64) -> bool {
    within(now, opened, OPENING_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_table_counts_while_in_use_and_the_opener_once_pressed() {
        assert!(!shows_menu_keys());
        // A blip of the menu table does not count once it is over.
        set_menu_keys(true);
        assert!(shows_menu_keys());
        set_menu_keys(false);
        assert!(!shows_menu_keys());
        set_menu_keys(true);
        MENU_ON_MS.store(0, Ordering::Relaxed);
        set_menu_keys(false);
        // Between two screens of the frontend.
        assert!(shows_menu_keys());
        MENU_KEYS_MS.store(0, Ordering::Relaxed);
        assert!(!shows_menu_keys());
        note_opener(true);
        note_opener(false);
        assert!(shows_menu_keys());
    }

    #[test]
    fn a_press_counts_for_a_while_only() {
        assert!(just_opened(2000, 1000));
        assert!(!just_opened(5000, 1000));
        assert!(!just_opened(5000, 0));
    }
}
