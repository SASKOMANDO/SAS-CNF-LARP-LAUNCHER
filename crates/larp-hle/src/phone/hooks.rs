//! The title's side of the phone's web apps (build 1.0.2.1).
//!
//! The tiles of [`TILES`] are added to the phone's home screen: its list says
//! it has that many more items than it has, and gives copies of one of its own
//! tiles with our app, name and icon for them. Launching one opens our app
//! instead of a script's, and while it is open the phone's events stay with
//! us. The name under the tiles and the icons (textures made by the title
//! itself) come from here too.

use std::borrow::Cow;
use std::ffi::{CStr, c_void};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use larp_gpu::phone_screen::{self, PhoneApp};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_GUARD,
    PAGE_NOACCESS, PAGE_READONLY, PAGE_READWRITE, VirtualQuery,
};

use super::{detour, icon};

/// The build these addresses are of (the executable's hash).
pub(super) const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

// Verified RVAs (base 0x140000000):
const RVA_POST_UI_EVENT: usize = 0x1b9_6760; // FUN_141b96760
const RVA_ENUM_MANAGED_COLL: usize = 0x154_2330; // FUN_141542330 (EnumerateManagedCollection)
const RVA_MANAGED_GET_COUNT: usize = 0x100_c980; // FUN_14100c980 (ManagedUI::GetCount)
const RVA_MANAGED_LIST_GET_ITEM: usize = 0x572_8d80; // FUN_145728d80 (ManagedIList::GetItemAt)
const RVA_RESOLVE_UI_TEXT: usize = 0x0b8_53b0; // FUN_140b853b0 (UIText::ResolveLocalizedText)
const RVA_COPY_MANAGED_PROP: usize = 0x22e_80f0; // FUN_1422e80f0 (ManagedUI::CopyPropToUi)
const RVA_UI_IMAGE_GET_STATE: usize = 0x13b_8880; // FUN_1413b8880 (UIImage::GetLoadState)
const RVA_UI_IMAGE_APPLY_TEX: usize = 0x22c_abb0; // FUN_1422cabb0 (UIImage::ApplyTexture)
const RVA_UI_SYNC_TRANSFORM: usize = 0x059_3c00; // FUN_140593c00 (UIObject::SyncTransform)
const RVA_UI_GET_PARENT_ORIGIN: usize = 0x059_3e40; // FUN_140593e40 (UIObject::GetParentOrigin)
const RVA_APPLY_SF_TILED_TEX: usize = 0x231_7320; // FUN_142317320 (Scaleform::SetTiledTexture)
const RVA_UI_IMAGE_CLEAR_PENDING: usize = 0x10d_a5f0; // FUN_1410da5f0 (UIImage::ClearPending)
const RVA_LOAD_TILED_TEXTURE: usize = 0x403_7a10; // FUN_144037a10 (Scaleform::LoadTiledTexture)
const RVA_CREATE_GFX_IMAGE: usize = 0x403_6f20; // FUN_144036f20 (Scaleform::CreateGfxImage)
const RVA_INIT_TEXTURE_DESC: usize = 0x501_f4a0; // vic_InitTextureDesc
const RVA_CREATE_TEXTURE_RESOURCE: usize = 0x520_4e60; // vic_CreateTextureResource thunk
const RVA_GET_MANAGED_OBJ: usize = 0x100_b6d0; // FUN_14100b6d0(wrapper*) -> *mut ManagedObject
const RVA_GET_UI_APP_STATE: usize = 0x06a_ffb0; // FUN_1406affb0(entries, count, out_state, hash)
const RVA_GLOBAL_UI_APP_MGR: usize = 0x9e2_4e10; // DAT_149e24e10 (*mut fwuiAppManager)

// Verified exact prologues (zero RIP-relative instructions):
const PROLOGUE_POST_UI_EVENT: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x78,
    0x01, 0x00, 0x00,
];
const PROLOGUE_ENUM_MANAGED_COLL: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x28,
    0x01, 0x00, 0x00,
];
const PROLOGUE_MANAGED_GET_COUNT: [u8; 17] = [
    0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x8D, 0x99, 0x18, 0xFF, 0xFF, 0xFF, 0x48, 0x89,
    0xCE,
];
const PROLOGUE_MANAGED_LIST_GET_ITEM: [u8; 18] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xC8, 0x00, 0x00, 0x00, 0x4C,
    0x8B, 0x32,
];
const PROLOGUE_RESOLVE_UI_TEXT: [u8; 16] = [
    0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x8B, 0xB9, 0x90, 0x01, 0x00, 0x00, 0x41, 0x89, 0xD0,
];
const PROLOGUE_COPY_MANAGED_PROP: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x88,
    0x00, 0x00, 0x00,
];
const PROLOGUE_UI_IMAGE_GET_STATE: [u8; 17] = [
    0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x89, 0xCE, 0x48, 0x8D, 0xB9, 0x70, 0x01, 0x00,
    0x00,
];
const PROLOGUE_UI_IMAGE_APPLY_TEX: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x48,
];
const PROLOGUE_LOAD_TILED_TEXTURE: [u8; 15] = [
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x58, 0x48, 0x89, 0xCF, 0x4C, 0x89, 0xC1,
];

/// Standard RAGE JOAAT hash (lowercase).
pub(super) const fn joaat_lower(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        let mut b = bytes[i];
        if b >= b'A' && b <= b'Z' {
            b += 32;
        }
        h = h.wrapping_add(b as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h = h.wrapping_add(h << 15);
    h
}

/// Case-sensitive JOAAT hash (used by some RAGE parStructure / DataBinding names).
pub(super) const fn joaat_case(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        h = h.wrapping_add(bytes[i] as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h = h.wrapping_add(h << 15);
    h
}

const CHANNEL_CELLPHONE: u32 = joaat_lower(b"CELLPHONE"); // 0xc44a10d7
const APP_STATE_CLOSED: u32 = 0x4aa6_7983; // Verified in FUN_1423bf890
const HASH_LAUNCH_LOWER: u32 = joaat_lower(b"LaunchFocusedApp");
const HASH_LAUNCH_CASE: u32 = joaat_case(b"LaunchFocusedApp");
const HASH_EXIT_LOWER: u32 = joaat_lower(b"EXIT");
const HASH_EXIT_CASE: u32 = joaat_case(b"EXIT");
const HASH_TEMP_EXIT_LOWER: u32 = joaat_lower(b"TEMP_EXIT_SCREEN");
const HASH_TEMP_EXIT_CASE: u32 = joaat_case(b"TEMP_EXIT_SCREEN");

/// A tile of ours on the home screen.
struct Tile {
    /// What it opens ([`PhoneApp::None`]: nothing, it is only there).
    app: PhoneApp,
    /// Its `_cellphoneAppId`, and the hash of its label.
    id: u32,
    label: u32,
    /// Its `_appTiledTextureId`.
    texture: u64,
    name: &'static CStr,
    icon: fn() -> Cow<'static, [u8]>,
}

/// In the order they are added, after the title's own.
static TILES: [Tile; 4] = [
    Tile {
        app: PhoneApp::YouTube,
        id: joaat_lower(b"APP_YOUTUBE"),
        label: joaat_lower(b"CT_YOUTUBE"),
        texture: 0x5954_4943_4f4e_0001,
        name: c"YouTube",
        icon: || icon::generate_youtube_icon_rgba8().into_vec().into(),
    },
    Tile {
        app: PhoneApp::DuckDuckGo,
        id: joaat_lower(b"APP_DUCKDUCKGO"),
        label: joaat_lower(b"CT_DUCKDUCKGO"),
        texture: 0x4444_4749_434f_0001,
        name: c"DuckDuckGo",
        icon: || icon::generate_duckduckgo_icon_rgba8().into_vec().into(),
    },
    Tile {
        app: PhoneApp::TikTok,
        id: joaat_lower(b"APP_TIKTOK_SAS"),
        label: joaat_lower(b"CT_TIKTOK_SAS"),
        texture: 0x5454_4943_4f4e_0001,
        name: c"TikTok",
        icon: || icon::tiktok().into(),
    },
    Tile {
        app: PhoneApp::None,
        id: joaat_lower(b"APP_SAS_LAUNCHER"),
        label: joaat_lower(b"CT_SAS_LAUNCHER"),
        texture: 0x5341_5349_434f_0001,
        name: c"SAS",
        icon: || icon::SAS.into(),
    },
];

/// The focused tile of ours ([`FOCUSED_TILE`]).
fn focused_tile() -> Option<&'static Tile> {
    TILES.get(usize::from(FOCUSED_TILE.load(Ordering::Acquire)).checked_sub(1)?)
}

fn tile_of_texture(texture: u64) -> Option<usize> {
    TILES.iter().position(|t| t.texture == texture)
}

const H_HOME_APP_L: u32 = joaat_lower(b"UiHomeScreenApp");
const H_HOME_APP_C: u32 = joaat_case(b"UiHomeScreenApp");
const H_APP_LIST_L: u32 = joaat_lower(b"_homeScreenDynamicAppList");
const H_APP_LIST_C: u32 = joaat_case(b"_homeScreenDynamicAppList");
const H_FOCUSED_LABEL_L: u32 = joaat_lower(b"_appHomeScreenFocusedAppLabel");
const H_FOCUSED_LABEL_C: u32 = joaat_case(b"_appHomeScreenFocusedAppLabel");

#[inline]
fn is_hash(h: u32, lower: u32, case: u32) -> bool {
    h == lower || h == case
}

type PostUiEventFn = unsafe extern "system" fn(*mut c_void, u32, *const UiScriptEvent) -> u64;
type EnumManagedCollFn = unsafe extern "system" fn(u32, *mut c_void, *const ManagedDelegate) -> u64;
type ManagedGetCountFn = unsafe extern "system" fn(*mut c_void) -> u32;
type ManagedListGetItemFn = unsafe extern "system" fn(u32, *mut c_void, u32, *const ManagedDelegate);
type ResolveUiTextFn = unsafe extern "system" fn(*mut c_void, u32) -> *const i8;
type CopyManagedPropFn =
    unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void, u32) -> u64;
type UiImageGetStateFn = unsafe extern "system" fn(*mut c_void) -> u64;
type UiImageApplyTexFn =
    unsafe extern "system" fn(*mut c_void, *mut c_void, u64, u32, u64, u8);
type UiSyncTransformFn = unsafe extern "system" fn(*mut c_void, *mut c_void, u8);
type UiGetParentOriginFn = unsafe extern "system" fn(*mut c_void, *mut [f32; 2]);
type ApplySfTiledTexFn =
    unsafe extern "system" fn(*mut c_void, u64, *const [f32; 2], *const c_void, u8);
type UiImageClearPendingFn = unsafe extern "system" fn(*mut c_void);
type LoadTiledTextureFn =
    unsafe extern "system" fn(*mut c_void, *mut c_void, u64, *const [f32; 4]) -> *mut c_void;
type CreateGfxImageFn = unsafe extern "system" fn(
    *mut c_void,
    *mut c_void,
    u32,
    u32,
    u32,
    *mut c_void,
    *const [f32; 4],
) -> *mut c_void;
type InitTextureDescFn =
    unsafe extern "system" fn(*mut [u8; 16], u8, u16, u16, u8, u8, u8, u16, u8);
#[repr(C, align(16))]
struct TexInitData {
    src_linear_pixels: *const u8,
    _reserved: u64,
    gpu_mem: *mut c_void,
    gpu_mem_size: u64,
    pad0: u32,
    pad1: u8,
    pad2: [u8; 3],
}
type CreateTextureResourceFn = unsafe extern "system" fn(
    u64,
    *const [u8; 16],
    u32,
    u32,
    *const TexInitData,
    u32,
    u8,
    *const [u8; 16],
    *const u32,
    *mut c_void,
) -> *mut c_void;
type GetManagedObjFn = unsafe extern "system" fn(*mut c_void) -> *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct ManagedDelegate {
    ctx: *mut c_void,
    invoke: *const c_void,
    copy: *const c_void,
    dtor: *const c_void,
}
type GetUiAppStateFn = unsafe extern "system" fn(*const c_void, u16, *mut u32, u32);

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct UiScriptEvent {
    event_type: u32,
    int_param: i32,
    hash_param: u32,
    _pad0: u32,
    container_handle: u32,
    _pad1: u32,
}

struct TitleFns {
    base: usize,
    orig_post_event: PostUiEventFn,
    orig_enum_managed: EnumManagedCollFn,
    orig_managed_get_count: ManagedGetCountFn,
    orig_managed_list_get_item: ManagedListGetItemFn,
    orig_resolve_ui_text: ResolveUiTextFn,
    orig_copy_managed_prop: CopyManagedPropFn,
    orig_ui_image_get_state: UiImageGetStateFn,
    orig_ui_image_apply_tex: UiImageApplyTexFn,
    ui_sync_transform: UiSyncTransformFn,
    ui_get_parent_origin: UiGetParentOriginFn,
    apply_sf_tiled_tex: ApplySfTiledTexFn,
    ui_image_clear_pending: UiImageClearPendingFn,
    orig_load_tiled_texture: LoadTiledTextureFn,
    create_gfx_image: CreateGfxImageFn,
    init_texture_desc: InitTextureDescFn,
    create_texture_resource: CreateTextureResourceFn,
    get_managed_obj: GetManagedObjFn,
    get_ui_app_state: GetUiAppStateFn,
}

static FNS: OnceLock<TitleFns> = OnceLock::new();

// State tracked across DataBinding & UIEvent callbacks.
/// The focused tile of ours, its place in [`TILES`] from 1 (0: none).
static FOCUSED_TILE: AtomicU8 = AtomicU8::new(0);


/// Places the hooks on the title image at `base`: all of them, or none if a
/// function's first bytes are not the ones known.
///
/// # Safety
/// `base` is the mapped title image of [`BUILD`], which runs no code yet.
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    let hooks: [(&str, usize, &[u8], usize); 9] = [
        ("UIEventsManager::PostEvent", RVA_POST_UI_EVENT, &PROLOGUE_POST_UI_EVENT, hook_post_ui_event as *const () as usize),
        ("ManagedUI::EnumerateCollection", RVA_ENUM_MANAGED_COLL, &PROLOGUE_ENUM_MANAGED_COLL, hook_enum_managed_coll as *const () as usize),
        ("ManagedUI::GetCount", RVA_MANAGED_GET_COUNT, &PROLOGUE_MANAGED_GET_COUNT, hook_managed_get_count as *const () as usize),
        ("ManagedIList::GetItemAt", RVA_MANAGED_LIST_GET_ITEM, &PROLOGUE_MANAGED_LIST_GET_ITEM, hook_managed_list_get_item as *const () as usize),
        ("UIText::ResolveLocalizedText", RVA_RESOLVE_UI_TEXT, &PROLOGUE_RESOLVE_UI_TEXT, hook_resolve_ui_text as *const () as usize),
        ("ManagedUI::CopyPropToUi", RVA_COPY_MANAGED_PROP, &PROLOGUE_COPY_MANAGED_PROP, hook_copy_managed_prop as *const () as usize),
        ("UIImage::GetLoadState", RVA_UI_IMAGE_GET_STATE, &PROLOGUE_UI_IMAGE_GET_STATE, hook_ui_image_get_state as *const () as usize),
        ("UIImage::ApplyTexture", RVA_UI_IMAGE_APPLY_TEX, &PROLOGUE_UI_IMAGE_APPLY_TEX, hook_ui_image_apply_tex as *const () as usize),
        ("Scaleform::LoadTiledTexture", RVA_LOAD_TILED_TEXTURE, &PROLOGUE_LOAD_TILED_TEXTURE, hook_load_tiled_texture as *const () as usize),
    ];
    for (name, rva, prologue, _) in hooks {
        // SAFETY: inside the mapped image of the known build.
        if unsafe { std::slice::from_raw_parts((base + rva) as *const u8, prologue.len()) } != prologue {
            return Err(format!("{name}: another function at {rva:#x}, or one hooked already"));
        }
    }
    // The ways back first: a hook placed must find its original.
    let mut ways = [0; 9];
    for (way, (_, rva, prologue, _)) in ways.iter_mut().zip(hooks) {
        *way = detour::trampoline(base + rva, prologue)?;
    }
    let [tramp_post, tramp_enum, tramp_get_count, tramp_list_get, tramp_resolve_text, tramp_copy_prop, tramp_img_state, tramp_img_apply, tramp_load_tiled] = ways;

    // SAFETY: exact verified function addresses in `game_scarlett_master.exe`.
    let fns = unsafe {
        TitleFns {
            base,
            orig_post_event: std::mem::transmute::<usize, PostUiEventFn>(tramp_post),
            orig_enum_managed: std::mem::transmute::<usize, EnumManagedCollFn>(tramp_enum),
            orig_managed_get_count: std::mem::transmute::<usize, ManagedGetCountFn>(
                tramp_get_count,
            ),
            orig_managed_list_get_item: std::mem::transmute::<usize, ManagedListGetItemFn>(
                tramp_list_get,
            ),
            orig_resolve_ui_text: std::mem::transmute::<usize, ResolveUiTextFn>(tramp_resolve_text),
            orig_copy_managed_prop: std::mem::transmute::<usize, CopyManagedPropFn>(tramp_copy_prop),
            orig_ui_image_get_state: std::mem::transmute::<usize, UiImageGetStateFn>(
                tramp_img_state,
            ),
            orig_ui_image_apply_tex: std::mem::transmute::<usize, UiImageApplyTexFn>(
                tramp_img_apply,
            ),
            ui_sync_transform: std::mem::transmute::<usize, UiSyncTransformFn>(
                base + RVA_UI_SYNC_TRANSFORM,
            ),
            ui_get_parent_origin: std::mem::transmute::<usize, UiGetParentOriginFn>(
                base + RVA_UI_GET_PARENT_ORIGIN,
            ),
            apply_sf_tiled_tex: std::mem::transmute::<usize, ApplySfTiledTexFn>(
                base + RVA_APPLY_SF_TILED_TEX,
            ),
            ui_image_clear_pending: std::mem::transmute::<usize, UiImageClearPendingFn>(
                base + RVA_UI_IMAGE_CLEAR_PENDING,
            ),
            orig_load_tiled_texture: std::mem::transmute::<usize, LoadTiledTextureFn>(
                tramp_load_tiled,
            ),
            create_gfx_image: std::mem::transmute::<usize, CreateGfxImageFn>(
                base + RVA_CREATE_GFX_IMAGE,
            ),
            init_texture_desc: std::mem::transmute::<usize, InitTextureDescFn>(
                base + RVA_INIT_TEXTURE_DESC,
            ),
            create_texture_resource: std::mem::transmute::<usize, CreateTextureResourceFn>(
                base + RVA_CREATE_TEXTURE_RESOURCE,
            ),
            get_managed_obj: std::mem::transmute::<usize, GetManagedObjFn>(
                base + RVA_GET_MANAGED_OBJ,
            ),
            get_ui_app_state: std::mem::transmute::<usize, GetUiAppStateFn>(
                base + RVA_GET_UI_APP_STATE,
            ),
        }
    };
    let _ = FNS.set(fns);
    for (name, rva, prologue, hook) in hooks {
        // SAFETY: as the caller says; the bytes are the known function's.
        unsafe { detour::place(base + rva, prologue.len(), hook) }.map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(())
}

/// Polls `fwuiAppManager` (`DAT_149e24e10`) to check if the `CELLPHONE` UIApp
/// is currently open. Safe to call periodically from the WebView2 background thread.
pub(super) fn poll_phone_open() -> bool {
    let Some(fns) = FNS.get() else {
        return false;
    };
    // SAFETY: reads the title's global `fwuiAppManager*` pointer; null-checked.
    let mgr = unsafe { *((fns.base + RVA_GLOBAL_UI_APP_MGR) as *const usize) };
    if mgr < 0x1_0000 {
        return false;
    }
    // Layout verified from FUN_1423bf890 & FUN_141b15010:
    // +0x20: *const Entry (16-byte stride, u32 key at +0)
    // +0x28: u16 count
    let entries_ptr = unsafe { *((mgr + 0x20) as *const usize) };
    let count = unsafe { *((mgr + 0x28) as *const u16) };
    if entries_ptr < 0x1_0000 || count == 0 || count > 256 {
        return false;
    }
    for i in 0..(count as usize) {
        let key = unsafe { *((entries_ptr + i * 16) as *const u32) };
        if key == CHANNEL_CELLPHONE {
            // Query exact UIApp state via FUN_1406affb0 (matches FUN_1423bf890).
            let mut state: u32 = 0;
            unsafe {
                (fns.get_ui_app_state)(entries_ptr as *const c_void, count, &mut state, CHANNEL_CELLPHONE);
            }
            return state != 0 && state != APP_STATE_CLOSED;
        }
    }
    false
}

/// Detour for `FUN_141b96760` (`UIEventsManager::PostEvent`).
extern "system" fn hook_post_ui_event(
    mgr: *mut c_void,
    channel_hash: u32,
    event: *const UiScriptEvent,
) -> u64 {
    let Some(fns) = FNS.get() else {
        return 0;
    };

    if !event.is_null() {
        // SAFETY: valid 24-byte `UiScriptEvent` passed by caller.
        let ev = unsafe { *event };

        if channel_hash == CHANNEL_CELLPHONE {
            // While an app of ours is open on the 3D phone's screen, swallow CELLPHONE UI
            // events so the hidden home screen doesn't navigate behind it.
            if phone_screen::is_open() {
                if is_hash(ev.hash_param, HASH_EXIT_LOWER, HASH_EXIT_CASE)
                    || is_hash(ev.hash_param, HASH_TEMP_EXIT_LOWER, HASH_TEMP_EXIT_CASE)
                {
                    phone_screen::close();
                }
                return 1;
            }

        // Track focus on our tiles.
        if let Some(which) = TILES.iter().position(|t| t.id == ev.hash_param) {
            FOCUSED_TILE.store(which as u8 + 1, Ordering::Release);
            // Forward an alternating non-adjacent stock app focus event
            // (Messages <-> Camera) so `UiHomeScreenApp` always fires
            // PropertyChanged on `_appHomeScreenFocusedAppLabel` even when
            // stepping directly between two of ours.
            let last_stock = LAST_STOCK_APP_ID.load(Ordering::Relaxed);
            let (alt_hash, alt_idx) = if last_stock == 0xde4c_1007 {
                (0x2558_4db6_u32, 2_i32) // Camera (row 0)
            } else {
                (0xde4c_1007_u32, 0_i32) // Messages (row 0)
            };
            LAST_STOCK_APP_ID.store(alt_hash, Ordering::Relaxed);
            let mut ev_alt = ev;
            ev_alt.hash_param = alt_hash;
            ev_alt.int_param = alt_idx;
            return unsafe { (fns.orig_post_event)(mgr, channel_hash, &ev_alt) };
        } else if is_hash(ev.hash_param, HASH_LAUNCH_LOWER, HASH_LAUNCH_CASE) {
            if let Some(tile) = focused_tile() {
                if tile.app != PhoneApp::None {
                    super::launch(tile.app);
                }
                return 1;
            }
        } else if ev.hash_param != 0
            && !is_hash(ev.hash_param, HASH_EXIT_LOWER, HASH_EXIT_CASE)
            && !is_hash(ev.hash_param, HASH_TEMP_EXIT_LOWER, HASH_TEMP_EXIT_CASE)
        {
            FOCUSED_TILE.store(0, Ordering::Release);
            LAST_STOCK_APP_ID.store(ev.hash_param, Ordering::Relaxed);
        }
        }
    }

    // SAFETY: invokes original `UIEventsManager::PostEvent` via trampoline.
    unsafe { (fns.orig_post_event)(mgr, channel_hash, event) }
}

/// Known stock phone home-screen `_cellphoneAppId` hashes observed on `CELLPHONE`.
const STOCK_PHONE_APP_IDS: [u32; 9] = [
    0xde4c_1007, // Messages
    0xdaaf_4950, // Contacts
    0x2558_4db6, // Camera
    0x1a7e_17bc, // Photos
    0x590c_3b27, // Mail
    0x6eaf_6b7d, // News (bright red icon — the base of ours)
    0x5e18_de2b, // Weather
    0xc55f_9698, // Reminders
    0xa4fe_b6f7, // Settings
];
const RED_ICON_APP_ID: u32 = 0x6eaf_6b7d;

/// A copy of one of the title's tiles made ours: its C# wrapper
/// (`fwuiDataListItem`) or the `AppTileData` the wrapper points at.
#[repr(C, align(16))]
struct FakeTileBuf([u8; 128]);
static mut FAKE_WRAPPERS: [FakeTileBuf; TILES.len()] = [const { FakeTileBuf([0; 128]) }; TILES.len()];
static mut FAKE_DATA: [FakeTileBuf; TILES.len()] = [const { FakeTileBuf([0; 128]) }; TILES.len()];
/// The wrappers' type, the copies are made, and they are made of the red tile.
static FAKE_WRAPPER_MT: AtomicUsize = AtomicUsize::new(0);
static FAKE_TILES_READY: AtomicBool = AtomicBool::new(false);
static FAKE_TILES_OF_RED: AtomicBool = AtomicBool::new(false);

fn fake_wrapper(tile: usize) -> *mut u8 {
    assert!(tile < TILES.len());
    // SAFETY: an address inside the array; nothing is read or written here.
    unsafe { (&raw mut FAKE_WRAPPERS).cast::<FakeTileBuf>().add(tile).cast() }
}

fn fake_data(tile: usize) -> *mut u8 {
    assert!(tile < TILES.len());
    // SAFETY: as above.
    unsafe { (&raw mut FAKE_DATA).cast::<FakeTileBuf>().add(tile).cast() }
}

static PHONE_APPLIST_COLL: AtomicUsize = AtomicUsize::new(0);
static PHONE_APPLIST_REAL_COUNT: AtomicU32 = AtomicU32::new(0);

fn is_readable_ptr(addr: usize, len: usize) -> bool {
    if !(0x1_0000..=0x7fff_ffff_0000).contains(&addr) || (addr & 3) != 0 {
        return false;
    }
    let mut mbi = MEMORY_BASIC_INFORMATION::default();
    let queried = unsafe {
        VirtualQuery(
            addr as *const c_void,
            &mut mbi,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    if queried == 0 || mbi.State != MEM_COMMIT {
        return false;
    }
    let prot = mbi.Protect;
    if (prot & (PAGE_NOACCESS | PAGE_GUARD)) != 0 {
        return false;
    }
    let readable = (prot
        & (PAGE_READONLY | PAGE_READWRITE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE))
        != 0;
    if !readable {
        return false;
    }
    let region_end = (mbi.BaseAddress as usize).saturating_add(mbi.RegionSize);
    addr.saturating_add(len) <= region_end
}

/// Attempts to clone a stock phone home-screen tile (either inline or via its
/// 1-hop `Data` child pointer `0xbe9e0d90`) for each of [`TILES`], with its own
/// `_cellphoneAppId`, label and icon.
fn try_clone_phone_tile(elem: *mut c_void) {
    if elem.is_null() || !is_readable_ptr(elem as usize, 96) {
        return;
    }
    if FAKE_TILES_OF_RED.load(Ordering::Relaxed) {
        return;
    }

    let wrapper_words = unsafe { std::slice::from_raw_parts(elem.cast::<u32>(), 24) };
    let wrapper_qwords = unsafe { std::slice::from_raw_parts(elem.cast::<usize>(), 12) };

    // 1. Direct check inside `elem[0..96]`.
    for (wi, &w) in wrapper_words.iter().enumerate() {
        if STOCK_PHONE_APP_IDS.contains(&w) {
            let off = wi * 4;
            let is_red = w == RED_ICON_APP_ID;
            if !FAKE_TILES_READY.load(Ordering::Relaxed) || is_red {
                for (i, tile) in TILES.iter().enumerate() {
                    let wrapper = fake_wrapper(i);
                    // SAFETY: 96 readable bytes into our 128.
                    unsafe {
                        std::ptr::copy_nonoverlapping(elem.cast::<u8>(), wrapper, 96);
                        *(wrapper.add(off).cast::<u32>()) = tile.id;
                    }
                }
                FAKE_WRAPPER_MT.store(wrapper_qwords[0], Ordering::Release);
                FAKE_TILES_READY.store(true, Ordering::Release);
                if is_red {
                    FAKE_TILES_OF_RED.store(true, Ordering::Release);
                }
            }
            return;
        }
    }

    // 2. 1-hop check: wrapper object's `Data` child pointer (`0xbe9e0d90`).
    for (qi, &child) in wrapper_qwords.iter().enumerate().skip(1) {
        if !is_readable_ptr(child, 96) {
            continue;
        }
        let child_words = unsafe { std::slice::from_raw_parts(child as *const u32, 24) };
        for (wi, &w) in child_words.iter().enumerate() {
            if STOCK_PHONE_APP_IDS.contains(&w) {
                let child_ptr_off = qi * 8;
                let app_id_off = wi * 4;
                let is_red = w == RED_ICON_APP_ID;
                if !FAKE_TILES_READY.load(Ordering::Relaxed) || is_red {
                    for (i, tile) in TILES.iter().enumerate() {
                        let (wrapper, data) = (fake_wrapper(i), fake_data(i));
                        // SAFETY: 96 readable bytes into our 128, twice.
                        unsafe {
                            std::ptr::copy_nonoverlapping(child as *const u8, data, 96);
                            *(data.add(app_id_off).cast::<u32>()) = tile.id;
                            if app_id_off == 0x08 {
                                // Verified `AppTileData` layout:
                                // +0x08 = _cellphoneAppId (u32)
                                // +0x0c = _appLabel GXT2 hash (u32, e.g. CT_NEWS)
                                // +0x10 = _appTiledTextureId (u64)
                                // +0x18 = _notificationVisible (u8 = 0)
                                // +0x19 = _isAppEnabled (u8 = 1)
                                *(data.add(0x0c).cast::<u32>()) = tile.label;
                                *(data.add(0x10).cast::<u64>()) = tile.texture;
                                *data.add(0x18) = 0;
                                *data.add(0x19) = 1;
                            }
                            std::ptr::copy_nonoverlapping(elem.cast::<u8>(), wrapper, 96);
                            *(wrapper.add(child_ptr_off).cast::<usize>()) = data as usize;
                        }
                    }
                    FAKE_WRAPPER_MT.store(wrapper_qwords[0], Ordering::Release);
                    FAKE_TILES_READY.store(true, Ordering::Release);
                    if is_red {
                        FAKE_TILES_OF_RED.store(true, Ordering::Release);
                    }
                }
                return;
            }
        }
    }
}

struct ProxyEnumState {
    orig_cb: ManagedDelegate,
    is_phone_list: bool,
    last_elem_type: *mut c_void,
    item_count: i32,
    last_ret: i32,
}

struct ProxyGetItemState {
    orig_cb: ManagedDelegate,
}

unsafe extern "system" fn proxy_noop(_p: *mut c_void) {}
unsafe extern "system" fn proxy_copy(dst: *mut *mut c_void, src: *const *mut c_void) {
    if !dst.is_null() && !src.is_null() {
        unsafe { *dst = *src };
    }
}

unsafe fn call_managed_cb(
    cb: &ManagedDelegate,
    elem_type: *mut c_void,
    idx: i32,
    elem: *mut c_void,
) -> i32 {
    if cb.ctx.is_null() {
        let f: unsafe extern "system" fn(*mut c_void, i32, *mut c_void) -> i32 =
            unsafe { std::mem::transmute(cb.invoke) };
        unsafe { f(elem_type, idx, elem) }
    } else {
        let f: unsafe extern "system" fn(*mut c_void, *mut c_void, i32, *mut c_void) -> i32 =
            unsafe { std::mem::transmute(cb.invoke) };
        unsafe { f(cb.ctx, elem_type, idx, elem) }
    }
}

unsafe fn call_get_item_cb(cb: &ManagedDelegate, elem_type: *mut c_void, elem: *mut c_void) {
    if cb.ctx.is_null() {
        let f: unsafe extern "system" fn(*mut c_void, *mut c_void) =
            unsafe { std::mem::transmute(cb.invoke) };
        unsafe { f(elem_type, elem) };
    } else {
        let f: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) =
            unsafe { std::mem::transmute(cb.invoke) };
        unsafe { f(cb.ctx, elem_type, elem) };
    }
}

unsafe extern "system" fn proxy_get_item_callback(
    state_ptr: *mut c_void,
    elem_type: *mut c_void,
    elem: *mut c_void,
) {
    let state = unsafe { &mut *state_ptr.cast::<ProxyGetItemState>() };
    try_clone_phone_tile(elem);
    unsafe { call_get_item_cb(&state.orig_cb, elem_type, elem) };
}

unsafe extern "system" fn proxy_enum_callback(
    state_ptr: *mut c_void,
    elem_type: *mut c_void,
    idx: i32,
    elem: *mut c_void,
) -> i32 {
    let state = unsafe { &mut *state_ptr.cast::<ProxyEnumState>() };
    state.last_elem_type = elem_type;
    state.item_count = idx + 1;
    if state.is_phone_list && idx >= 0 {
        try_clone_phone_tile(elem);
    }
    let ret = unsafe { call_managed_cb(&state.orig_cb, elem_type, idx, elem) };
    state.last_ret = ret;
    ret
}

/// Detour for `FUN_14100c980` (`ManagedUI::GetCount`).
///
/// Captures `UiHomeScreenApp._homeScreenDynamicAppList`'s managed collection
/// pointer and returns our tiles' number more, so that `WPAN_AppList` makes an
/// `app_tile` for each.
extern "system" fn hook_managed_get_count(param_1: *mut c_void) -> u32 {
    let Some(fns) = FNS.get() else {
        return 0;
    };
    let real_count = unsafe { (fns.orig_managed_get_count)(param_1) };
    if param_1.is_null() || real_count == 0 {
        return real_count;
    }
    let obj = unsafe { param_1.cast::<u8>().sub(0xe8) };
    let path_len = unsafe { *(obj.add(0xe0).cast::<u32>()) } as usize;
    let p0 = if path_len >= 1 {
        unsafe { *(obj.add(0x20).cast::<u32>()) }
    } else {
        0
    };
    if p0 == H_HOME_APP_C || p0 == H_HOME_APP_L {
        let vtbl = unsafe { *(obj.cast::<*const usize>()) };
        let mut leaf_hash: u32 = 0;
        if !vtbl.is_null() {
            let get_leaf: unsafe extern "system" fn(*mut c_void, *mut u32) =
                unsafe { std::mem::transmute(*vtbl.add(0x78 / 8)) };
            unsafe { get_leaf(obj.cast::<c_void>(), &mut leaf_hash) };
        }
        if is_hash(leaf_hash, H_APP_LIST_L, H_APP_LIST_C) {
            let coll = unsafe { (fns.get_managed_obj)(obj.cast::<c_void>()) };
            if !coll.is_null() {
                PHONE_APPLIST_COLL.store(coll as usize, Ordering::Release);
                if PHONE_APPLIST_REAL_COUNT.swap(real_count, Ordering::AcqRel) != real_count {
                    tracing::info!(own = real_count, ours = TILES.len(), "phone: the home screen's tiles");
                }
                return real_count + TILES.len() as u32;
            }
        }
    }
    real_count
}

/// Detour for `FUN_145728d80` (`ManagedIList::GetItemAt`).
///
/// For `UiHomeScreenApp._homeScreenDynamicAppList`:
/// - `idx < real_count`: the title's own tile, copied for ours on the way.
/// - from `real_count`: ours.
extern "system" fn hook_managed_list_get_item(
    domain_id: u32,
    list_obj: *mut c_void,
    idx: u32,
    cb: *const ManagedDelegate,
) {
    let Some(fns) = FNS.get() else {
        return;
    };
    let phone_coll = PHONE_APPLIST_COLL.load(Ordering::Acquire);
    if phone_coll != 0 && list_obj as usize == phone_coll && !cb.is_null() {
        let real_count = PHONE_APPLIST_REAL_COUNT.load(Ordering::Acquire);
        if let Some(tile) = idx.checked_sub(real_count).map(|i| i as usize)
            && tile < TILES.len()
            && FAKE_TILES_READY.load(Ordering::Acquire)
        {
            let mt = FAKE_WRAPPER_MT.load(Ordering::Acquire) as *mut c_void;
            let fake_ptr = fake_wrapper(tile).cast::<c_void>();
            let orig_cb = unsafe { *cb };
            unsafe { call_get_item_cb(&orig_cb, mt, fake_ptr) };
            return;
        }
        let mut state = ProxyGetItemState {
            orig_cb: unsafe { *cb },
        };
        let proxy = ManagedDelegate {
            ctx: (&raw mut state).cast::<c_void>(),
            invoke: proxy_get_item_callback as *const () as *const c_void,
            copy: proxy_copy as *const () as *const c_void,
            dtor: proxy_noop as *const () as *const c_void,
        };
        unsafe { (fns.orig_managed_list_get_item)(domain_id, list_obj, idx, &proxy) };
        return;
    }
    unsafe { (fns.orig_managed_list_get_item)(domain_id, list_obj, idx, cb) };
}

/// Detour for `FUN_141542330` (`ManagedUI::EnumerateCollection`).
///
/// Serves our tiles after the title's own when `app_tile.xml` resolves bindings
/// (`_cellphoneAppId`, `_appTiledTextureId`, `_isAppEnabled`,
/// `_notificationVisible`) on them.
extern "system" fn hook_enum_managed_coll(
    domain_id: u32,
    collection_obj: *mut c_void,
    cb: *const ManagedDelegate,
) -> u64 {
    let Some(fns) = FNS.get() else {
        return 0;
    };
    if collection_obj.is_null() || cb.is_null() {
        return unsafe { (fns.orig_enum_managed)(domain_id, collection_obj, cb) };
    }
    let phone_coll = PHONE_APPLIST_COLL.load(Ordering::Acquire);
    let is_phone = phone_coll != 0 && collection_obj as usize == phone_coll;

    let mut state = ProxyEnumState {
        orig_cb: unsafe { *cb },
        is_phone_list: is_phone,
        last_elem_type: std::ptr::null_mut(),
        item_count: 0,
        last_ret: 0,
    };
    let proxy = ManagedDelegate {
        ctx: (&raw mut state).cast::<c_void>(),
        invoke: proxy_enum_callback as *const () as *const c_void,
        copy: proxy_copy as *const () as *const c_void,
        dtor: proxy_noop as *const () as *const c_void,
    };

    let ret = unsafe { (fns.orig_enum_managed)(domain_id, collection_obj, &proxy) };

    if is_phone
        && state.last_ret != 1
        && !state.last_elem_type.is_null()
        && FAKE_TILES_READY.load(Ordering::Acquire)
    {
        for tile in 0..TILES.len() {
            let wrapper = fake_wrapper(tile).cast::<c_void>();
            let index = state.item_count + tile as i32;
            if unsafe { call_managed_cb(&state.orig_cb, state.last_elem_type, index, wrapper) } == 1 {
                break;
            }
        }
    }

    ret
}

static LAST_STOCK_APP_ID: AtomicU32 = AtomicU32::new(0);
/// Exact `(pos - parent_origin)` margin offset captured from a stock 128x128
/// phone icon (`f32::to_bits` packed into `u64`), so our icons match
/// every stock phone icon's centering bit-for-bit at any resolution/aspect.
static STOCK_ICON_OFFSET: AtomicU64 = AtomicU64::new(0);
/// The icons' `grcTexture`s, once made.
static ICON_TEXTURES: [AtomicUsize; TILES.len()] = [const { AtomicUsize::new(0) }; TILES.len()];
static ICON_LOCK: Mutex<()> = Mutex::new(());

const H_CT_TEXTS: u32 = joaat_lower(b"CT_TEXTS");
const H_CT_CAMERA: u32 = joaat_lower(b"CT_CAMERA");

/// Detour for `FUN_140b853b0` (`UIText::ResolveLocalizedText`).
///
/// Resolves our tiles' label hashes, and the forwarded alternate stock app
/// label (`CT_TEXTS` / `CT_CAMERA`) while one of them is focused, to its name.
extern "system" fn hook_resolve_ui_text(ui_text: *mut c_void, flag: u32) -> *const i8 {
    let Some(fns) = FNS.get() else {
        return std::ptr::null();
    };
    if !ui_text.is_null() {
        // SAFETY: `ui_text + 0x198` is the `u32` GXT2 text label hash (verified in FUN_140b853b0).
        let label_hash = unsafe { *(ui_text.cast::<u8>().add(0x198).cast::<u32>()) };
        let is_alt = label_hash == H_CT_TEXTS || label_hash == H_CT_CAMERA;
        let tile = TILES.iter().find(|t| t.label == label_hash).or_else(|| focused_tile().filter(|_| is_alt));
        if let Some(tile) = tile {
            return tile.name.as_ptr();
        }
    }
    unsafe { (fns.orig_resolve_ui_text)(ui_text, flag) }
}

/// Detour for `FUN_1422e80f0` (`ManagedUI::CopyPropToUi`).
extern "system" fn hook_copy_managed_prop(
    src_prop: *mut c_void,
    p2: *mut c_void,
    dst_prop: *mut c_void,
    flags: u32,
) -> u64 {
    let Some(fns) = FNS.get() else {
        return 0;
    };
    if let Some(tile) = focused_tile()
        && !src_prop.is_null()
    {
        let override_hash = tile.label;
        let vtbl = unsafe { *(src_prop.cast::<*const usize>()) };
        if !vtbl.is_null() {
            let mut leaf_hash: u32 = 0;
            let get_leaf: unsafe extern "system" fn(*mut c_void, *mut u32) =
                unsafe { std::mem::transmute(*vtbl.add(0x78 / 8)) };
            unsafe { get_leaf(src_prop, &mut leaf_hash) };

            if is_hash(leaf_hash, H_FOCUSED_LABEL_L, H_FOCUSED_LABEL_C) {
                let get_ptr: unsafe extern "system" fn(*mut c_void) -> *mut c_void =
                    unsafe { std::mem::transmute(*vtbl.add(0x50 / 8)) };
                let get_size: unsafe extern "system" fn(*mut c_void) -> usize =
                    unsafe { std::mem::transmute(*vtbl.add(0x58 / 8)) };
                let src_ptr = unsafe { get_ptr(src_prop) };
                let src_size = unsafe { get_size(src_prop) };

                if src_size == 4 && !src_ptr.is_null() {
                    let slot = src_ptr.cast::<u32>();
                    let old = unsafe { *slot };
                    unsafe { *slot = override_hash };
                    let ret = unsafe { (fns.orig_copy_managed_prop)(src_prop, p2, dst_prop, flags) };
                    unsafe { *slot = old };
                    return ret;
                }
            }
        }
    }
    unsafe { (fns.orig_copy_managed_prop)(src_prop, p2, dst_prop, flags) }
}

/// Detour for `FUN_1413b8880` (`UIImage::GetLoadState`).
///
/// Reports `4` ("ready") for our icons and seeds `app_tile.xml`'s `128x128` icon size if layout
/// left it at `(0x0)`.
extern "system" fn hook_ui_image_get_state(ui_image: *mut c_void) -> u64 {
    let Some(fns) = FNS.get() else {
        return 0;
    };
    if !ui_image.is_null() {
        let base = ui_image.cast::<u8>();
        let tiled_id = unsafe { *(base.add(0x198).cast::<u64>()) };
        if tile_of_texture(tiled_id).is_some() {
            let layout_w = unsafe { *(base.add(0x118).cast::<f32>()) };
            let layout_h = unsafe { *(base.add(0x11c).cast::<f32>()) };
            if layout_w <= 0.0 && layout_h <= 0.0 {
                unsafe {
                    *(base.add(0x118).cast::<f32>()) = 128.0;
                    *(base.add(0x11c).cast::<f32>()) = 128.0;
                }
            }
            return 4;
        }
    }
    unsafe { (fns.orig_ui_image_get_state)(ui_image) }
}

/// Detour for `FUN_1422cabb0` (`UIImage::ApplyTexture`).
///
/// For our icons, aligns the
/// `UIImage` position to match the stock `128x128` phone icons' `(pos - parent)`
/// margin, pushes the transform via `FUN_140593c00`, and dispatches directly into
/// `FUN_142317320` -> `Scaleform::LoadTiledTexture`.
extern "system" fn hook_ui_image_apply_tex(
    ui_image: *mut c_void,
    sf_obj: *mut c_void,
    txd_hash: u64,
    tex_hash: u32,
    tiled_id: u64,
    flag: u8,
) {
    let Some(fns) = FNS.get() else {
        return;
    };
    if tile_of_texture(tiled_id).is_some() && !ui_image.is_null() {
        let base = ui_image.cast::<u8>();
        let size = unsafe { *(base.add(0x118).cast::<[f32; 2]>()) };
        let mut parent_origin = [0.0f32; 2];
        unsafe { (fns.ui_get_parent_origin)(ui_image, &mut parent_origin) };
        let mut pos = unsafe { *(base.add(0x120).cast::<[f32; 2]>()) };
        let rel_x = pos[0] - parent_origin[0];
        let rel_y = pos[1] - parent_origin[1];
        let cached = STOCK_ICON_OFFSET.load(Ordering::Acquire);
        let (off_x, off_y) = if cached != 0 {
            (
                f32::from_bits(cached as u32),
                f32::from_bits((cached >> 32) as u32),
            )
        } else if rel_x > 10.0 && rel_y > 10.0 {
            (rel_x * (8.0 / 72.0), rel_y * (8.0 / 72.0))
        } else {
            (rel_x, rel_y)
        };
        pos[0] = parent_origin[0] + off_x;
        pos[1] = parent_origin[1] + off_y;
        unsafe {
            *(base.add(0x120).cast::<[f32; 2]>()) = pos;
            *base.add(0x14c) |= 0x02;
            (fns.ui_sync_transform)(ui_image, sf_obj, 1);
        }
        let has_rect = unsafe { *base.add(0x1a8) } != 0;
        let rect_ptr = if has_rect {
            unsafe { base.add(0x1ac).cast::<c_void>() }
        } else {
            std::ptr::null()
        };
        unsafe {
            (fns.apply_sf_tiled_tex)(
                sf_obj,
                tiled_id,
                &size,
                rect_ptr,
                u8::from(flag == 2),
            );
            (fns.ui_image_clear_pending)(ui_image);
            *base.add(0x1a2) = 1;
        }
        return;
    }
    if tiled_id != 0 && !ui_image.is_null() && STOCK_ICON_OFFSET.load(Ordering::Relaxed) == 0 {
        let base = ui_image.cast::<u8>();
        let size = unsafe { *(base.add(0x118).cast::<[f32; 2]>()) };
        if (size[0] - 128.0).abs() < 0.5 && (size[1] - 128.0).abs() < 0.5 {
            let pos = unsafe { *(base.add(0x120).cast::<[f32; 2]>()) };
            let mut parent_origin = [0.0f32; 2];
            unsafe { (fns.ui_get_parent_origin)(ui_image, &mut parent_origin) };
            let off_x = pos[0] - parent_origin[0];
            let off_y = pos[1] - parent_origin[1];
            if off_x > 0.5 && off_x < 20.0 && off_y > 0.5 && off_y < 20.0 {
                let packed = (off_x.to_bits() as u64) | ((off_y.to_bits() as u64) << 32);
                STOCK_ICON_OFFSET.store(packed, Ordering::Release);
            }
        }
    }
    unsafe { (fns.orig_ui_image_apply_tex)(ui_image, sf_obj, txd_hash, tex_hash, tiled_id, flag) };
}

/// Lazily creates a 256x256 `DXGI_FORMAT_R8G8B8A8_UNORM` `grcTexture` holding
/// a tile's icon.
fn get_or_create_custom_icon_texture(fns: &TitleFns, tile: usize) -> *mut c_void {
    let slot = &ICON_TEXTURES[tile];
    let existing = slot.load(Ordering::Acquire);
    if existing != 0 {
        return existing as *mut c_void;
    }
    let _guard = ICON_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let existing = slot.load(Ordering::Acquire);
    if existing != 0 {
        return existing as *mut c_void;
    }

    let pixels: &'static [u8] = match (TILES[tile].icon)() {
        Cow::Borrowed(pixels) => pixels,
        Cow::Owned(pixels) => pixels.leak(),
    };
    let mut desc = [0u8; 16];
    let zero16 = [0u8; 16];
    let init_data = TexInitData {
        src_linear_pixels: pixels.as_ptr(),
        _reserved: 0,
        gpu_mem: std::ptr::null_mut(),
        gpu_mem_size: 0,
        pad0: 0,
        pad1: 0,
        pad2: [0u8; 3],
    };

    unsafe {
        (fns.init_texture_desc)(
            &mut desc,
            0x1c,
            icon::ICON_SIZE,
            icon::ICON_SIZE,
            1,
            0,
            0xff,
            1,
            1,
        );
    }
    let tex = unsafe {
        (fns.create_texture_resource)(
            0,
            &desc,
            1,
            2,
            &init_data,
            8,
            0,
            &zero16,
            std::ptr::null(),
            std::ptr::null_mut(),
        )
    };
    if !tex.is_null() {
        slot.store(tex as usize, Ordering::Release);
    }
    tex
}

/// Detour for `FUN_144037a10` (`Scaleform::LoadTiledTexture`).
///
/// Serves our icons' `grcTexture`s through the `LoadTiledTexture` -> `CreateGfxImage` pipeline used by stock phone icons.
extern "system" fn hook_load_tiled_texture(
    loader: *mut c_void,
    req: *mut c_void,
    tiled_id: u64,
    rect: *const [f32; 4],
) -> *mut c_void {
    let Some(fns) = FNS.get() else {
        return std::ptr::null_mut();
    };
    if let Some(tile) = tile_of_texture(tiled_id)
        && !loader.is_null()
        && !req.is_null()
        && !rect.is_null()
    {
        let tex = get_or_create_custom_icon_texture(fns, tile);
        if !tex.is_null() {
            let gfx_mgr = unsafe { *(loader.cast::<u8>().add(0x18).cast::<*mut c_void>()) };
            let flags = unsafe { *(req.cast::<u8>().add(0x10).cast::<u32>()) };
            let local_rect = unsafe { *rect };
            let img = unsafe {
                (fns.create_gfx_image)(
                    gfx_mgr,
                    tex,
                    0,
                    flags,
                    0x3f_ffff,
                    std::ptr::null_mut(),
                    &local_rect,
                )
            };
            return img;
        }
    }
    unsafe { (fns.orig_load_tiled_texture)(loader, req, tiled_id, rect) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tiles_are_told_apart() {
        for (i, tile) in TILES.iter().enumerate() {
            assert_eq!(tile_of_texture(tile.texture), Some(i));
            assert!(!STOCK_PHONE_APP_IDS.contains(&tile.id));
            assert_eq!(TILES.iter().filter(|t| t.id == tile.id || t.label == tile.label).count(), 1);
            let side = usize::from(icon::ICON_SIZE);
            let pixels = (tile.icon)();
            assert_eq!(pixels.len(), side * side * 4);
            // Round: clear in the corners, full in the middle.
            assert_eq!((pixels[3], pixels[(side * side + side) * 2 + 3]), (0, 255), "{:?}", tile.name);
            if let Some(folder) = std::env::var_os("PHONE_PICTURES") {
                let path = std::path::PathBuf::from(folder).join(format!("icon{i}.rgba"));
                std::fs::write(path, &pixels).expect("picture");
            }
        }
    }
}
