//! Small code-patching helpers for the SAS keyboard and mouse hooks
//! (`cam_mouse`), as in ReVIctory's loader.

#![cfg(windows)]

/// Writes `code` at `at` (title code, made writable for it and put back).
///
/// # Safety
/// `at..at + code.len()` is mapped code no thread runs yet.
pub unsafe fn write_code(at: usize, code: &[u8]) -> Result<(), &'static str> {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut old = 0;
    // SAFETY: as the caller says.
    unsafe {
        if VirtualProtect(at as *const _, code.len(), PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return Err("Windows would not make it writable");
        }
        std::ptr::copy_nonoverlapping(code.as_ptr(), at as *mut u8, code.len());
        VirtualProtect(at as *const _, code.len(), old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), at as *const _, code.len());
    }
    Ok(())
}

/// The title's bytes at `offset` of the image, if they are `bytes`.
///
/// # Safety
/// The image of `size` bytes at `base` is mapped.
pub unsafe fn matches(base: usize, size: usize, offset: usize, bytes: &[u8]) -> Result<bool, &'static str> {
    if offset.checked_add(bytes.len()).is_none_or(|end| end > size) {
        return Err("outside the image");
    }
    // SAFETY: inside the mapped image (checked above).
    Ok(unsafe { std::slice::from_raw_parts((base + offset) as *const u8, bytes.len()) } == bytes)
}

const STUBS_LEN: usize = 64 << 10;

/// Memory for code within reach of a `jmp rel32` at `at`.
pub fn near(at: usize) -> Option<usize> {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};
    let at = at & !0xffff;
    (0x10_0000..0x7000_0000).step_by(0x10_0000).flat_map(|d| [at.checked_sub(d), at.checked_add(d)]).flatten().find_map(|place| {
        // SAFETY: reserves free memory at that address or fails.
        let got = unsafe { VirtualAlloc(place as *const _, STUBS_LEN, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) } as usize;
        (got != 0).then_some(got)
    })
}
