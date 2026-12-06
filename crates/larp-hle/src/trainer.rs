//! The SAS trainer, ported from SAS ReVIctory: the game's own cheats and the
//! Z-ROX trainer's features (`zrox`), made on the game's update thread
//! (`update_point`, from the title's in-game tick) when the trainer panel
//! (`panel`) asks for them through `feed`.
//!
//! On unless `SAS_TRAINER=0`.

#![cfg(all(windows, target_arch = "x86_64"))]

#[allow(dead_code)]
pub mod cheats;
#[allow(dead_code)]
pub mod feed;
pub mod panel;
pub mod wardrobe;

/// Whether the trainer is offered.
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("SAS_TRAINER").is_none_or(|v| v != "0"))
}

/// Up to eight bytes at `address`, little-endian; `None` where nothing can
/// be read.
pub(crate) fn peek(address: usize, n: usize) -> Option<u64> {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    if n > 8 || address == 0 {
        return None;
    }
    let mut value = [0u8; 8];
    // SAFETY: the kernel copies at most eight bytes into `value`, and fails
    // where there is nothing to read.
    let ok = unsafe {
        ReadProcessMemory(GetCurrentProcess(), address as *const _, value.as_mut_ptr().cast(), n, std::ptr::null_mut())
    };
    (ok != 0).then(|| u64::from_le_bytes(value))
}

pub(crate) fn thread_id() -> u32 {
    // SAFETY: a plain query.
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

/// Starts the trainer's check of the title's image at `base`.
pub fn start(base: usize) {
    if enabled() {
        cheats::start(base);
    }
}

/// The game's update thread, at the start of a game tick: waiting cheats
/// and the trainer's kept toggles are made here.
pub fn update_point() {
    if enabled() {
        let _ = std::panic::catch_unwind(cheats::update_point);
    }
}
