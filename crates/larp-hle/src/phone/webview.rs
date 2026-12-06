//! The phone's pages: an off-screen Edge WebView2 for each app, made when the
//! app is first opened, from the runtime Windows comes with
//! (`EmbeddedBrowserWebView.dll`, no DLL of ours).
//!
//! The page is a phone's (a mobile user agent, 432 x 768; TikTok's is a
//! computer's made smaller); while its app is
//! open its window is captured about 30 times a second
//! (`PrintWindow`) into `larp_gpu::phone_screen`, and the player's input goes to
//! it by the DevTools protocol. Videos stop when the app is closed.

use std::ffi::{OsStr, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use larp_gpu::phone_screen::{self, PhoneApp, PhoneInput};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, HBITMAP, HDC, SelectObject,
};
use windows_sys::Win32::Storage::Xps::PrintWindow;
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemAlloc,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    HWND_BOTTOM, LWA_ALPHA, MSG, PM_REMOVE,
    PeekMessageW, RegisterClassW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SetLayeredWindowAttributes, SetWindowPos, TranslateMessage, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP, WS_VISIBLE,
};
use windows_sys::core::{BOOL, GUID};

/// Capture dimensions: exact 9:16 portrait (half-res of `864x1536`, super crisp
/// and fast to capture & upload at 30 FPS).
const VIEW_W: i32 = 432;
const VIEW_H: i32 = 768;

/// `PW_RENDERFULLCONTENT` (captures DirectComposition / Chromium WebView2 content).
const PW_RENDERFULLCONTENT: u32 = 2;

const YOUTUBE_URL: &str = "https://m.youtube.com";
const DUCKDUCKGO_URL: &str = "https://duckduckgo.com";
const TIKTOK_URL: &str = "https://www.tiktok.com/foryou";
const MOBILE_USER_AGENT: &str = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Mobile Safari/537.36";

const IID_IUNKNOWN: GUID = GUID {
    data1: 0x00000000,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

const IID_ICOREWEBVIEW2_ENVIRONMENT_OPTIONS: GUID = GUID {
    data1: 0x2fde08a8,
    data2: 0x1e9a,
    data3: 0x4766,
    data4: [0x8c, 0x05, 0x95, 0xa9, 0xce, 0xb9, 0xd1, 0xc5],
};

const IID_ICOREWEBVIEW2_SETTINGS2: GUID = GUID {
    data1: 0xee9a0f68,
    data2: 0xf46c,
    data3: 0x4e32,
    data4: [0xac, 0x23, 0xef, 0x8c, 0xac, 0x22, 0x4d, 0x2a],
};

const BROWSER_ARGS: &str = concat!(
    "--disable-features=CalculateNativeWinOcclusion ",
    "--disable-backgrounding-occluded-windows ",
    "--disable-renderer-backgrounding ",
    "--disable-background-timer-throttling ",
    "--autoplay-policy=no-user-gesture-required ",
    // A page's pixel is one of the picture's, whatever the size Windows shows
    // text and windows at: the cursor is where it is seen.
    "--force-device-scale-factor=1"
);
/// The tests' pages are not heard.
const MUTE: &str = if cfg!(test) { " --mute-audio" } else { "" };

/// Injected into every document before YouTube's scripts run so offscreen/occluded
/// WebView2 never triggers mobile YouTube's background-play auto-pause, and so
/// timeline seeks recover smoothly instead of stalling on an infinite buffer.
const ANTI_PAUSE_SCRIPT: &str = r#"(function(){
  try {
    Object.defineProperty(document, 'hidden', { get: function(){ return false; }, configurable: true });
    Object.defineProperty(document, 'webkitHidden', { get: function(){ return false; }, configurable: true });
    Object.defineProperty(document, 'visibilityState', { get: function(){ return 'visible'; }, configurable: true });
    Object.defineProperty(document, 'webkitVisibilityState', { get: function(){ return 'visible'; }, configurable: true });
    document.hasFocus = function(){ return true; };
    // Match `window.screen` & `window.outer*` to our 432x768 phone viewport:
    // mobile YouTube checks `(outerWidth*outerHeight)/(screen.width*screen.height) < 0.33`
    // and treats a 432x768 window on a desktop monitor as unauthorized PiP,
    // calling `pauseVideo()` on every `timeupdate` (~250ms)!
    var vw = function(){ return window.innerWidth || 432; };
    var vh = function(){ return window.innerHeight || 768; };
    Object.defineProperty(window.screen, 'width', { get: vw, configurable: true });
    Object.defineProperty(window.screen, 'height', { get: vh, configurable: true });
    Object.defineProperty(window.screen, 'availWidth', { get: vw, configurable: true });
    Object.defineProperty(window.screen, 'availHeight', { get: vh, configurable: true });
    Object.defineProperty(window, 'outerWidth', { get: vw, configurable: true });
    Object.defineProperty(window, 'outerHeight', { get: vh, configurable: true });
    var stop = function(e){ e.stopImmediatePropagation(); };
    document.addEventListener('visibilitychange', stop, true);
    document.addEventListener('webkitvisibilitychange', stop, true);
    window.addEventListener('blur', stop, true);
    window.addEventListener('pagehide', stop, true);
    window.addEventListener('freeze', stop, true);

    // Cap YouTube media volume to 50% so it blends nicely with GTA VI audio.
    try {
      var volDesc = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, 'volume');
      if (volDesc && volDesc.get && volDesc.set) {
        Object.defineProperty(HTMLMediaElement.prototype, 'volume', {
          configurable: true,
          get: function() { return Math.min(1, volDesc.get.call(this) * 2); },
          set: function(val) {
            var n = Number(val);
            if (!isFinite(n)) n = 1;
            volDesc.set.call(this, Math.max(0, Math.min(1, n)) * 0.5);
          }
        });
      }
      var enforceVol = function(el) {
        if (el && volDesc && volDesc.get && volDesc.set && volDesc.get.call(el) > 0.51) {
          volDesc.set.call(el, 0.5);
        }
      };
      document.addEventListener('play', function(e) { enforceVol(e.target); }, true);
      document.addEventListener('loadedmetadata', function(e) { enforceVol(e.target); }, true);
    } catch (_) {}

    function activeVideo() {
      var vids = document.querySelectorAll('video');
      if (!vids.length) return null;
      if (vids.length === 1) return vids[0];
      var cy = window.innerHeight * 0.5;
      var best = null;
      var bestDist = 1e9;
      for (var i = 0; i < vids.length; i++) {
        var r = vids[i].getBoundingClientRect();
        if (r.width < 40 || r.height < 40) continue;
        var mid = (r.top + r.bottom) * 0.5;
        var d = Math.abs(mid - cy);
        if (d < bestDist) { bestDist = d; best = vids[i]; }
      }
      return best || vids[0];
    }

    window.__ytAppClosed = false;

    // Direct click-to-seek on mobile YouTube's timeline bar so tapping any
    // point on the scrubber jumps cleanly without mobile-touch-drag stalls.
    function findScrubber(x, y) {
      var sels = [
        '.progress-bar-line',
        '.ytProgressBarLineProgressBarLine',
        'ytm-progress-bar',
        '.ytp-progress-bar',
        '.player-controls-bottom [role="slider"]',
        '[role="slider"]'
      ];
      for (var i = 0; i < sels.length; i++) {
        var els = document.querySelectorAll(sels[i]);
        for (var j = 0; j < els.length; j++) {
          var r = els[j].getBoundingClientRect();
          if (r.width >= 80 && x >= r.left - 8 && x <= r.right + 8 && y >= r.top - 18 && y <= r.bottom + 18) {
            return r;
          }
        }
      }
      return null;
    }
    function seekVideoTo(v, target) {
      if (!v || !v.duration || !isFinite(v.duration)) return;
      var clamped = Math.max(0, Math.min(v.duration - 0.5, target));
      var wasPaused = v.paused;
      try { v.currentTime = clamped; } catch (_) {}
      if (!wasPaused) {
        var p = v.play();
        if (p && p.catch) p.catch(function(){});
      }
    }
    var swallowClick = false;
    window.addEventListener('mousedown', function(e) {
      var v = activeVideo();
      if (!v || !v.duration || !isFinite(v.duration)) return;
      var r = findScrubber(e.clientX, e.clientY);
      if (!r) return;
      var ratio = Math.max(0, Math.min(1, (e.clientX - r.left) / r.width));
      seekVideoTo(v, ratio * v.duration);
      swallowClick = true;
      e.stopImmediatePropagation();
      e.preventDefault();
    }, true);
    window.addEventListener('mouseup', function(e) {
      if (swallowClick) {
        e.stopImmediatePropagation();
        e.preventDefault();
      }
    }, true);
    window.addEventListener('click', function(e) {
      if (swallowClick) {
        swallowClick = false;
        e.stopImmediatePropagation();
        e.preventDefault();
      }
    }, true);
    window.addEventListener('keydown', function(e) {
      var tag = (document.activeElement && document.activeElement.tagName || '').toLowerCase();
      if (tag === 'input' || tag === 'textarea') return;
      if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
        var v = activeVideo();
        if (v && v.duration && isFinite(v.duration)) {
          seekVideoTo(v, v.currentTime + (e.key === 'ArrowRight' ? 10 : -10));
          e.stopImmediatePropagation();
          e.preventDefault();
        }
      }
    }, true);

    // One notch of the wheel (a flick of the stick) is one video further or
    // back where the page shows one at a time: YouTube Shorts and TikTok.
    // Shorts knows only a finger's swipe, but has a pair of buttons for screen
    // readers (the one back, then the one on, whatever the language);
    // TikTok's videos are a list that stops at each.
    function stepper(under) {
      if (/(^|\.)youtube\.com$/.test(location.hostname)) {
        if (location.pathname.indexOf('/shorts') !== 0) return null;
        var nav = document.querySelectorAll('.ytShortsCarouselShortsA11yNavButton, shorts-carousel .hidden-a11y-nav button');
        if (nav.length < 2) return null;
        return function(dir) { nav[dir > 0 ? 1 : 0].click(); };
      }
      if (/(^|\.)tiktok\.com$/.test(location.hostname)) {
        var list = under && under.closest && under.closest('#column-list-container');
        if (!list) return null;
        return function(dir) { list.scrollBy({ top: dir * list.clientHeight, behavior: 'smooth' }); };
      }
      return null;
    }
    // A list under the cursor that scrolls by itself (the comments) keeps the wheel.
    function scrollsItself(el) {
      for (; el && el !== document.body && el !== document.documentElement; el = el.parentElement) {
        if (el.scrollHeight > el.clientHeight + 4 && /^(auto|scroll)$/.test(getComputedStyle(el).overflowY)) return true;
      }
      return false;
    }
    var lastStep = 0;
    window.addEventListener('wheel', function(e) {
      if (Math.abs(e.deltaY) < 4) return;
      var step = stepper(e.target);
      if (!step || (scrollsItself(e.target) && !e.target.closest('#column-list-container'))) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      var now = Date.now();
      if (now - lastStep < 420) return;
      lastStep = now;
      step(e.deltaY > 0 ? 1 : -1);
    }, { passive: false, capture: true });

    // Watchdog for offscreen MSE seek stalls on normal (non-Shorts) videos.
    var lastTime = -1;
    var stallTicks = 0;
    var lastNudge = 0;
    setInterval(function(){
      if (window.__ytAppClosed) return;
      if (location.pathname && location.pathname.indexOf('/shorts') === 0) {
        stallTicks = 0;
        return;
      }
      var v = activeVideo();
      if (!v || v.ended || !v.duration || !isFinite(v.duration)) { stallTicks = 0; return; }
      var stuckSeeking = v.seeking || (!v.paused && v.readyState < 3 && Math.abs(v.currentTime - lastTime) < 0.01);
      lastTime = v.currentTime;
      if (stuckSeeking) {
        stallTicks++;
        var now = Date.now();
        if (stallTicks >= 4 && now - lastNudge > 3000) {
          lastNudge = now;
          stallTicks = 0;
          try {
            var t = v.currentTime;
            v.currentTime = Math.min(v.duration - 0.5, t + 0.05);
            var p = v.play();
            if (p && p.catch) p.catch(function(){});
          } catch (_) {}
        }
      } else {
        stallTicks = 0;
      }
    }, 550);
  } catch (_) {}
})();"#;

// (The Win32 spelling, kept for the signatures that mirror the COM API.)
#[allow(clippy::upper_case_acronyms)]
type HRESULT = i32;
const S_OK: HRESULT = 0;
const E_NOINTERFACE: HRESULT = -2147467262;
const E_POINTER: HRESULT = -2147467261;

fn guid_eq(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

/// Allocates a null-terminated UTF-16 string with `CoTaskMemAlloc` for COM getters.
unsafe fn alloc_com_wstr(s: &str) -> *mut u16 {
    let w = wide(s);
    let bytes = w.len() * std::mem::size_of::<u16>();
    let ptr = unsafe { CoTaskMemAlloc(bytes) }.cast::<u16>();
    if !ptr.is_null() {
        unsafe { std::ptr::copy_nonoverlapping(w.as_ptr(), ptr, w.len()) };
    }
    ptr
}

/// Minimal `ICoreWebView2EnvironmentOptions` COM object so we can disable Chromium's
/// native Win32 occlusion tracker and background video throttling.
#[repr(C)]
struct EnvOptions {
    vtable: *const EnvOptionsVtbl,
    refs: AtomicU32,
    target_version: String,
}

#[repr(C)]
struct EnvOptionsVtbl {
    qi: unsafe extern "system" fn(*mut EnvOptions, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut EnvOptions) -> u32,
    release: unsafe extern "system" fn(*mut EnvOptions) -> u32,
    get_additional_args: unsafe extern "system" fn(*mut EnvOptions, *mut *mut u16) -> HRESULT,
    put_additional_args: unsafe extern "system" fn(*mut EnvOptions, *const u16) -> HRESULT,
    get_language: unsafe extern "system" fn(*mut EnvOptions, *mut *mut u16) -> HRESULT,
    put_language: unsafe extern "system" fn(*mut EnvOptions, *const u16) -> HRESULT,
    get_target_ver: unsafe extern "system" fn(*mut EnvOptions, *mut *mut u16) -> HRESULT,
    put_target_ver: unsafe extern "system" fn(*mut EnvOptions, *const u16) -> HRESULT,
    get_sso: unsafe extern "system" fn(*mut EnvOptions, *mut BOOL) -> HRESULT,
    put_sso: unsafe extern "system" fn(*mut EnvOptions, BOOL) -> HRESULT,
}

unsafe extern "system" fn opt_qi(
    this: *mut EnvOptions,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    unsafe {
        if !iid.is_null()
            && (guid_eq(&*iid, &IID_IUNKNOWN)
                || guid_eq(&*iid, &IID_ICOREWEBVIEW2_ENVIRONMENT_OPTIONS))
        {
            (*this).refs.fetch_add(1, Ordering::Relaxed);
            *out = this.cast();
            S_OK
        } else {
            *out = std::ptr::null_mut();
            E_NOINTERFACE
        }
    }
}

unsafe extern "system" fn opt_add_ref(this: *mut EnvOptions) -> u32 {
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn opt_release(this: *mut EnvOptions) -> u32 {
    let prev = unsafe { (*this).refs.fetch_sub(1, Ordering::AcqRel) };
    if prev == 1 {
        unsafe { drop(Box::from_raw(this)) };
    }
    prev - 1
}

unsafe extern "system" fn opt_get_additional_args(
    _this: *mut EnvOptions,
    out: *mut *mut u16,
) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    unsafe { *out = alloc_com_wstr(&format!("{BROWSER_ARGS}{MUTE}")) };
    S_OK
}

unsafe extern "system" fn opt_put_str(_this: *mut EnvOptions, _val: *const u16) -> HRESULT {
    S_OK
}

unsafe extern "system" fn opt_get_null_str(_this: *mut EnvOptions, out: *mut *mut u16) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    unsafe { *out = std::ptr::null_mut() };
    S_OK
}

unsafe extern "system" fn opt_get_target_ver(
    this: *mut EnvOptions,
    out: *mut *mut u16,
) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    unsafe { *out = alloc_com_wstr(&(*this).target_version) };
    S_OK
}

unsafe extern "system" fn opt_get_sso(_this: *mut EnvOptions, out: *mut BOOL) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    unsafe { *out = 0 };
    S_OK
}

unsafe extern "system" fn opt_put_sso(_this: *mut EnvOptions, _val: BOOL) -> HRESULT {
    S_OK
}

static ENV_OPTIONS_VTBL: EnvOptionsVtbl = EnvOptionsVtbl {
    qi: opt_qi,
    add_ref: opt_add_ref,
    release: opt_release,
    get_additional_args: opt_get_additional_args,
    put_additional_args: opt_put_str,
    get_language: opt_get_null_str,
    put_language: opt_put_str,
    get_target_ver: opt_get_target_ver,
    put_target_ver: opt_put_str,
    get_sso: opt_get_sso,
    put_sso: opt_put_sso,
};

impl EnvOptions {
    fn create(target_version: String) -> *mut c_void {
        Box::into_raw(Box::new(EnvOptions {
            vtable: &ENV_OPTIONS_VTBL,
            refs: AtomicU32::new(1),
            target_version,
        }))
        .cast()
    }
}

type CreateEnvInternalFn = unsafe extern "system" fn(
    check_running_instance: i32,
    runtime_type: i32,
    user_data_folder: *const u16,
    environment_options: *mut c_void,
    handler: *mut c_void,
) -> HRESULT;

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// The newest installed WebView2 runtime: its version and its DLL.
fn find_webview2_dll() -> Option<(String, PathBuf)> {
    let roots = ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(|root| PathBuf::from(root).join(r"Microsoft\EdgeWebView\Application"));
    roots
        .filter_map(|root| std::fs::read_dir(root).ok())
        .flat_map(|entries| entries.flatten())
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let version = version(&name)?;
            let dll = entry.path().join(r"EBWebView\x64\EmbeddedBrowserWebView.dll");
            dll.is_file().then_some((version, name, dll))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, name, dll)| (name, dll))
}

/// `131.0.2903.86` as its numbers.
fn version(name: &str) -> Option<Vec<u32>> {
    name.split('.').map(|part| part.parse().ok()).collect()
}

// --- Minimal COM vtable wrappers for WebView2 ---

#[inline]
unsafe fn com_slot(obj: *mut c_void, idx: usize) -> *const c_void {
    // SAFETY: `obj` is a valid COM interface pointer whose first field is its vtable*.
    let vtbl = unsafe { *(obj as *const *const *const c_void) };
    unsafe { *vtbl.add(idx) }
}

unsafe fn com_add_ref(obj: *mut c_void) {
    if !obj.is_null() {
        let f: unsafe extern "system" fn(*mut c_void) -> u32 =
            unsafe { std::mem::transmute(com_slot(obj, 1)) };
        unsafe { f(obj) };
    }
}

unsafe fn com_release(obj: *mut c_void) {
    if !obj.is_null() {
        let f: unsafe extern "system" fn(*mut c_void) -> u32 =
            unsafe { std::mem::transmute(com_slot(obj, 2)) };
        unsafe { f(obj) };
    }
}

unsafe fn com_qi(obj: *mut c_void, iid: &GUID) -> *mut c_void {
    let mut out = std::ptr::null_mut();
    let f: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT =
        unsafe { std::mem::transmute(com_slot(obj, 0)) };
    let hr = unsafe { f(obj, iid, &mut out) };
    if hr >= 0 { out } else { std::ptr::null_mut() }
}

/// Generic COM completion handler (`IUnknown` + `Invoke(HRESULT, *mut c_void)`).
#[repr(C)]
struct ComCallback {
    vtable: *const ComCallbackVtbl,
    refs: AtomicU32,
    tx: Option<mpsc::Sender<(HRESULT, *mut c_void)>>,
    text: Option<mpsc::Sender<String>>,
}

#[repr(C)]
struct ComCallbackVtbl {
    qi: unsafe extern "system" fn(*mut ComCallback, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut ComCallback) -> u32,
    release: unsafe extern "system" fn(*mut ComCallback) -> u32,
    invoke: unsafe extern "system" fn(*mut ComCallback, HRESULT, *mut c_void) -> HRESULT,
}

unsafe extern "system" fn cb_qi(
    this: *mut ComCallback,
    _iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if out.is_null() {
        return -2147467261; // E_POINTER
    }
    unsafe {
        (*this).refs.fetch_add(1, Ordering::Relaxed);
        *out = this.cast();
    }
    S_OK
}

unsafe extern "system" fn cb_add_ref(this: *mut ComCallback) -> u32 {
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn cb_release(this: *mut ComCallback) -> u32 {
    let prev = unsafe { (*this).refs.fetch_sub(1, Ordering::AcqRel) };
    if prev == 1 {
        // SAFETY: last COM ref; reclaim the Box allocated in `ComCallback::new`.
        unsafe { drop(Box::from_raw(this)) };
    }
    prev - 1
}

unsafe extern "system" fn cb_invoke(
    this: *mut ComCallback,
    hr: HRESULT,
    result_obj: *mut c_void,
) -> HRESULT {
    unsafe {
        // A script's result: a string of the browser's, its only for the call.
        if let Some(text) = (*this).text.take() {
            let mut units = Vec::new();
            let mut at = result_obj.cast_const().cast::<u16>();
            while hr >= 0 && !at.is_null() && *at != 0 {
                units.push(*at);
                at = at.add(1);
            }
            let _ = text.send(String::from_utf16_lossy(&units));
            return S_OK;
        }
        if !result_obj.is_null() {
            com_add_ref(result_obj);
        }
        if let Some(tx) = (*this).tx.take() {
            let _ = tx.send((hr, result_obj));
        }
    }
    S_OK
}

static CB_VTBL: ComCallbackVtbl = ComCallbackVtbl {
    qi: cb_qi,
    add_ref: cb_add_ref,
    release: cb_release,
    invoke: cb_invoke,
};

impl ComCallback {
    fn create() -> (*mut c_void, mpsc::Receiver<(HRESULT, *mut c_void)>) {
        let (tx, rx) = mpsc::channel();
        let boxed = Box::new(ComCallback {
            vtable: &CB_VTBL,
            refs: AtomicU32::new(1),
            tx: Some(tx),
            text: None,
        });
        (Box::into_raw(boxed).cast(), rx)
    }

    /// One for a script's result.
    fn create_text() -> (*mut c_void, mpsc::Receiver<String>) {
        let (tx, rx) = mpsc::channel();
        let boxed = Box::new(ComCallback { vtable: &CB_VTBL, refs: AtomicU32::new(1), tx: None, text: Some(tx) });
        (Box::into_raw(boxed).cast(), rx)
    }
}

/// Pumps Win32 messages on this STA thread until `rx` delivers a result or times out.
fn pump_until<T>(rx: &mpsc::Receiver<T>, timeout: Duration) -> Option<T> {
    let deadline = Instant::now() + timeout;
    let mut msg = MSG::default();
    while Instant::now() < deadline {
        if let Ok(val) = rx.try_recv() {
            return Some(val);
        }
        unsafe {
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    None
}

struct WebViewHandle {
    controller: *mut c_void,
    webview: *mut c_void,
    /// The picture's pixels to one of the page's.
    zoom: f64,
}

impl WebViewHandle {
    unsafe fn navigate(&self, url: &str) {
        let w = wide(url);
        // ICoreWebView2::Navigate = vtable slot 5
        let f: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT =
            unsafe { std::mem::transmute(com_slot(self.webview, 5)) };
        let _ = unsafe { f(self.webview, w.as_ptr()) };
    }

    unsafe fn add_script_on_document_created(&self, js: &str) {
        let w = wide(js);
        // ICoreWebView2::AddScriptToExecuteOnDocumentCreated = vtable slot 27
        let f: unsafe extern "system" fn(*mut c_void, *const u16, *mut c_void) -> HRESULT =
            unsafe { std::mem::transmute(com_slot(self.webview, 27)) };
        let _ = unsafe { f(self.webview, w.as_ptr(), std::ptr::null_mut()) };
    }

    unsafe fn execute_script(&self, js: &str) {
        let w = wide(js);
        // ICoreWebView2::ExecuteScript = vtable slot 29
        let f: unsafe extern "system" fn(*mut c_void, *const u16, *mut c_void) -> HRESULT =
            unsafe { std::mem::transmute(com_slot(self.webview, 29)) };
        let _ = unsafe { f(self.webview, w.as_ptr(), std::ptr::null_mut()) };
    }

    /// A script's value, as JSON (`None`: not within `timeout`).
    unsafe fn evaluate(&self, js: &str, timeout: Duration) -> Option<String> {
        let w = wide(js);
        let (callback, result) = ComCallback::create_text();
        // SAFETY: the live page; ExecuteScript (slot 29) holds its own
        // reference of the callback.
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *const u16, *mut c_void) -> HRESULT =
                std::mem::transmute(com_slot(self.webview, 29));
            let _ = f(self.webview, w.as_ptr(), callback);
            com_release(callback);
        }
        pump_until(&result, timeout)
    }

    unsafe fn call_cdp(&self, method: &str, params_json: &str) {
        let m = wide(method);
        let p = wide(params_json);
        // ICoreWebView2::CallDevToolsProtocolMethod = vtable slot 36
        let f: unsafe extern "system" fn(*mut c_void, *const u16, *const u16, *mut c_void) -> HRESULT =
            unsafe { std::mem::transmute(com_slot(self.webview, 36)) };
        let _ = unsafe { f(self.webview, m.as_ptr(), p.as_ptr(), std::ptr::null_mut()) };
    }

    unsafe fn can_go_back(&self) -> bool {
        // ICoreWebView2::get_CanGoBack = vtable slot 38
        let f: unsafe extern "system" fn(*mut c_void, *mut BOOL) -> HRESULT =
            unsafe { std::mem::transmute(com_slot(self.webview, 38)) };
        let mut can: BOOL = 0;
        let hr = unsafe { f(self.webview, &mut can) };
        hr >= 0 && can != 0
    }

    unsafe fn go_back(&self) {
        // ICoreWebView2::GoBack = vtable slot 40
        let f: unsafe extern "system" fn(*mut c_void) -> HRESULT =
            unsafe { std::mem::transmute(com_slot(self.webview, 40)) };
        let _ = unsafe { f(self.webview) };
    }

    unsafe fn set_user_agent(&self, agent: &str) {
        // ICoreWebView2::get_Settings = vtable slot 3
        let get_settings: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT =
            unsafe { std::mem::transmute(com_slot(self.webview, 3)) };
        let mut settings = std::ptr::null_mut();
        if unsafe { get_settings(self.webview, &mut settings) } >= 0 && !settings.is_null() {
            let settings2 = unsafe { com_qi(settings, &IID_ICOREWEBVIEW2_SETTINGS2) };
            if !settings2.is_null() {
                let ua = wide(agent);
                // ICoreWebView2Settings2::put_UserAgent = vtable slot 22
                let put_ua: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT =
                    unsafe { std::mem::transmute(com_slot(settings2, 22)) };
                let _ = unsafe { put_ua(settings2, ua.as_ptr()) };
                unsafe { com_release(settings2) };
            }
            unsafe { com_release(settings) };
        }
    }

}

impl Drop for WebViewHandle {
    fn drop(&mut self) {
        // ICoreWebView2Controller::Close = vtable slot 24
        let close_fn: unsafe extern "system" fn(*mut c_void) -> HRESULT =
            unsafe { std::mem::transmute(com_slot(self.controller, 24)) };
        let _ = unsafe { close_fn(self.controller) };
        unsafe {
            com_release(self.webview);
            com_release(self.controller);
        }
    }
}

struct CaptureSurface {
    dc: HDC,
    bmp: HBITMAP,
    bits: *mut u8,
    width: i32,
    height: i32,
}

impl CaptureSurface {
    fn new(width: i32, height: i32) -> Option<Self> {
        // SAFETY: standard GDI offscreen top-down 32bpp DIBSection creation.
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            if dc.is_null() {
                return None;
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height, // negative height = top-down BGRA
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(
                dc,
                &bmi,
                DIB_RGB_COLORS,
                &mut bits,
                std::ptr::null_mut(),
                0,
            );
            if bmp.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            SelectObject(dc, bmp);
            Some(Self {
                dc,
                bmp,
                bits: bits.cast::<u8>(),
                width,
                height,
            })
        }
    }

    fn capture(&self, hwnd: HWND) -> bool {
        // SAFETY: `self.dc` holds our `VIEW_W x VIEW_H` DIBSection; `hwnd` is alive.
        let ok = unsafe { PrintWindow(hwnd, self.dc, PW_RENDERFULLCONTENT) };
        if ok != 0 {
            let len = (self.width as usize) * (self.height as usize) * 4;
            // SAFETY: `self.bits` points to `len` bytes of top-down BGRA pixels.
            let slice = unsafe { std::slice::from_raw_parts(self.bits, len) };
            phone_screen::submit_frame(self.width as usize, self.height as usize, slice);
            true
        } else {
            false
        }
    }
}

impl Drop for CaptureSurface {
    fn drop(&mut self) {
        // SAFETY: releasing GDI handles owned by this struct.
        unsafe {
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
    }
}

unsafe extern "system" fn host_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn create_host_window() -> Option<HWND> {
    let class_name = wide("LarpPhonePage");
    let title = wide("Phone page");
    // SAFETY: creating an invisible (alpha=1), click-through, non-activating
    // popup window so Chromium's compositor stays active without stealing focus.
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(host_wndproc),
            hInstance: hinst,
            lpszClassName: class_name.as_ptr(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_VISIBLE,
            0,
            0,
            VIEW_W,
            VIEW_H,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return None;
        }
        // Alpha = 1/255: invisible to user, yet visible to DWM so PrintWindow
        // captures crisp full-opacity WebView2 frames at 30+ FPS!
        SetLayeredWindowAttributes(hwnd, 0, 1, LWA_ALPHA);
        SetWindowPos(
            hwnd,
            HWND_BOTTOM,
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        );
        Some(hwnd)
    }
}

/// A computer's page on the phone is made this much smaller.
const COMPUTER_ZOOM: f64 = 0.65;

/// The browser a site is told: a phone's. TikTok shows a phone two videos and
/// then its app's advertisement; a computer (Edge's own) all of them.
fn user_agent(url: &str) -> Option<&'static str> {
    (!url.contains("tiktok.com")).then_some(MOBILE_USER_AGENT)
}

unsafe fn init_webview2(hwnd: HWND, start_url: &str) -> Option<WebViewHandle> {
    let (runtime_ver, dll_path) = find_webview2_dll()?;
    tracing::info!(version = %runtime_ver, path = %dll_path.display(), "phone: loading Edge WebView2 runtime");
    let dll_w = wide(&dll_path.to_string_lossy());
    let hmod = unsafe { LoadLibraryW(dll_w.as_ptr()) };
    if hmod.is_null() {
        tracing::warn!("phone: LoadLibraryW failed for EmbeddedBrowserWebView.dll");
        return None;
    }
    let proc = unsafe {
        GetProcAddress(
            hmod,
            c"CreateWebViewEnvironmentWithOptionsInternal".as_ptr().cast(),
        )
    }?;
    let create_env: CreateEnvInternalFn = unsafe { std::mem::transmute(proc) };

    // The pages' cookies and cache, in the Windows user's own folder: never in
    // the game's, which people pack and pass on.
    let folder = if cfg!(test) { "phone-browser-test" } else { "phone-browser" };
    let user_data = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from).join("SAS-larp").join(folder);
    let _ = std::fs::create_dir_all(&user_data);
    let user_data_w = wide(&user_data.to_string_lossy());

    let (env_cb, env_rx) = ComCallback::create();
    let env_opts = EnvOptions::create(runtime_ver);
    let hr = unsafe {
        create_env(
            1, // checkRunningInstance = TRUE
            0, // Evergreen WebView2 Runtime
            user_data_w.as_ptr(),
            env_opts,
            env_cb,
        )
    };
    unsafe { com_release(env_opts) };
    unsafe { com_release(env_cb) };
    if hr < 0 {
        tracing::warn!(hr = format_args!("{hr:#x}"), "phone: CreateWebViewEnvironment failed");
        return None;
    }
    let (env_hr, env_ptr) = pump_until(&env_rx, Duration::from_secs(15))?;
    if env_hr < 0 || env_ptr.is_null() {
        tracing::warn!(
            hr = format_args!("{env_hr:#x}"),
            "phone: WebView2 environment callback failed"
        );
        return None;
    }

    // ICoreWebView2Environment::CreateCoreWebView2Controller = vtable slot 3
    let create_ctrl: unsafe extern "system" fn(*mut c_void, HWND, *mut c_void) -> HRESULT =
        unsafe { std::mem::transmute(com_slot(env_ptr, 3)) };
    let (ctrl_cb, ctrl_rx) = ComCallback::create();
    let hr = unsafe { create_ctrl(env_ptr, hwnd, ctrl_cb) };
    unsafe { com_release(ctrl_cb) };
    unsafe { com_release(env_ptr) };
    if hr < 0 {
        tracing::warn!(hr = format_args!("{hr:#x}"), "phone: CreateCoreWebView2Controller failed");
        return None;
    }
    let (ctrl_hr, ctrl_ptr) = pump_until(&ctrl_rx, Duration::from_secs(15))?;
    if ctrl_hr < 0 || ctrl_ptr.is_null() {
        tracing::warn!(
            hr = format_args!("{ctrl_hr:#x}"),
            "phone: WebView2 controller callback failed"
        );
        return None;
    }

    // Set controller bounds & visibility.
    // Note: on Windows x64 ABI, 16-byte `RECT` by value is passed by pointer in RDX.
    let bounds = RECT {
        left: 0,
        top: 0,
        right: VIEW_W,
        bottom: VIEW_H,
    };
    // ICoreWebView2Controller::put_Bounds = vtable slot 6
    let put_bounds: unsafe extern "system" fn(*mut c_void, *const RECT) -> HRESULT =
        unsafe { std::mem::transmute(com_slot(ctrl_ptr, 6)) };
    let _ = unsafe { put_bounds(ctrl_ptr, &bounds) };

    // ICoreWebView2Controller::put_IsVisible = vtable slot 4
    let put_visible: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT =
        unsafe { std::mem::transmute(com_slot(ctrl_ptr, 4)) };
    let _ = unsafe { put_visible(ctrl_ptr, 1) };

    let zoom = if user_agent(start_url).is_none() { COMPUTER_ZOOM } else { 1.0 };
    if zoom != 1.0 {
        // ICoreWebView2Controller::put_ZoomFactor = vtable slot 8
        let put_zoom: unsafe extern "system" fn(*mut c_void, f64) -> HRESULT =
            unsafe { std::mem::transmute(com_slot(ctrl_ptr, 8)) };
        let _ = unsafe { put_zoom(ctrl_ptr, zoom) };
    }

    // ICoreWebView2Controller::get_CoreWebView2 = vtable slot 25
    let get_wv: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT =
        unsafe { std::mem::transmute(com_slot(ctrl_ptr, 25)) };
    let mut wv_ptr = std::ptr::null_mut();
    let hr = unsafe { get_wv(ctrl_ptr, &mut wv_ptr) };
    if hr < 0 || wv_ptr.is_null() {
        tracing::warn!(hr = format_args!("{hr:#x}"), "phone: get_CoreWebView2 failed");
        unsafe { com_release(ctrl_ptr) };
        return None;
    }

    let handle = WebViewHandle {
        controller: ctrl_ptr,
        webview: wv_ptr,
        zoom,
    };
    unsafe {
        if let Some(agent) = user_agent(start_url) {
            handle.set_user_agent(agent);
        }
        handle.add_script_on_document_created(ANTI_PAUSE_SCRIPT);
        handle.call_cdp("Emulation.setFocusEmulationEnabled", r#"{"enabled":true}"#);
        handle.call_cdp("Page.setWebLifecycleState", r#"{"state":"active"}"#);
        handle.navigate(start_url);
    }
    tracing::info!(url = start_url, "phone: Edge WebView2 ready!");
    Some(handle)
}

fn dispatch_input(wv: &WebViewHandle, input: PhoneInput, left_held: &mut bool) {
    let (x, y) = phone_screen::cursor();
    let at = |part: f32, size: i32| (f64::from(part) * f64::from(size) / wv.zoom) as i32;
    let (x, y) = (at(x, VIEW_W), at(y, VIEW_H));
    // SAFETY: the live page, on its own thread.
    let mouse = |json: String| unsafe { wv.call_cdp("Input.dispatchMouseEvent", &json) };
    // SAFETY: as above.
    let key = |json: &str| unsafe { wv.call_cdp("Input.dispatchKeyEvent", json) };
    match input {
        PhoneInput::Move => {
            let buttons = u8::from(*left_held);
            mouse(format!(r#"{{"type":"mouseMoved","x":{x},"y":{y},"buttons":{buttons}}}"#));
        }
        PhoneInput::Click(down) => {
            *left_held = down;
            let (kind, buttons) = if down { ("mousePressed", 1) } else { ("mouseReleased", 0) };
            mouse(format!(
                r#"{{"type":"{kind}","x":{x},"y":{y},"button":"left","buttons":{buttons},"clickCount":1}}"#
            ));
        }
        // (The protocol's wheel goes down with positive numbers.)
        PhoneInput::Scroll(up) => {
            mouse(format!(r#"{{"type":"mouseWheel","x":{x},"y":{y},"deltaX":0,"deltaY":{}}}"#, -up));
        }
        PhoneInput::Key { vk, down, modifiers } => {
            key(&key_json(vk, down, modifiers));
            // A field's form is sent by the character, not the key.
            if vk == 0x0D && down {
                key(&char_json('\r'));
            }
        }
        PhoneInput::Char(c) => key(&char_json(c)),
        PhoneInput::Back => {
            // SAFETY: the live page, on its own thread.
            unsafe {
                if wv.can_go_back() {
                    wv.go_back();
                } else {
                    phone_screen::close();
                }
            }
        }
        PhoneInput::BackKey { vk, modifiers, repeat } => {
            // SAFETY: as above.
            let writing = unsafe { wv.evaluate(WRITING_SCRIPT, Duration::from_millis(250)) };
            if writing.as_deref() == Some("true") {
                key(&key_json(vk, true, modifiers));
                key(&key_json(vk, false, modifiers));
            } else if !repeat {
                dispatch_input(wv, PhoneInput::Back, left_held);
            }
        }
        // SAFETY: as above.
        PhoneInput::Search => unsafe { wv.execute_script(SEARCH_SCRIPT) },
        // SAFETY: as above.
        PhoneInput::PlayPause => unsafe { wv.execute_script(PLAY_PAUSE_SCRIPT) },
    }
}

/// Whether a field with text in it has the keys (an empty one has nothing to
/// erase, and back leaves it).
const WRITING_SCRIPT: &str = r#"(function(){
  var e = document.activeElement;
  while (e && e.shadowRoot && e.shadowRoot.activeElement) e = e.shadowRoot.activeElement;
  if (!e) return false;
  if (e.isContentEditable) return !!(e.textContent || '').length;
  var tag = e.tagName;
  if (tag !== 'INPUT' && tag !== 'TEXTAREA') return false;
  return !/^(button|checkbox|radio|submit|reset|range|file|image|color)$/i.test(e.type || '') && !!e.value;
})()"#;

const SEARCH_SCRIPT: &str = r#"(function(){
                        const ddg = document.querySelector('#searchbox_input, #search_form_input_homepage, input[name="q"]');
                        if (ddg) { ddg.focus(); ddg.click(); return; }
                        const btn = document.querySelector('button[aria-label*="Search"], .icon-button.topbar-menu-button-avatar-button, ytm-searchbox button');
                        if (btn) btn.click();
                        setTimeout(() => {
                            const inp = document.querySelector('input[type="search"], input[name="search_query"]');
                            if (inp) { inp.focus(); inp.click(); }
                        }, 150);
                    })();"#;

const PLAY_PAUSE_SCRIPT: &str = r#"(function(){
                        const vids = Array.from(document.querySelectorAll('video'));
                        const cy = window.innerHeight * 0.5;
                        vids.sort((a, b) => {
                            const ra = a.getBoundingClientRect(), rb = b.getBoundingClientRect();
                            return Math.abs((ra.top + ra.bottom) * 0.5 - cy) - Math.abs((rb.top + rb.bottom) * 0.5 - cy);
                        });
                        const v = vids[0];
                        if (v) {
                            if (v.paused) { v.play(); } else { v.pause(); }
                        }
                    })();"#;

/// A key going down or up, as the DevTools protocol takes it; Ctrl with A, C,
/// V, X or Z is the edit it stands for.
fn key_json(vk: u16, down: bool, modifiers: u8) -> String {
    const CTRL: u8 = 2;
    let kind = if down { "rawKeyDown" } else { "keyUp" };
    let name = match vk {
        0x08 => "Backspace",
        0x09 => "Tab",
        0x0D => "Enter",
        0x20 => " ",
        0x21 => "PageUp",
        0x22 => "PageDown",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "ArrowLeft",
        0x26 => "ArrowUp",
        0x27 => "ArrowRight",
        0x28 => "ArrowDown",
        0x2E => "Delete",
        _ => "",
    };
    let name = if name.is_empty() { String::new() } else { format!(r#","key":"{name}""#) };
    let edit = match vk {
        _ if modifiers != CTRL || !down => "",
        0x41 => r#","commands":["selectAll"]"#,
        0x43 => r#","commands":["copy"]"#,
        0x56 => r#","commands":["paste"]"#,
        0x58 => r#","commands":["cut"]"#,
        0x5A => r#","commands":["undo"]"#,
        _ => "",
    };
    format!(r#"{{"type":"{kind}","windowsVirtualKeyCode":{vk},"modifiers":{modifiers}{name}{edit}}}"#)
}

/// A typed character, whatever its script (JSON's own escapes, UTF-16).
fn char_json(c: char) -> String {
    let text: String = c.encode_utf16(&mut [0; 2]).iter().map(|unit| format!("\\u{unit:04x}")).collect();
    format!(r#"{{"type":"char","text":"{text}"}}"#)
}

/// An app's page, once opened.
struct Page {
    window: HWND,
    view: WebViewHandle,
}

impl Page {
    fn open(url: &str) -> Option<Page> {
        let window = create_host_window()?;
        // SAFETY: our own window, on the thread that has it.
        unsafe {
            match init_webview2(window, url) {
                Some(view) => Some(Page { window, view }),
                None => {
                    DestroyWindow(window);
                    None
                }
            }
        }
    }
}

/// The apps with a page.
const APPS: usize = PhoneApp::TikTok as usize;

/// The pages' thread: made when an app is first opened, then for good.
pub(super) fn run() {
    // SAFETY: COM for this thread alone.
    let com = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
    let surface = CaptureSurface::new(VIEW_W, VIEW_H);
    let (true, Some(surface)) = (com >= 0, surface) else {
        tracing::warn!(hr = format_args!("{com:#x}"), "phone: no pages (COM or the capture's memory)");
        phone_screen::close();
        return;
    };
    let mut pages: [Option<Page>; APPS] = [const { None }; APPS];
    let mut shown = PhoneApp::None;
    let mut left_held = false;
    let mut captured = Instant::now();
    let mut asked = Instant::now();
    // The phone was seen up since the app was opened.
    let mut phone_up = false;
    let mut msg = MSG::default();
    loop {
        // SAFETY: this thread's messages.
        unsafe {
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let app = phone_screen::active();
        if app != shown {
            if let Some(page) = page(&mut pages, shown) {
                // SAFETY: the live page, on its own thread.
                unsafe {
                    page.view.execute_script(
                        "window.__ytAppClosed = true; document.querySelectorAll('video,audio').forEach(v => v.pause());",
                    );
                }
            }
            shown = app;
            left_held = false;
            phone_up = false;
            let url = match app {
                PhoneApp::None => continue,
                PhoneApp::YouTube => YOUTUBE_URL,
                PhoneApp::DuckDuckGo => DUCKDUCKGO_URL,
                PhoneApp::TikTok => TIKTOK_URL,
            };
            let place = &mut pages[app as usize - 1];
            if place.is_none() {
                *place = Page::open(url);
            }
            let Some(page) = place else {
                tracing::warn!("phone: no page; is the Microsoft Edge WebView2 runtime installed?");
                phone_screen::close();
                continue;
            };
            // SAFETY: the live page, on its own thread.
            unsafe {
                page.view.call_cdp("Emulation.setFocusEmulationEnabled", r#"{"enabled":true}"#);
                page.view.call_cdp("Page.setWebLifecycleState", r#"{"state":"active"}"#);
                page.view.execute_script("window.__ytAppClosed = false;");
            }
        }
        let Some(page) = page(&mut pages, shown) else {
            std::thread::sleep(Duration::from_millis(25));
            continue;
        };
        // The phone put away closes its app.
        if asked.elapsed() >= Duration::from_millis(100) {
            asked = Instant::now();
            let up = super::hooks::poll_phone_open();
            if phone_up && !up {
                phone_screen::close();
                continue;
            }
            phone_up |= up;
        }
        for input in phone_screen::take_inputs() {
            dispatch_input(&page.view, input, &mut left_held);
        }
        if captured.elapsed() >= Duration::from_millis(33) {
            captured = Instant::now();
            surface.capture(page.window);
        }
        std::thread::sleep(Duration::from_millis(8));
    }
}

fn page(pages: &mut [Option<Page>; APPS], app: PhoneApp) -> Option<&mut Page> {
    match app {
        PhoneApp::None => None,
        app => pages[app as usize - 1].as_mut(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_json() {
        assert_eq!(char_json('a'), r#"{"type":"char","text":"\u0061"}"#);
        assert_eq!(char_json('"'), r#"{"type":"char","text":"\u0022"}"#);
        assert_eq!(char_json('\u{131}'), r#"{"type":"char","text":"\u0131"}"#);
        assert_eq!(char_json('\r'), r#"{"type":"char","text":"\u000d"}"#);
        assert_eq!(
            key_json(0x0D, true, 0),
            r#"{"type":"rawKeyDown","windowsVirtualKeyCode":13,"modifiers":0,"key":"Enter"}"#
        );
        assert_eq!(
            key_json(0x56, true, 2),
            r#"{"type":"rawKeyDown","windowsVirtualKeyCode":86,"modifiers":2,"commands":["paste"]}"#
        );
        // AltGr is Ctrl and Alt: no edit.
        assert!(!key_json(0x56, true, 3).contains("commands"));
    }

    #[test]
    fn versions_by_number() {
        assert!(version("131.0.2903.86") > version("99.0.1150.55"));
        assert_eq!(version("SetupMetrics"), None);
    }

    fn pump(time: Duration) {
        let mut msg = MSG::default();
        let until = Instant::now() + time;
        while Instant::now() < until {
            // SAFETY: this thread's messages.
            unsafe {
                while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The page's pixels, BGRA.
    fn picture(surface: &CaptureSurface, page: &Page) -> Vec<[u8; 4]> {
        assert!(surface.capture(page.window), "PrintWindow failed");
        // SAFETY: the surface's own memory, whole.
        unsafe { std::slice::from_raw_parts(surface.bits.cast::<[u8; 4]>(), (VIEW_W * VIEW_H) as usize) }.to_vec()
    }

    /// A page of our own: what is typed and sent by Enter colours it.
    #[test]
    #[ignore = "starts Edge WebView2"]
    fn a_page_takes_clicks_and_typing() {
        // SAFETY: COM for this thread.
        assert!(unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) } >= 0);
        let surface = CaptureSurface::new(VIEW_W, VIEW_H).expect("surface");
        let page = Page::open(
            "data:text/html;charset=utf-8,<body style='margin:0;background:red'>\
             <form onsubmit=\"document.body.style.background=i.value=='\u{131}\u{15f} a'?'lime':'blue';return false\">\
             <input id=i style='position:absolute;left:116px;top:334px;width:200px;height:100px'></form>",
        )
        .expect("page");
        pump(Duration::from_secs(2));
        let corner = |p: &[[u8; 4]]| [p[0][0], p[0][1], p[0][2]];
        assert_eq!(corner(&picture(&surface, &page)), [0, 0, 255], "red before");
        let mut held = false;
        // The cursor starts in the middle, on the field.
        let mut inputs = vec![PhoneInput::Move, PhoneInput::Click(true), PhoneInput::Click(false)];
        inputs.extend(['\u{131}', '\u{15f}', ' ', 'x'].map(PhoneInput::Char));
        // The back key erases what is written.
        inputs.push(PhoneInput::BackKey { vk: 0x08, modifiers: 0, repeat: false });
        for vk in [0x41, 0x0D] {
            inputs.push(PhoneInput::Key { vk, down: true, modifiers: 0 });
            if vk == 0x41 {
                inputs.push(PhoneInput::Char('a'));
            }
            inputs.push(PhoneInput::Key { vk, down: false, modifiers: 0 });
        }
        for input in inputs {
            dispatch_input(&page.view, input, &mut held);
            pump(Duration::from_millis(60));
        }
        pump(Duration::from_millis(500));
        assert_eq!(corner(&picture(&surface, &page)), [0, 255, 0], "lime after");
        // With nothing written in, it goes back: from a second place to the first.
        // SAFETY: the live page.
        let said = |js: &str| unsafe { page.view.evaluate(js, Duration::from_secs(2)) }.unwrap_or_default();
        said("document.activeElement.blur(); history.pushState(2, '')");
        pump(Duration::from_millis(500));
        assert_eq!(said("history.state"), "2");
        for (repeat, place) in [(true, "2"), (false, "null")] {
            dispatch_input(&page.view, PhoneInput::BackKey { vk: 0x08, modifiers: 0, repeat }, &mut held);
            pump(Duration::from_millis(700));
            assert_eq!(said("history.state"), place, "held on: {repeat}");
        }
    }

    fn save(name: &str, pixels: &[[u8; 4]]) {
        if let Some(folder) = std::env::var_os("PHONE_PICTURES") {
            let mut ppm = format!("P6 {VIEW_W} {VIEW_H} 255\n").into_bytes();
            ppm.extend(pixels.iter().flat_map(|p| [p[2], p[1], p[0]]));
            std::fs::write(PathBuf::from(folder).join(format!("{name}.ppm")), ppm).expect("picture");
        }
    }

    /// What the page says of itself, for looking into it: `PHONE_URL`, a notch
    /// of the wheel down each time, `PHONE_JS` evaluated after each.
    #[test]
    #[ignore = "starts Edge WebView2 and opens PHONE_URL"]
    fn a_page_is_scrolled() {
        // SAFETY: COM for this thread.
        assert!(unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) } >= 0);
        let surface = CaptureSurface::new(VIEW_W, VIEW_H).expect("surface");
        let url = std::env::var("PHONE_URL").expect("PHONE_URL");
        let js = std::env::var("PHONE_JS").unwrap_or_else(|_| "location.href".to_owned());
        let page = Page::open(&url).expect("page");
        pump(Duration::from_secs(9));
        // Scripts run first, a line each (a window to close).
        for js in std::env::var("PHONE_FIRST").unwrap_or_default().lines() {
            // SAFETY: the live page.
            println!("first: {:?}", unsafe { page.view.evaluate(js, Duration::from_secs(3)) });
            pump(Duration::from_secs(2));
        }
        let mut held = false;
        // Then clicks ("x y, x y", of the picture's 432 x 768), the cursor back in the middle after.
        let clicks = std::env::var("PHONE_CLICKS").unwrap_or_default();
        let clicks = clicks.split(',').filter_map(|c| {
            let (x, y) = c.trim().split_once(' ')?;
            Some((x.parse::<f32>().ok()? / VIEW_W as f32, y.parse::<f32>().ok()? / VIEW_H as f32))
        });
        for (x, y) in clicks {
            phone_screen::move_cursor(x - 0.5, y - 0.5);
            for input in [PhoneInput::Move, PhoneInput::Click(true), PhoneInput::Click(false)] {
                dispatch_input(&page.view, input, &mut held);
                pump(Duration::from_millis(80));
            }
            phone_screen::move_cursor(0.5 - x, 0.5 - y);
            pump(Duration::from_millis(2500));
        }
        for step in 0..6 {
            // SAFETY: the live page.
            let said = unsafe { page.view.evaluate(&js, Duration::from_secs(3)) };
            println!("{step}: {}", said.as_deref().unwrap_or("-"));
            save(&format!("step{step}"), &picture(&surface, &page));
            dispatch_input(&page.view, PhoneInput::Scroll(if step < 4 { -120 } else { 120 }), &mut held);
            pump(Duration::from_secs(3));
        }
    }

    #[test]
    #[ignore = "starts Edge WebView2 and opens the apps' sites"]
    fn the_apps_pages_are_shown() {
        // SAFETY: COM for this thread.
        assert!(unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) } >= 0);
        let surface = CaptureSurface::new(VIEW_W, VIEW_H).expect("surface");
        for (name, url) in [("youtube", YOUTUBE_URL), ("duckduckgo", DUCKDUCKGO_URL), ("tiktok", TIKTOK_URL)] {
            let page = Page::open(url).expect("page");
            pump(Duration::from_secs(6));
            let pixels = picture(&surface, &page);
            let colours = pixels.iter().step_by(7).collect::<std::collections::HashSet<_>>().len();
            save(name, &pixels);
            assert!(colours > 10, "{name}: {colours} colours");
        }
    }
}
