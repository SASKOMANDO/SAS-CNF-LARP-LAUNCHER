//! Detours of title functions whose first instructions are known and do not
//! depend on where they stand: 14 bytes or more of them become a jump to ours.

use std::sync::Mutex;

use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};

const ABS_JMP_LEN: usize = 14;

struct TrampolinePool {
    base: *mut u8,
    used: usize,
    cap: usize,
}

// SAFETY: only accessed under `POOL`'s Mutex.
unsafe impl Send for TrampolinePool {}

static POOL: Mutex<TrampolinePool> = Mutex::new(TrampolinePool {
    base: std::ptr::null_mut(),
    used: 0,
    cap: 0,
});

/// Writes `ff 25 00 00 00 00 <u64 target>` (14 bytes) at `dst`.
unsafe fn write_abs_jmp(dst: *mut u8, target: usize) {
    let mut patch = [0u8; ABS_JMP_LEN];
    patch[0] = 0xFF;
    patch[1] = 0x25;
    patch[6..14].copy_from_slice(&(target as u64).to_le_bytes());
    // SAFETY: caller ensures `dst` is writable for 14 bytes.
    unsafe { std::ptr::copy_nonoverlapping(patch.as_ptr(), dst, ABS_JMP_LEN) };
}

fn alloc_trampoline(bytes: usize) -> Result<*mut u8, String> {
    let aligned = bytes.next_multiple_of(16);
    let mut pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
    if pool.base.is_null() || pool.used + aligned > pool.cap {
        let cap = 4096usize;
        // SAFETY: reserving a single private RWX page for detour trampolines.
        let mem = unsafe {
            VirtualAlloc(
                std::ptr::null(),
                cap,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_EXECUTE_READWRITE,
            )
        };
        if mem.is_null() {
            return Err("no memory for the ways back".into());
        }
        pool.base = mem.cast::<u8>();
        pool.used = 0;
        pool.cap = cap;
    }
    // SAFETY: within the allocated trampoline page.
    let out = unsafe { pool.base.add(pool.used) };
    pool.used += aligned;
    Ok(out)
}

/// Code that runs the function at `target` whose first instructions are
/// `prologue`: those, then a jump behind them.
pub(super) fn trampoline(target: usize, prologue: &[u8]) -> Result<usize, String> {
    let code = alloc_trampoline(prologue.len() + ABS_JMP_LEN)?;
    // SAFETY: fresh code memory of that length.
    unsafe {
        std::ptr::copy_nonoverlapping(prologue.as_ptr(), code, prologue.len());
        write_abs_jmp(code.add(prologue.len()), target + prologue.len());
    }
    Ok(code as usize)
}

/// Makes the first `len` bytes of the function at `target` a jump to `hook`.
///
/// # Safety
/// They are whole instructions, no thread runs them yet, and `hook` has the
/// function's ABI.
pub(super) unsafe fn place(target: usize, len: usize, hook: usize) -> Result<(), &'static str> {
    if len < ABS_JMP_LEN {
        return Err("too few bytes for a jump");
    }
    let mut jump = vec![0x90u8; len];
    // SAFETY: the vector holds the jump; the rest as the caller says.
    unsafe {
        write_abs_jmp(jump.as_mut_ptr(), hook);
        larp_loader::sas_code::write_code(target, &jump)
    }
}
