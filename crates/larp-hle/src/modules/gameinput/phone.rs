//! The input of the phone's web apps (`crate::phone`). While one is open the
//! title gets pads at rest and no keys, and the player has the page:
//!
//! - the mouse moves the phone's cursor; left clicks, right goes back (out of
//!   the app at its first page), as do the keys the title's own back has (Ctrl,
//!   and Backspace with nothing to erase), the wheel scrolls; keys type; Esc
//!   closes;
//! - a pad's left stick moves the cursor, its right stick or the d-pad
//!   scrolls; A clicks, B goes back, X searches, Y plays and pauses, View
//!   closes.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use larp_gpu::phone_screen::{self, PhoneInput};
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetKeyState};
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

use super::{A, B, DOWN, KeyState, LEFT, PADS, PadState, RIGHT, UP, VIEW, X, Y, lock};

/// An app was open, and what closed it (or anything else) may still be held:
/// the title gets nothing until all is let go.
static HELD_BACK: AtomicBool = AtomicBool::new(false);

/// Whether the title gets no input because of the phone's apps: the mouse
/// then does not turn its camera.
pub fn holding() -> bool {
    phone_screen::is_open() || HELD_BACK.load(Ordering::Acquire)
}

/// The apps' share of a poll, behind the layer's own menu. `lately`: a key
/// was pressed lately and is still down (`super::key_lately`).
pub(super) fn input(
    (pads, keys): ([Option<PadState>; PADS], Vec<KeyState>),
    lately: bool,
) -> ([Option<PadState>; PADS], Vec<KeyState>) {
    static PREVIOUS: Mutex<Option<(u32, Instant)>> = Mutex::new(None);
    if phone_screen::is_open() {
        HELD_BACK.store(true, Ordering::Release);
        let mut previous = lock(&PREVIOUS);
        if crate::phone::has_input() {
            let now = Instant::now();
            let pad = pads.iter().flatten().find(|p| p.pressed()).copied().unwrap_or_default();
            // (What is held as the app opens, its launch, is no press in it.)
            let (held, at) = previous.unwrap_or((pad.buttons, now));
            let seconds = now.saturating_duration_since(at).as_secs_f32().min(0.05);
            for input in pad_inputs(&pad, held, seconds) {
                phone_screen::push_input(input);
            }
            *previous = Some((pad.buttons, now));
        } else {
            *previous = None;
        }
    } else {
        *lock(&PREVIOUS) = None;
        if !HELD_BACK.load(Ordering::Acquire) {
            return (pads, keys);
        }
        // The mouse's buttons, left to right, with its two side ones.
        // SAFETY: a plain query.
        let mouse = [1, 2, 4, 5, 6].into_iter().any(|vk| unsafe { GetAsyncKeyState(vk) } < 0);
        if !mouse && !lately && !pads.iter().flatten().any(|p| p.buttons != 0) {
            HELD_BACK.store(false, Ordering::Release);
            return (pads, keys);
        }
    }
    (pads.map(|p| p.map(|_| PadState::default())), Vec::new())
}

/// What a pad does in the page, `held` its buttons `seconds` ago. The stick
/// moves the cursor here.
fn pad_inputs(pad: &PadState, held: u32, seconds: f32) -> Vec<PhoneInput> {
    let mut inputs = Vec::new();
    let past = |v: f32, rest: f32| if v.abs() > rest { v } else { 0.0 };
    let (x, y) = (past(pad.left_x, 0.16), past(pad.left_y, 0.16));
    if x != 0.0 || y != 0.0 {
        phone_screen::move_cursor(x * 0.75 * seconds, -y * 0.5 * seconds);
    }
    let on = |bit: u32| f32::from(u8::from(pad.buttons & bit != 0));
    let scroll = (past(pad.right_y, 0.18) * 900.0 + (on(UP) - on(DOWN)) * 650.0) * seconds;
    if scroll as i32 != 0 {
        inputs.push(PhoneInput::Scroll(scroll as i32));
    }
    let (pressed, released) = (pad.buttons & !held, held & !pad.buttons);
    if pressed & A != 0 {
        inputs.push(PhoneInput::Click(true));
    }
    if released & A != 0 {
        inputs.push(PhoneInput::Click(false));
    }
    for (bit, input) in [(X, PhoneInput::Search), (Y, PhoneInput::PlayPause), (B, PhoneInput::Back)] {
        if pressed & bit != 0 {
            inputs.push(input);
        }
    }
    // Ten seconds of a video each.
    for (bit, vk) in [(LEFT, 0x25), (RIGHT, 0x27)] {
        if pressed & bit != 0 {
            inputs.extend([true, false].map(|down| PhoneInput::Key { vk, down, modifiers: 0 }));
        }
    }
    if pressed & VIEW != 0 {
        phone_screen::close();
    }
    inputs
}

/// The apps' share of the title window's messages: whether it took the
/// message.
pub fn window_message(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> bool {
    /// The mouse was put in the middle of the window, where its moves are
    /// counted from.
    static CENTRED: AtomicBool = AtomicBool::new(false);
    if !crate::phone::has_input() {
        CENTRED.store(false, Ordering::Relaxed);
        return false;
    }
    const VK_ESCAPE: u16 = 0x1B;
    const VK_CONTROL: u16 = 0x11;
    // Alt+F4, Alt+Enter and F10 come as other messages and stay what they are,
    // as do the layer's and the trainer's function keys.
    let function_key = (0x70..=0x87).contains(&wparam);
    match message {
        wm::WM_KEYDOWN | wm::WM_KEYUP if function_key => return false,
        wm::WM_KEYDOWN | wm::WM_KEYUP => {
            let (vk, down) = (wparam as u16, message == wm::WM_KEYDOWN);
            // Ctrl, the title's back too, is also held for an edit (Ctrl + V):
            // it goes back when it was pressed and let go alone.
            static CTRL_ALONE: AtomicBool = AtomicBool::new(false);
            let repeat = lparam & (1 << 30) != 0;
            if vk == VK_CONTROL && down {
                if !repeat {
                    CTRL_ALONE.store(true, Ordering::Relaxed);
                }
            } else if vk != VK_CONTROL && down {
                CTRL_ALONE.store(false, Ordering::Relaxed);
            }
            if vk == VK_CONTROL && !down && CTRL_ALONE.swap(false, Ordering::Relaxed) && is_back(vk) {
                phone_screen::push_input(PhoneInput::Back);
            }
            if vk == VK_ESCAPE {
                if down {
                    phone_screen::close();
                }
            } else if vk != VK_CONTROL && is_back(vk) {
                if down {
                    phone_screen::push_input(PhoneInput::BackKey { vk, modifiers: 0, repeat });
                }
            } else {
                // SAFETY: plain queries, on the window's thread.
                let held = |vk: i32| unsafe { GetKeyState(vk) } < 0;
                let modifiers = u8::from(held(0x12)) | u8::from(held(0x11)) << 1 | u8::from(held(0x10)) << 3;
                phone_screen::push_input(PhoneInput::Key { vk, down, modifiers });
            }
        }
        wm::WM_CHAR => {
            if let Some(c) = char::from_u32(wparam as u32).filter(|c| !c.is_control()) {
                phone_screen::push_input(PhoneInput::Char(c));
            }
        }
        wm::WM_MOUSEMOVE => {
            if let Some((dx, dy, height)) = moved(hwnd, CENTRED.swap(true, Ordering::Relaxed)) {
                // The phone's height in two thirds of the window's, and as
                // fast across (its screen is 9 by 16).
                let whole = height as f32 * 0.65;
                phone_screen::move_cursor(dx as f32 / (whole * 9.0 / 16.0), dy as f32 / whole);
            }
        }
        wm::WM_LBUTTONDOWN | wm::WM_LBUTTONDBLCLK => phone_screen::push_input(PhoneInput::Click(true)),
        wm::WM_LBUTTONUP => phone_screen::push_input(PhoneInput::Click(false)),
        wm::WM_RBUTTONDOWN | wm::WM_XBUTTONDOWN => phone_screen::push_input(PhoneInput::Back),
        wm::WM_RBUTTONUP | wm::WM_XBUTTONUP | wm::WM_MBUTTONDOWN | wm::WM_MBUTTONUP => {}
        wm::WM_MOUSEWHEEL => {
            phone_screen::push_input(PhoneInput::Scroll(i32::from((wparam >> 16) as u16 as i16)));
        }
        wm::WM_SETCURSOR if (lparam & 0xffff) == wm::HTCLIENT as isize => {
            // The phone has its own cursor.
            // SAFETY: hides the cursor inside our client area, on the window's thread.
            unsafe { wm::SetCursor(std::ptr::null_mut()) };
        }
        _ => return false,
    }
    true
}

/// Whether `vk` is the title's back (a pad's B) on foot, where the phone is
/// used, as its prompts say: Ctrl and Backspace unless bound otherwise.
/// Backspace always is.
fn is_back(vk: u16) -> bool {
    use larp_core::controls::{self, Context};
    let vk = match vk {
        0x10 => 0xA0,
        0x11 => 0xA2,
        0x12 => 0xA4,
        vk => vk,
    };
    vk == 0x08
        || controls::with(|c| c.held(Context::Foot, larp_core::pad::PadControl::B, &|key| u16::from(key) == vk))
}

/// How far the mouse is from the middle of the window `hwnd`, where it is put
/// back, and the window's height; nothing if it was not put there before
/// (`counted`) or the window is not in front.
fn moved(hwnd: HWND, counted: bool) -> Option<(i32, i32, i32)> {
    let mut client = RECT::default();
    let mut middle = POINT::default();
    let mut at = POINT::default();
    // SAFETY: plain queries of the window and the cursor.
    unsafe {
        if wm::GetForegroundWindow() != hwnd || wm::GetClientRect(hwnd, &mut client) == 0 {
            return None;
        }
        middle.x = client.right / 2;
        middle.y = client.bottom / 2;
        if ClientToScreen(hwnd, &mut middle) == 0 || wm::GetCursorPos(&mut at) == 0 {
            return None;
        }
        let (dx, dy) = (at.x - middle.x, at.y - middle.y);
        if (dx, dy) == (0, 0) {
            return None;
        }
        wm::SetCursorPos(middle.x, middle.y);
        counted.then_some((dx, dy, client.bottom.max(1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pads_buttons_act_once() {
        let pad = PadState { buttons: A | B | LEFT, ..Default::default() };
        let pressed = pad_inputs(&pad, 0, 0.01);
        assert!(pressed.contains(&PhoneInput::Click(true)) && pressed.contains(&PhoneInput::Back));
        assert!(pressed.contains(&PhoneInput::Key { vk: 0x25, down: false, modifiers: 0 }));
        assert!(pad_inputs(&pad, pad.buttons, 0.01).is_empty());
        assert_eq!(pad_inputs(&PadState::default(), A, 0.01), [PhoneInput::Click(false)]);
        let stick = PadState { right_y: 1.0, ..Default::default() };
        assert_eq!(pad_inputs(&stick, 0, 0.01), [PhoneInput::Scroll(9)]);
    }
}
