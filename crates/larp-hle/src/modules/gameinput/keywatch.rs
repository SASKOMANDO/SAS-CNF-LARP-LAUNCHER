//! Where the keyboard gets lost, when a player says it stopped and Alt+Tab
//! brought it back: when the window loses focus, one line tells how far the
//! movement keys (W, A, S, D together; no other key, and not which) came in
//! the seconds before. Each number is a count of polls or readings:
//!
//! - held: the keyboard has one down, as the system says to nobody else
//!   (`win32u`, past a trainer's hook on `GetAsyncKeyState`);
//! - seen: our own read of the keys says so too (less than held: something
//!   in the process hides the keys);
//! - passed: it got past the layer's menus and the phone's apps;
//! - pushed: the pad's left stick was pushed by it or anything else;
//! - read: the title took a pad's reading;
//! - no control: the title itself had the player's controls off.

use std::sync::{LazyLock, Mutex};
use std::time::Instant;

use super::{KeyState, PadState, lock};

const SECONDS: usize = 12;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Counts {
    second: u64,
    polls: u32,
    held: u32,
    seen: u32,
    passed: u32,
    pushed: u32,
    read: u32,
    no_control: u32,
}

#[derive(Default)]
struct Watch {
    ring: [Counts; SECONDS],
    focused: bool,
}

impl Watch {
    fn at(&mut self, second: u64) -> &mut Counts {
        let c = &mut self.ring[(second % SECONDS as u64) as usize];
        if c.second != second {
            *c = Counts { second, ..Default::default() };
        }
        c
    }

    /// The seconds up to `second`, summed.
    fn total(&self, second: u64) -> Counts {
        self.ring.iter().filter(|c| c.polls != 0 && c.second + SECONDS as u64 > second).fold(
            Counts { second, ..Default::default() },
            |a, c| Counts {
                second,
                polls: a.polls + c.polls,
                held: a.held + c.held,
                seen: a.seen + c.seen,
                passed: a.passed + c.passed,
                pushed: a.pushed + c.pushed,
                read: a.read + c.read,
                no_control: a.no_control + c.no_control,
            },
        )
    }
}

static WATCH: LazyLock<Mutex<Watch>> = LazyLock::new(Mutex::default);
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

/// From 1: 0 is an unused entry of the ring.
fn second() -> u64 {
    START.elapsed().as_secs() + 1
}

const MOVEMENT: [u8; 4] = [b'W', b'A', b'S', b'D'];

fn moving(keys: &[KeyState]) -> bool {
    keys.iter().any(|k| MOVEMENT.contains(&k.virtual_key))
}

/// A movement key is down, asked past the hooks on user32's functions.
fn held() -> bool {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    type Ask = unsafe extern "system" fn(i32) -> i16;
    static ASK: LazyLock<Option<Ask>> = LazyLock::new(|| {
        // SAFETY: terminated names; the function has `GetAsyncKeyState`'s signature.
        unsafe {
            let module = GetModuleHandleW(windows_sys::core::w!("win32u.dll"));
            if module.is_null() {
                return None;
            }
            GetProcAddress(module, c"NtUserGetAsyncKeyState".as_ptr().cast())
                .map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, Ask>(f))
        }
    });
    // SAFETY: a plain query.
    ASK.is_some_and(|ask| MOVEMENT.iter().any(|&vk| unsafe { ask(i32::from(vk)) } < 0))
}

/// A poll: the keys as read and as the menus let them through.
pub(super) fn polled(seen: bool, passed: &[KeyState], focused: bool) {
    let held = focused && held();
    let no_control = larp_loader::game_context::in_menu();
    let now = second();
    let mut w = lock(&WATCH);
    let lost = w.focused && !focused;
    w.focused = focused;
    if lost {
        let Counts { polls, held, seen, passed, pushed, read, no_control, .. } = w.total(now);
        drop(w);
        tracing::info!(
            polls, held, seen, passed, pushed, read, no_control,
            "keyboard: focus lost; the movement keys in the seconds before"
        );
        return;
    }
    if focused {
        let c = w.at(now);
        c.polls += 1;
        c.held += u32::from(held);
        c.seen += u32::from(seen);
        c.passed += u32::from(moving(passed));
        c.no_control += u32::from(no_control);
    }
}

/// Whether the keys as read have a movement key.
pub(super) fn seen(keys: &[KeyState]) -> bool {
    moving(keys)
}

/// The pad the title is offered.
pub(super) fn pad(pad: &PadState) {
    if pad.left_x != 0.0 || pad.left_y != 0.0 {
        let mut w = lock(&WATCH);
        if w.focused {
            w.at(second()).pushed += 1;
        }
    }
}

/// The title took a pad's reading.
pub(super) fn title_read() {
    let mut w = lock(&WATCH);
    if w.focused {
        w.at(second()).read += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_seconds_are_not_counted() {
        let mut w = Watch::default();
        w.at(1).polls = 5;
        w.at(1).held = 5;
        w.at(8).polls = 3;
        w.at(8).held = 1;
        assert_eq!((w.total(8).polls, w.total(8).held), (8, 6));
        assert_eq!(w.total(14).polls, 3);
        // The same entry of the ring, a round later.
        w.at(13).polls = 1;
        assert_eq!(w.total(13).polls, 4);
    }
}
