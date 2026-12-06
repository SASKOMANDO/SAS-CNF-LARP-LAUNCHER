//! Web apps on the in-game phone: YouTube, DuckDuckGo and TikTok as more tiles of
//! its home screen, their pages shown on the 3D phone's own screen; and a tile
//! of SAS, which opens nothing yet.
//!
//! `hooks` is the title's side (the tiles, the launch), `webview` the pages (an
//! off-screen Edge WebView2, made when an app is first opened),
//! `larp_gpu::phone_screen` the picture, `modules::gameinput::phone` the mouse, keys and pad.
//! On unless `SAS_PHONE_APPS=0`. With it on and never opened nothing runs but
//! the hooks.
//!
//! From VIctory (GPL-3.0): zeex64, SovietBearz0r; by way of SAS ReVIctory.

mod detour;
mod hooks;
mod icon;
mod webview;

use std::sync::atomic::{AtomicBool, Ordering};

use larp_gpu::phone_screen::{self, PhoneApp};

/// Puts the tiles on the phone, unless asked not to or the title is another
/// build.
///
/// # Safety
/// `base` is the mapped title image whose executable has hash `build`; it
/// runs no code yet.
pub unsafe fn install(build: &str, base: usize) {
    if std::env::var("SAS_PHONE_APPS").is_ok_and(|v| v.trim() == "0") {
        return;
    }
    if build != hooks::BUILD {
        tracing::info!("phone: no web apps for this build");
        return;
    }
    // SAFETY: as the caller says.
    match unsafe { hooks::install(base) } {
        Ok(()) => tracing::info!("phone: our apps are on its home screen"),
        Err(why) => tracing::warn!(why, "phone: no web apps"),
    }
}

/// A tile of ours was launched.
fn launch(app: PhoneApp) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    phone_screen::open(app);
    if !STARTED.swap(true, Ordering::AcqRel)
        && std::thread::Builder::new().name("larp-phone-pages".into()).spawn(webview::run).is_err()
    {
        STARTED.store(false, Ordering::Release);
        phone_screen::close();
    }
}

/// Whether an app is open and has the mouse, the keys and the pad: not under
/// the layer's own menu.
pub fn has_input() -> bool {
    phone_screen::is_open() && !crate::settings::is_open()
}
