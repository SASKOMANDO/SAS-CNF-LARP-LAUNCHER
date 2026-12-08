//! The launcher's window, drawn by us (GDI+ for shapes and artwork, GDI for
//! ClearType text) in the SAS look: matte dark panels, 1px hairlines and the
//! flag's red as the accent. Four tabs: PLAY (the artwork, a summary and
//! LAUNCH), SETTINGS (the package's and the game's options, a page each),
//! CONTROLS (the keyboard and mouse tables, [`controls_tab`]) and UPDATES
//! (new versions and what they changed, [`updates_tab`]).

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use anyhow::Result;
use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Graphics::GdiPlus::*;
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_SYSTEM_AWARE, GetDpiForSystem, SetProcessDpiAwarenessContext};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE, VK_RETURN};
use windows_sys::Win32::UI::Shell::{SHCreateMemStream, ShellExecuteW};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use larp_game::settings::{self as game, Page as GamePage, When};

use crate::ini::Ini;
use crate::update::{self, Release};

#[path = "controls_tab.rs"]
mod controls_tab;
#[path = "updates_tab.rs"]
mod updates_tab;

const MOUSE_LEAVE: u32 = 0x2a3;

const WIDTH: i32 = 1152;
const HEIGHT: i32 = 648;
const TOP_H: i32 = 46;
const DOCK_Y: i32 = 572;
const DOCK_H: i32 = HEIGHT - DOCK_Y;

/// The artwork (an EOD badge on black), the SAS emblem and, small at the top
/// right, Mustafa Kemal Atatürk.
const BACKGROUND_BYTES: &[u8] = include_bytes!("../assets/badge.jpg");
const LOGO_BYTES: &[u8] = include_bytes!("../assets/logo.png");
const ATATURK_BYTES: &[u8] = include_bytes!("../assets/ataturk-corner.png");
/// The portrait's height and its corner (right and top edges) on the PLAY tab,
/// as a TV channel's logo on a special day.
const ATATURK_H: i32 = 120;
const ATATURK_RIGHT: i32 = WIDTH - 14;
const ATATURK_TOP: i32 = TOP_H + 10;

// 0xRRGGBB for GDI text; 0xAARRGGBB for GDI+ fills and hairlines.
const NIGHT_RGB: u32 = 0x0b0c0f;
const STAGE_RGB: u32 = 0x0e1014;
const INK: u32 = 0xeef1f6;
const SUBTEXT: u32 = 0xaeb7c6;
const DIM: u32 = 0x7c8696;
const FAINT: u32 = 0x5c6475;
/// Text and marks on the accent's red.
const INK_DARK: u32 = 0xffffff;
const ACCENT: u32 = 0xe30a17;
const ACCENT_HOT: u32 = 0xff3a44;
const GOOD: u32 = 0x4bc27b;
const AMBER: u32 = 0xf0b23a;
const CLOSE_HOT: u32 = 0xb8323c;

const TOP_BAR_ARGB: u32 = 0xff0b0c0f;
const DOCK_BAR_ARGB: u32 = 0xff0b0c0f;
const STAGE_BG_ARGB: u32 = 0xff0e1014;
const SIDEBAR_BG_ARGB: u32 = 0xff0b0c0f;
const PANEL_BG_ARGB: u32 = 0xff13161d;
const PANEL_HOVER_ARGB: u32 = 0xff191d27;
const INPUT_BG_ARGB: u32 = 0xff101319;
const DROPDOWN_BG_ARGB: u32 = 0xf8101319;
const HAIRLINE_ARGB: u32 = 0xff22252d;
const HAIRLINE_SOFT_ARGB: u32 = 0xff1b1e26;
const BORDER_CRISP_ARGB: u32 = 0xff2e3442;
const BORDER_HOT_ARGB: u32 = 0xff4c5569;

const DROP_ITEM_H: i32 = 30;
const DROP_MAX_VISIBLE: usize = 8;
const DROP_PAD: i32 = 4;

/// The settings rows' place on a page.
const ROW_X: i32 = 260;
const ROW_W: i32 = 856;
const ROW_Y: i32 = 100;
const ROW_H: i32 = 50;
const BOX_W: i32 = 248;
const RAIL_Y: i32 = 86;
const RAIL_H: i32 = 36;
/// Rows a page shows at once; the wheel scrolls through the rest.
const VISIBLE: usize = ((DOCK_Y - ROW_Y) / ROW_H) as usize;

const LAUNCH: [i32; 4] = [896, 587, 228, 46];
const TABS: [(Tab, &str, [i32; 4]); 4] = [
    (Tab::Play, "PLAY", [192, 0, 114, 46]),
    (Tab::Settings, "SETTINGS", [306, 0, 124, 46]),
    (Tab::Controls, "CONTROLS", [430, 0, 124, 46]),
    (Tab::Updates, "UPDATES", [554, 0, 124, 46]),
];
const MINIMIZE: [i32; 4] = [1064, 0, 44, 46];
const CLOSE: [i32; 4] = [1108, 0, 44, 46];
/// The PLAY tab's summary strip: four cells.
const STRIP_Y: i32 = 478;
const CELLS: [[i32; 4]; 4] = [[0, STRIP_Y, 288, 94], [288, STRIP_Y, 288, 94], [576, STRIP_Y, 288, 94], [864, STRIP_Y, 288, 94]];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tab {
    Play,
    Settings,
    Controls,
    Updates,
}

impl Tab {
    const ALL: [Tab; 4] = [Tab::Play, Tab::Settings, Tab::Controls, Tab::Updates];

    fn step(self, by: i32) -> Tab {
        let i = Self::ALL.iter().position(|&t| t == self).unwrap_or(0) as i32;
        Self::ALL[(i + by).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

/// Which file a setting lives in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum File {
    /// The package's `options.ini` (read by `bin\launch.ps1` at each start).
    Options,
    /// The game's `settings.ini` (the F10 menu's file; it shows and changes the same).
    Game,
    /// `launcher.ini`: `x` or `s`, which console the game sees.
    Console,
    /// Menyoo DX12's `bin\dxgi.dll`: on, or put aside as `dxgi.dll.disabled`.
    Menyoo,
    /// `sas-launcher.ini`: what only the launcher reads (the start
    /// script refuses options it does not know, so not in `options.ini`).
    Launcher,
}

#[derive(Clone)]
struct Row {
    file: File,
    key: &'static str,
    label: &'static str,
    sub: &'static str,
    help: &'static str,
    /// What is shown, and the value written.
    values: &'static [(&'static str, &'static str)],
    /// The value shown when the file has none of `values` (its default).
    fallback: usize,
}

const OFF_ON: &[(&str, &str)] = &[("Off", "off"), ("On", "on")];
/// The keyboard and mouse layer: `keyboard_mouse` in options.ini (and the
/// older `darner_mouse`, kept in step, when it is not there).
const KBM: &str = "keyboard_mouse";
const KBM_VALUES: &[(&str, &str)] = &[("Off", "off"), ("SAS (recommended)", "sas"), ("Darner", "darner")];

const fn row(
    file: File,
    key: &'static str,
    label: &'static str,
    sub: &'static str,
    help: &'static str,
    values: &'static [(&'static str, &'static str)],
    fallback: usize,
) -> Row {
    Row { file, key, label, sub, help, values, fallback }
}

const DISPLAY: &[Row] = &[
    row(File::Console, "console", "Console", "The console the game believes it runs on.", "Xbox Series X is the default. Series S gives the game less video memory and lower internal resolutions: try it on a card with 8 GB or less.", &[("Xbox Series X", "x"), ("Xbox Series S", "s")], 0),
    row(File::Options, "frame_rate", "Frame rate cap", "Frames a second the game aims for.", "The game's own is 30. It wins over the frame-rate cap of the F10 menu.", &[("30 (the game's own)", "30"), ("40", "40"), ("60", "60")], 2),
    row(File::Game, "borderless", "Borderless fullscreen", "The window over the whole monitor, without a frame.", "Alt+Enter switches it in the game too. Frame generation is smoothest here: in a framed window Windows may drop the generated frames.", OFF_ON, 1),
    row(File::Options, "direct_present", "Straight to the screen", "A picture larger than the screen skips the desktop.", "For 4K output on a 1440p screen: less input lag, and FreeSync and G-SYNC work. Turn it off if the screen loses its signal in borderless fullscreen.", OFF_ON, 1),
    row(File::Game, "resolution", "Output resolution", "The size the game presents at (next start).", "Default: the game's own, from its saved setting. Ultrawide: pick your monitor's own size, with borderless fullscreen on. If the game does not start, go back to Game default.", &[("Game default", "default"), ("3840 x 2160", "3840x2160"), ("Ultrawide 5120 x 1440 (32:9)", "5120x1440"), ("Ultrawide 3840 x 1600 (24:10)", "3840x1600"), ("Ultrawide 3440 x 1440 (21:9)", "3440x1440"), ("Ultrawide 2560 x 1080 (21:9)", "2560x1080"), ("2560 x 1440", "2560x1440"), ("1920 x 1080", "1920x1080"), ("1664 x 936", "1664x936"), ("1280 x 720", "1280x720")], 0),
    row(File::Game, "first_person", "First-person view", "The view from the character's eyes (V in game).", "On foot and driving. V switches it while playing.", OFF_ON, 0),
];

/// Frame generation's two keys in the game's settings.ini, and Intel's as
/// the second's value, which options.ini has instead ([`Package::xess`]).
const GENERATION: &str = "frame_generation";
const GENERATOR: &str = "frame_generator";
const XESS: &str = "xess";

const UPSCALING: &[Row] = &[
    row(File::Game, "upscaler", "Upscaler", "What upscales the picture.", "NVIDIA DLSS, or AMD FSR (FSR 4 on the AMD cards that have it, else FSR 3.1), in place of the game's own (two thirds of the output size). Automatic: DLSS where the card has it, else FSR. Frame generation, Intel's too, needs DLSS or FSR. Also in the F10 menu.", &[("Automatic", "default"), ("Game's own", "off"), ("NVIDIA DLSS", "dlss"), ("AMD FSR", "fsr")], 0),
    row(File::Game, "upscaler_mode", "Upscaler mode", "Render size while DLSS or FSR upscales.", "Native renders at full size and only smooths the edges (FSR Native AA, DLAA). Ultra quality 0.75 (about 1080p for a 2560 x 1440 output), quality 0.667, balanced 0.58, performance 0.5, ultra performance 0.333 of each side.", &[("Default", "default"), ("Native", "native"), ("Ultra quality", "ultra quality"), ("Quality", "quality"), ("Balanced", "balanced"), ("Performance", "performance"), ("Ultra performance", "ultra performance")], 0),
    row(File::Game, "frame_generation", "Frame generation", "Frames generated between the game's own.", "FSR generates one (2x), and Intel XeSS too (up to three, 4x, on Arc); DLSS up to three on RTX 50. Needs DLSS or FSR as the upscaler. The performance panel (F9) shows the shown rate big and the game's own after it.", &[("Off", "off"), ("2x", "2x"), ("3x", "3x"), ("4x", "4x")], 0),
    row(File::Game, "frame_generator", "Generated by", "DLSS, FSR or Intel XeSS.", "Default: DLSS where the card offers it, else FSR. F10 changes it while you play: FSR 3.1 and FSR 4 can be compared there. Intel XeSS runs on AMD, NVIDIA and Intel cards. The first start with it downloads Intel's files once (77 MB, from github.com/intel/xess), and it needs about 400 MB more video memory. While it is chosen, F10 cannot change frame generation.", &[("Default", "default"), ("NVIDIA DLSS", "dlss"), ("AMD FSR", "fsr"), ("AMD FSR 3.1", "fsr 3.1"), ("AMD FSR 4", "fsr 4"), ("Intel XeSS", "xess")], 0),
    row(File::Options, "fsr_fg_version", "FSR frame generation version", "Which one AMD FSR means above.", "Default: the newest the card offers (4.0 on RX 9000, 3.1 on the others). 3.1 shows more ghosting: try it if the game crashes as frame generation starts.", &[("Default", "default"), ("3.1", "3.1"), ("4.0", "4.0")], 0),
    row(File::Options, "fg_proxy", "FSR frame generation pacing", "Who shows the generated frames.", "Auto: AMD's own swap chain, which shows less ghosting at low frame rates and works with Anti-Lag 2. larp's has less input lag.", &[("Auto", "auto"), ("AMD's swap chain", "on"), ("larp's", "off")], 0),
    row(File::Options, "swap_buffers", "Swap chain buffers", "Pictures queued for the screen.", "Auto: 2 with AMD's or Intel's frame generation swap chain, else 3. Try 3 if frame generation stutters.", &[("Auto", "auto"), ("2", "2"), ("3", "3"), ("4", "4")], 0),
    row(File::Options, "fg_hudless", "Frame generation without the HUD", "The HUD kept out of generated frames.", "The minimap, markers and text stay still when you turn. Turn it off if a cutscene crashes with frame generation on.", OFF_ON, 1),
    row(File::Game, "antilag2", "AMD Anti-Lag 2", "The driver starts each frame as late as it can.", "Less input lag on AMD Radeon RX 5000 or newer (Adrenalin 24.7.1+). Costs some fps where the card is the limit. Works with FSR frame generation through AMD's swap chain; pauses with the others.", OFF_ON, 0),
    row(File::Game, "reflex", "NVIDIA Reflex", "Less input lag on NVIDIA cards.", "Default leaves the layer's own choice.", &[("Default", "default"), ("Off", "off"), ("On", "on"), ("Boost", "boost")], 0),
];

const PERFORMANCE: &[Row] = &[
    row(File::Options, "quality_preset", "Quality preset", "Less detail for more fps, for this run.", "Off: the game's own picture. Balanced lowers ray-traced shadows, lighting and distant detail a little; Performance takes the cheapest values. What you set yourself in F10 stays.", &[("Off", "off"), ("Balanced", "balanced"), ("Performance", "performance")], 0),
    row(File::Options, "pipeline_wait", "Pipeline wait", "How long a frame may wait for a new pipeline.", "Full waits until every pipeline is made (no missing effects). 8 or 4 ms caps the wait against stutter: an effect may be missing for a frame.", &[("Full", "full"), ("8 ms", "8"), ("4 ms", "4")], 0),
    row(File::Options, "pipeline_hold", "Start waits for", "What the first screen waits for.", "All: every shader the game made before. Drawn: only those drawn in earlier sessions, so the menu comes sooner and the rest is built while you play.", &[("All shaders", "all"), ("Drawn before", "drawn")], 0),
    row(File::Options, "cpu_cores", "CPU cores", "Where the game's threads run.", "Fast: the faster cores, or those with the larger cache. Free: Windows places the threads; try it against stutter.", &[("Fast cores", "fast"), ("Free", "free")], 0),
    row(File::Options, "compile_threads", "Shader compile threads", "Threads for the shader compile at the first start.", "Default: at most 8 on AMD cards. Max uses every CPU thread: the compile goes faster, the PC is busier meanwhile. Go back to Default if the game crashes while the shaders are prepared.", &[("Default", "default"), ("Max", "max")], 0),
    row(File::Options, "stream_budget", "Stream budget", "Video memory for streamed textures and geometry.", "Lower than the game's own (6236 MB as Series X) for a card whose memory fills (the VRAM row of F9). Too low and textures load and drop in turn.", &[("Game default", "default"), ("5000 MB", "5000"), ("4000 MB", "4000"), ("3000 MB", "3000"), ("2000 MB", "2000")], 0),
    row(File::Game, "texture_detail", "Texture detail", "Texture levels dropped to save video memory.", "Full keeps the game's; one or two levels down for cards with less memory.", &[("Default", "default"), ("Full", "full"), ("1 level down", "1 level down"), ("2 levels down", "2 levels down")], 0),
];

const FIXES: &[Row] = &[
    row(File::Options, "heap_first_lane", "AMD crash fix", "Against 'device removed' on AMD cards.", "Auto: on for every AMD card. A change compiles all shaders again (20 to 30 minutes).", &[("Auto", "default"), ("On", "on"), ("Off", "off")], 0),
    row(File::Options, "heap_nonuniform", "RX 6000 compute fix", "Single compute shaders read each thread's texture.", "Auto: on for RX 6000 only.", &[("Auto", "default"), ("Off", "off")], 0),
    row(File::Options, "no_live_quads", "World entry crash fix", "Against a crash seconds after entering the world.", "Auto: on AMD, the shaders named in crash reports are translated in a safer form, and with GPU crash data on a crash adds its own. A change compiles the shaders again.", &[("Auto", "default"), ("Off", "off")], 0),
    row(File::Options, "amd_leave_out", "RX 9000 crash fix", "Against crashes in the gun shop and cutscenes.", "Auto: one shader is left out on RX 9000 only. On: also on RX 7000.", &[("Auto", "default"), ("On", "on"), ("Off", "off")], 0),
    row(File::Options, "wave_lanes", "Shader wave width", "The wave width shaders are made for.", "Try 32 on an RX 9000 whose picture stays black. A change compiles all shaders again.", &[("Auto", "default"), ("32", "32"), ("64", "64")], 0),
    row(File::Options, "gpu_debug", "GPU crash data", "Logs where the card was when it crashed.", "A crash is also learned from: the next start makes that shader safer (AMD). larp-amd measured no loss of speed.", OFF_ON, 1),
    row(File::Options, "game_taa", "Game's anti-aliasing", "The game's own, while FSR, XeSS or DLSS upscales.", "On: thin lines stay smooth and the picture does not flicker. Off: only the upscaler smooths the edges, as before larp-amd 4.6.", &[("Off", "auto"), ("On", "keep")], 1),
];

const EXTRAS: &[Row] = &[
    row(File::Options, KBM, "Keyboard & mouse support", "Which layer turns keys and mouse into the pad.", "SAS: per-vehicle key tables (CONTROLS tab), camera, aim and scope sensitivity, looking around in cars. Darner: the package's other layer (one sensitivity, keys from bindings.ini). Off: a controller only.", KBM_VALUES, 1),
    row(File::Menyoo, "menyoo", "Menyoo trainer (F7)", "Menyoo DX12 by joeplenty (MIT licence).", "Its menu opens with F7. Off puts its dxgi.dll aside; its settings in bin\\menyooStuff stay.", OFF_ON, 1),
    row(File::Options, "prompts", "Button prompts", "The buttons the game shows in its hints.", "Auto: your keys with keyboard and mouse, PlayStation symbols while a PlayStation pad is connected, else Xbox buttons.", &[("Auto", "auto"), ("Keyboard keys", "keys"), ("PlayStation", "playstation"), ("Xbox", "xbox")], 0),
    row(File::Options, "mouse_jiggle", "Car camera hold", "In cars the stick is nudged so the camera stays.", "On: the camera does not swing back behind the car while you look around with the mouse. On foot the game is told you look instead.", OFF_ON, 1),
    row(File::Options, "phone_apps", "Phone web apps", "YouTube, DuckDuckGo and TikTok on the in-game phone.", "More tiles on the phone's home screen. Mouse: cursor, left click, wheel scrolls, right click, Ctrl or Backspace goes back, Esc closes. Pad: left stick, A, B, right stick, X search, Y play and pause. Needs Microsoft Edge WebView2 (part of Windows).", OFF_ON, 1),
    row(File::Options, "audio_reverb", "Audio reverb", "The game's convolution reverb.", "Off against crackling from TVs and phone calls on some PCs.", OFF_ON, 1),
];

/// A page of the SETTINGS tab: its title, a line about it, and its rows.
struct SettingsPage {
    title: &'static str,
    note: &'static str,
    rows: Vec<Row>,
}

const SAVED: &str = "Saved at once. The game reads them at its next start.";

/// The F10 menu's options that other pages show already, or that belong
/// elsewhere (options.ini's frame rate wins over the menu's; the Darner
/// switch is the keyboard and mouse row).
const SHOWN_ELSEWHERE: &[&str] = &[
    "resolution",
    "frame_rate",
    "upscaler",
    "upscaler_mode",
    "borderless",
    "frame_generation",
    "frame_generator",
    "reflex",
    "texture_detail",
    "antilag2",
    "first_person",
    "darner_mouse",
    "language",
];

/// A string kept for the process's life (the pages are made once).
fn keep(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

/// A choice's text as shown: its first letter a capital.
fn shown(text: &'static str) -> &'static str {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => keep(format!("{}{}", first.to_ascii_uppercase(), chars.as_str())),
        _ => text,
    }
}

/// A row for one option of the F10 menu (`larp_game::settings`), as the
/// menu offers it: `default` (the title's own value, or the layer's) and
/// its choices, written to the game's settings.ini.
fn game_row(setting: &'static game::Setting) -> Row {
    let mut values: Vec<(&'static str, &'static str)> = vec![("Default", "default")];
    values.extend(setting.choices.iter().map(|c| (shown(c.text), c.text)));
    let default = setting.target.layer_default().map_or(String::new(), |d| format!(" Default: {d}."));
    let when = match setting.when {
        When::Now => "In game, F10 changes it at once.",
        When::Reset => "In game, F10 changes it at the next frame reset.",
        When::Start(_) => "Read once, at the game's start.",
    };
    Row {
        file: File::Game,
        key: setting.key,
        label: setting.label,
        sub: setting.about,
        help: keep(format!("{}{default} {when}", setting.about)),
        values: Box::leak(values.into_boxed_slice()),
        fallback: 0,
    }
}

/// The SETTINGS tab's pages, made once: ours, and the F10 menu's options
/// as the game's own table lists them.
fn pages() -> &'static [SettingsPage] {
    static PAGES: OnceLock<Vec<SettingsPage>> = OnceLock::new();
    PAGES.get_or_init(|| {
        let ours = |title, rows: &[Row]| SettingsPage { title, note: SAVED, rows: rows.to_vec() };
        let menu = |page: GamePage| {
            game::SETTINGS.iter().filter(move |s| s.page == page && !SHOWN_ELSEWHERE.contains(&s.key)).map(game_row).collect::<Vec<_>>()
        };
        let mut display = DISPLAY.to_vec();
        display.extend(game::SETTINGS.iter().filter(|s| s.key == "language").map(game_row));
        vec![
            SettingsPage { title: "Display", note: SAVED, rows: display },
            ours("Upscaling & frames", UPSCALING),
            SettingsPage { title: "Graphics", note: "The F10 menu's picture options. Wheel scrolls.", rows: menu(GamePage::Picture) },
            SettingsPage {
                title: "Graphics (advanced)",
                note: "The game reads these; their effect on PC is untested. Wheel scrolls.",
                rows: menu(GamePage::Untested),
            },
            ours("Performance", PERFORMANCE),
            ours("AMD fixes & debug", FIXES),
            ours("Keyboard, mouse & mods", EXTRAS),
        ]
    })
}

/// The buttons under the last page's rows.
const BUTTONS: [(&str, [i32; 4]); 3] =
    [("OPEN LOGS FOLDER", [260, 428, 274, 40]), ("OPEN PACKAGE FOLDER", [551, 428, 274, 40]), ("SET GAME FOLDER", [842, 428, 274, 40])];
const BUTTONS_PAGE: usize = 6;
/// Sets the page's options back to the launcher's defaults.
const RESET_PAGE: [i32; 4] = [976, 58, 140, 28];

/// What the pointer is over.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hot {
    Tab(Tab),
    Minimize,
    Close,
    Page(usize),
    Row(usize),
    Button(usize),
    ResetPage,
    Cell(usize),
    Launch,
    Update,
    /// The UPDATES tab's switch.
    Look,
}

/// Decoded GDI+ bitmaps kept for the process's life.
struct Assets {
    background: usize,
    background_w: u32,
    background_h: u32,
    ataturk: usize,
    ataturk_w: u32,
    ataturk_h: u32,
    logo: usize,
    logo_w: u32,
    logo_h: u32,
}

static ASSETS: OnceLock<Assets> = OnceLock::new();

fn decode_bitmap(bytes: &[u8]) -> (usize, u32, u32) {
    // SAFETY: `SHCreateMemStream` copies `bytes` into an in-memory COM IStream;
    // GDI+ decodes the image and takes its own ref if needed, then we release ours.
    unsafe {
        let stream = SHCreateMemStream(bytes.as_ptr(), bytes.len() as u32);
        if stream.is_null() {
            return (0, 0, 0);
        }
        let mut bmp: *mut GpBitmap = null_mut();
        let ok = GdipCreateBitmapFromStream(stream, &mut bmp) == Ok && !bmp.is_null();
        let vtbl = *(stream as *const *const *const c_void);
        let release: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtbl.add(2));
        release(stream);
        if !ok {
            return (0, 0, 0);
        }
        let (mut w, mut h) = (0u32, 0u32);
        GdipGetImageWidth(bmp.cast(), &mut w);
        GdipGetImageHeight(bmp.cast(), &mut h);
        (bmp as usize, w, h)
    }
}

fn assets() -> &'static Assets {
    ASSETS.get_or_init(|| {
        let (background, background_w, background_h) = decode_bitmap(BACKGROUND_BYTES);
        let (ataturk, ataturk_w, ataturk_h) = decode_bitmap(ATATURK_BYTES);
        let (logo, logo_w, logo_h) = decode_bitmap(LOGO_BYTES);
        Assets { background, background_w, background_h, ataturk, ataturk_w, ataturk_h, logo, logo_w, logo_h }
    })
}

struct OpenDropdown {
    row: usize,
    popup_rect: [i32; 4],
    items: Vec<String>,
    selected: usize,
    hot_item: Option<usize>,
    scroll: usize,
}

impl OpenDropdown {
    fn visible_count(&self) -> usize {
        self.items.len().min(DROP_MAX_VISIBLE)
    }

    fn max_scroll(&self) -> usize {
        self.items.len().saturating_sub(self.visible_count())
    }

    fn item_at(&self, x: i32, y: i32) -> Option<usize> {
        let [px, py, pw, ph] = self.popup_rect;
        if !(px..px + pw).contains(&x) || !(py..py + ph).contains(&y) {
            return None;
        }
        let rel_y = y - (py + DROP_PAD);
        if rel_y < 0 {
            return None;
        }
        let idx = self.scroll + (rel_y / DROP_ITEM_H) as usize;
        (idx < self.items.len() && idx < self.scroll + self.visible_count()).then_some(idx)
    }

    fn contains(&self, x: i32, y: i32) -> bool {
        let [px, py, pw, ph] = self.popup_rect;
        (px..px + pw).contains(&x) && (py..py + ph).contains(&y)
    }
}

/// Menyoo DX12 in `bin`: its proxy in place, put aside, or not there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Menyoo {
    Missing,
    On,
    Off,
}

/// The package around the launcher.
struct Package {
    root: PathBuf,
    options: Ini,
    game: Ini,
    /// The launcher's own file.
    own: Ini,
    console_s: bool,
    game_dir: Option<PathBuf>,
    menyoo: Menyoo,
}

impl Package {
    /// The package folder: the launcher's own, or the one above it (`bin`).
    fn find() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        let here = exe.parent()?.to_path_buf();
        [Some(here.clone()), here.parent().map(Path::to_path_buf)].into_iter().flatten().find(|d| d.join("series-x.cmd").is_file())
    }

    fn load(root: PathBuf) -> Self {
        let options = Ini::load(&root.join("options.ini"));
        // The game's settings: the title folder that has them (7952987A).
        let data = root.join("data");
        let game_path = std::fs::read_dir(&data)
            .ok()
            .and_then(|dirs| dirs.flatten().map(|d| d.path().join("settings.ini")).find(|p| p.is_file()))
            .unwrap_or_else(|| data.join("7952987A").join("settings.ini"));
        // SAS 1.0 named Anti-Lag 2 `anti_lag`.
        let game = Ini::load(&game_path).renamed("anti_lag", "antilag2");
        let console_s = std::fs::read_to_string(root.join("launcher.ini")).is_ok_and(|t| t.trim().eq_ignore_ascii_case("s"));
        let game_dir = std::fs::read_to_string(root.join("game-dir.txt"))
            .ok()
            .map(|t| PathBuf::from(t.trim_start_matches('\u{feff}').lines().next().unwrap_or("").trim()))
            .filter(|d| d.join("game_scarlett_master.exe").is_file());
        let bin = root.join("bin");
        let menyoo = if bin.join("dxgi.dll").is_file() && bin.join("menyooStuff").is_dir() {
            Menyoo::On
        } else if bin.join("dxgi.dll.disabled").is_file() {
            Menyoo::Off
        } else {
            Menyoo::Missing
        };
        let own = Ini::load(&root.join("sas-launcher.ini"));
        Self { root, options, game, own, console_s, game_dir, menyoo }
    }

    /// How often Intel XeSS shows each frame, while it generates (options.ini
    /// has it: it is chosen at the game's start, not in its settings).
    fn xess(&self) -> Option<String> {
        self.options.get("xess_fg").filter(|v| matches!(v.as_str(), "2" | "3" | "4"))
    }

    /// The rows "Frame generation" and "Generated by", which XeSS shares with
    /// DLSS and FSR: what they show, in their own words.
    fn generation(&self) -> (String, String) {
        if let Some(times) = self.xess() {
            return (format!("{times}x"), XESS.to_owned());
        }
        let get = |key: &str, none: &str| self.game.get(key).unwrap_or_else(|| none.to_owned());
        let times = get(GENERATION, "off");
        // Switched off, XeSS stays the one chosen.
        let generator = if times == "off" && self.own.get(GENERATOR).as_deref() == Some(XESS) { XESS.to_owned() } else { get(GENERATOR, "default") };
        (times, generator)
    }

    /// Writes both, and an upscaler they can work with; whether that one changed.
    fn set_generation(&mut self, times: &str, generator: &str) -> std::io::Result<bool> {
        let xess = generator == XESS;
        self.game.set(GENERATION, times);
        // With XeSS, what generates if Intel's files do not come.
        self.game.set(GENERATOR, if xess { "default" } else { generator });
        let upscaler = times != "off" && self.game.get("upscaler").as_deref() == Some("off");
        if upscaler {
            self.game.set("upscaler", "default");
        }
        self.options.set("xess_fg", if xess { times.trim_end_matches('x') } else { "off" });
        self.game.save()?;
        self.options.save()?;
        if xess != (self.own.get(GENERATOR).as_deref() == Some(XESS)) {
            self.own.set(GENERATOR, if xess { XESS } else { "default" });
            self.own.save()?;
        }
        std::io::Result::Ok(upscaler)
    }

    /// The index of `row`'s current value.
    fn current(&self, row: &Row) -> usize {
        let value = match row.file {
            File::Game if row.key == GENERATION => Some(self.generation().0),
            File::Game if row.key == GENERATOR => Some(self.generation().1),
            File::Options if row.key == KBM => self
                .options
                .get(KBM)
                .or_else(|| (self.options.get("darner_mouse").as_deref() == Some("on")).then(|| "darner".to_owned())),
            File::Options => self.options.get(row.key),
            File::Game => self.game.get(row.key),
            File::Launcher => self.own.get(row.key),
            File::Console => Some(if self.console_s { "s" } else { "x" }.to_owned()),
            File::Menyoo => Some(if self.menyoo == Menyoo::On { "on" } else { "off" }.to_owned()),
        };
        value.and_then(|v| row.values.iter().position(|(_, w)| w.eq_ignore_ascii_case(&v))).unwrap_or(row.fallback)
    }

    /// Sets `row` to its value `at` and writes its file; what to say.
    fn set(&mut self, row: &Row, at: usize) -> String {
        let Some(&(shown, value)) = row.values.get(at) else { return String::new() };
        let written = match row.file {
            File::Game if row.key == GENERATION || row.key == GENERATOR => {
                let (times, generator) = self.generation();
                // XeSS chosen is XeSS wanted: it goes on with it.
                let (times, generator) = match value {
                    _ if row.key == GENERATION => (value, generator.as_str()),
                    XESS if times == "off" => ("2x", value),
                    _ => (times.as_str(), value),
                };
                let (times, generator) = (times.to_owned(), generator.to_owned());
                self.set_generation(&times, &generator).map(|upscaler| {
                    let more = if upscaler { "; the upscaler is now Automatic, which it needs" } else { "" };
                    let on = if row.key == GENERATOR && value == XESS { format!("{times}, ") } else { String::new() };
                    format!("{on}for the next start{more}")
                })
            }
            File::Options => {
                self.options.set(row.key, value);
                if row.key == KBM {
                    self.options.set("darner_mouse", if value == "darner" { "on" } else { "off" });
                }
                self.options.save().map(|()| "options.ini".to_owned())
            }
            File::Game => {
                self.game.set(row.key, value);
                self.game.save().map(|()| "the game's settings.ini".to_owned())
            }
            File::Launcher => {
                self.own.set(row.key, value);
                self.own.save().map(|()| "sas-launcher.ini".to_owned())
            }
            File::Console => {
                self.console_s = value == "s";
                std::fs::write(self.root.join("launcher.ini"), format!("{value}\r\n")).map(|()| "launcher.ini".to_owned())
            }
            File::Menyoo => {
                let bin = self.root.join("bin");
                let (on, off) = (bin.join("dxgi.dll"), bin.join("dxgi.dll.disabled"));
                let moved = match (self.menyoo, value) {
                    (Menyoo::Missing, _) => return "Menyoo DX12 is not in bin: put its files there first.".to_owned(),
                    (Menyoo::Off, "on") => std::fs::rename(&off, &on),
                    (Menyoo::On, "off") => std::fs::rename(&on, &off),
                    _ => std::io::Result::Ok(()),
                };
                moved.map(|()| {
                    self.menyoo = if value == "on" { Menyoo::On } else { Menyoo::Off };
                    "bin".to_owned()
                })
            }
        };
        match written {
            std::io::Result::Ok(how) if row.key == GENERATION || row.key == GENERATOR => format!("{}: {shown}  (saved, {how})", row.label),
            std::io::Result::Ok(file) => format!("{}: {shown}  (saved to {file})", row.label),
            Err(e) => format!("{}: not saved ({e})", row.label),
        }
    }

    /// Sets `rows` back to their defaults: how many changed, and what was
    /// said of one that could not be.
    fn reset(&mut self, rows: &[Row]) -> (usize, Option<String>) {
        let (mut changed, mut failed) = (0, None);
        for row in rows {
            if (row.file == File::Menyoo && self.menyoo == Menyoo::Missing) || self.current(row) == row.fallback {
                continue;
            }
            let text = self.set(row, row.fallback);
            if self.current(row) == row.fallback {
                changed += 1;
            } else {
                failed = Some(text);
            }
        }
        (changed, failed)
    }

    fn shown(&self, row: &Row) -> &'static str {
        row.values.get(self.current(row)).map_or("", |v| v.0)
    }
}

/// A newer version, from its being found to the launcher's new start.
enum Update {
    NotAsked,
    Asking,
    /// There is none.
    Newest,
    /// GitHub could not be asked: why.
    NoAnswer(String),
    /// It is out.
    Ready(Release),
    /// It comes: the bytes so far.
    Loading(Release, u64),
    /// The package's files are being replaced: the launcher must not close.
    Installing,
}

struct State {
    tab: Tab,
    page: usize,
    hot: Option<Hot>,
    /// The row the help panel tells of.
    selected: Option<usize>,
    /// The page's first row shown.
    scroll: usize,
    open: Option<OpenDropdown>,
    status: String,
    package: Option<Package>,
    update: Update,
    /// What the versions after this one changed.
    news: Vec<update::Notes>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static DPI: AtomicU32 = AtomicU32::new(96);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).as_mut().map(f)
}

fn px(v: i32) -> i32 {
    v * DPI.load(Ordering::Relaxed) as i32 / 96
}

fn colour(rgb: u32) -> COLORREF {
    ((rgb & 0xff) << 16) | (rgb & 0xff00) | ((rgb >> 16) & 0xff)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn inside(at: [i32; 4], x: i32, y: i32) -> bool {
    x >= at[0] && x < at[0] + at[2] && y >= at[1] && y < at[1] + at[3]
}

/// Row `i` of a page scrolled to `scroll` (above or below the page when
/// it is not shown).
fn row_rect(i: usize, scroll: usize) -> [i32; 4] {
    [ROW_X, ROW_Y + (i as i32 - scroll as i32) * ROW_H, ROW_W, ROW_H]
}

/// The rows of the page shown now.
fn shown_rows(s: &State) -> std::ops::Range<usize> {
    let len = pages()[s.page].rows.len();
    s.scroll.min(len)..(s.scroll + VISIBLE).min(len)
}

fn rail_rect(i: usize) -> [i32; 4] {
    [0, RAIL_Y + i as i32 * RAIL_H, 226, RAIL_H]
}

fn is_switch(row: &Row) -> bool {
    row.values == OFF_ON
}

struct Canvas {
    graphics: *mut GpGraphics,
    dc: HDC,
}

impl Canvas {
    fn path(&self, at: [i32; 4], radius: i32, f: impl FnOnce(*mut GpPath)) {
        let [x, y, w, h] = at.map(|v| px(v) as f32);
        let r = (px(radius) as f32).min(w / 2.0).min(h / 2.0);
        let mut path = null_mut();
        // SAFETY: a path of ours, closed, used and released.
        unsafe {
            GdipCreatePath(FillModeAlternate, &mut path);
            if r <= 0.5 {
                GdipAddPathRectangle(path, x, y, w, h);
            } else {
                let d = r * 2.0;
                GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
                GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
                GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
                GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
                GdipClosePathFigure(path);
            }
            f(path);
            GdipDeletePath(path);
        }
    }

    fn fill_rect_argb(&self, at: [i32; 4], argb: u32) {
        let [x, y, w, h] = at.map(|v| px(v) as f32);
        let mut brush = null_mut();
        // SAFETY: a brush of ours on a live canvas.
        unsafe {
            GdipCreateSolidFill(argb, &mut brush);
            GdipFillRectangle(self.graphics, brush.cast(), x, y, w, h);
            GdipDeleteBrush(brush.cast());
        }
    }

    fn round_argb(&self, at: [i32; 4], radius: i32, argb: u32) {
        self.path(at, radius, |path| {
            let mut brush = null_mut();
            // SAFETY: a brush of ours on a live canvas.
            unsafe {
                GdipCreateSolidFill(argb, &mut brush);
                GdipFillPath(self.graphics, brush.cast(), path);
                GdipDeleteBrush(brush.cast());
            }
        });
    }

    fn stroke_round_argb(&self, at: [i32; 4], radius: i32, width: f32, argb: u32) {
        self.path(at, radius, |path| {
            let mut pen = null_mut();
            // SAFETY: a pen of ours on a live canvas.
            unsafe {
                GdipCreatePen1(argb, width * DPI.load(Ordering::Relaxed) as f32 / 96.0, UnitPixel, &mut pen);
                GdipDrawPath(self.graphics, pen, path);
                GdipDeletePen(pen);
            }
        });
    }

    fn line_argb(&self, x1: i32, y1: i32, x2: i32, y2: i32, width: f32, argb: u32) {
        let mut pen = null_mut();
        // SAFETY: a pen of ours on a live canvas.
        unsafe {
            GdipCreatePen1(argb, width * DPI.load(Ordering::Relaxed) as f32 / 96.0, UnitPixel, &mut pen);
            GdipDrawLine(self.graphics, pen, px(x1) as f32, px(y1) as f32, px(x2) as f32, px(y2) as f32);
            GdipDeletePen(pen);
        }
    }

    fn gradient_v_argb(&self, at: [i32; 4], top: u32, bottom: u32) {
        let [x, y, w, h] = at.map(|v| px(v) as f32);
        let (from, to) = (PointF { X: x, Y: y - 0.5 }, PointF { X: x, Y: y + h + 0.5 });
        let mut brush = null_mut();
        // SAFETY: a brush of ours on a live canvas.
        unsafe {
            GdipCreateLineBrush(&from, &to, top, bottom, WrapModeTileFlipXY, &mut brush);
            GdipFillRectangle(self.graphics, brush.cast(), x, y, w, h);
            GdipDeleteBrush(brush.cast());
        }
    }

    fn gradient_h_argb(&self, at: [i32; 4], left: u32, right: u32) {
        let [x, y, w, h] = at.map(|v| px(v) as f32);
        let (from, to) = (PointF { X: x - 0.5, Y: y }, PointF { X: x + w + 0.5, Y: y });
        let mut brush = null_mut();
        // SAFETY: a brush of ours on a live canvas.
        unsafe {
            GdipCreateLineBrush(&from, &to, left, right, WrapModeTileFlipXY, &mut brush);
            GdipFillRectangle(self.graphics, brush.cast(), x, y, w, h);
            GdipDeleteBrush(brush.cast());
        }
    }

    fn triangle_argb(&self, pts: [(f32, f32); 3], argb: u32) {
        let scale = DPI.load(Ordering::Relaxed) as f32 / 96.0;
        let poly = pts.map(|(x, y)| PointF { X: x * scale, Y: y * scale });
        let mut brush = null_mut();
        // SAFETY: a 3-point polygon on a live canvas.
        unsafe {
            GdipCreateSolidFill(argb, &mut brush);
            GdipFillPolygon(self.graphics, brush.cast(), poly.as_ptr(), 3, FillModeAlternate);
            GdipDeleteBrush(brush.cast());
        }
    }

    /// A sharp matte panel with a 1px hairline border.
    fn slate_panel(&self, at: [i32; 4], fill: u32, border: u32) {
        self.round_argb(at, 2, fill);
        self.stroke_round_argb(at, 2, 1.0, border);
    }

    fn image(&self, bitmap: usize, at: [i32; 4]) {
        if bitmap == 0 {
            return;
        }
        let [x, y, w, h] = at.map(px);
        // SAFETY: a process-lifetime GpBitmap drawn onto a live GpGraphics.
        unsafe {
            GdipDrawImageRectI(self.graphics, bitmap as *mut GpImage, x, y, w, h);
        }
    }

    /// The height of `text` broken into lines of width `w`.
    fn text_height(&self, text: &str, w: i32, size: i32, weight: i32) -> i32 {
        let mut rect = RECT { left: 0, top: 0, right: px(w), bottom: 0 };
        let mut line = wide(text);
        line.pop();
        // SAFETY: a font of ours, restored and deleted; `line` has `line.len()` UTF-16 units.
        unsafe {
            let font = CreateFontW(-px(size), 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
            let old = SelectObject(self.dc, font);
            DrawTextW(self.dc, line.as_mut_ptr(), line.len() as i32, &mut rect, DT_WORDBREAK | DT_NOPREFIX | DT_CALCRECT);
            SelectObject(self.dc, old);
            DeleteObject(font);
        }
        let dpi = DPI.load(Ordering::Relaxed) as i32;
        (rect.bottom * 96 + dpi - 1) / dpi
    }

    fn text(&self, text: &str, at: [i32; 4], size: i32, weight: i32, rgb: u32, format: DRAW_TEXT_FORMAT) {
        let [x, y, w, h] = at.map(px);
        let mut rect = RECT { left: x, top: y, right: x + w, bottom: y + h };
        let mut line = wide(text);
        line.pop();
        // SAFETY: a font of ours, restored and deleted; `line` has `line.len()` UTF-16 units.
        unsafe {
            let font = CreateFontW(-px(size), 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
            let old = SelectObject(self.dc, font);
            SetTextColor(self.dc, colour(rgb));
            DrawTextW(self.dc, line.as_mut_ptr(), line.len() as i32, &mut rect, format | DT_NOPREFIX);
            SelectObject(self.dc, old);
            DeleteObject(font);
        }
    }
}

const LINE: DRAW_TEXT_FORMAT = DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS;

fn draw_top_bar(c: &Canvas, s: &State) {
    c.fill_rect_argb([0, 0, WIDTH, TOP_H], TOP_BAR_ARGB);
    c.line_argb(0, TOP_H, WIDTH, TOP_H, 1.0, HAIRLINE_ARGB);
    c.fill_rect_argb([18, 15, 3, 16], 0xff00_0000 | ACCENT);
    c.text("SAS LAUNCHER", [30, 0, 116, TOP_H], 13, 700, INK, LINE);
    c.text(concat!("v", env!("CARGO_PKG_VERSION")), [146, 1, 44, TOP_H], 10, 600, FAINT, LINE);
    c.line_argb(192, 0, 192, TOP_H, 1.0, HAIRLINE_SOFT_ARGB);
    for (tab, label, at) in TABS {
        let hot = s.hot == Some(Hot::Tab(tab));
        if s.tab == tab {
            c.fill_rect_argb(at, 0xff14171e);
            c.fill_rect_argb([at[0], at[1] + at[3] - 2, at[2], 2], 0xff00_0000 | ACCENT);
            c.text(label, at, 12, 700, INK, LINE | DT_CENTER);
        } else {
            if hot {
                c.fill_rect_argb(at, 0xff12151c);
            }
            c.text(label, at, 12, 600, if hot { INK } else { DIM }, LINE | DT_CENTER);
        }
        // A newer version is out.
        if tab == Tab::Updates && matches!(s.update, Update::Ready(_)) {
            c.round_argb([at[0] + at[2] - 22, 15, 8, 8], 4, 0xff00_0000 | ACCENT);
        }
        c.line_argb(at[0] + at[2], 0, at[0] + at[2], TOP_H, 1.0, HAIRLINE_SOFT_ARGB);
    }
    c.text("KEYBOARD & MOUSE  \u{00b7}  LARP-AMD", [700, 0, 350, TOP_H], 10, 700, FAINT, LINE | DT_RIGHT);
    for (hot_kind, at, label) in [(Hot::Minimize, MINIMIZE, "\u{2014}"), (Hot::Close, CLOSE, "\u{2715}")] {
        let hot = s.hot == Some(hot_kind);
        c.line_argb(at[0], 0, at[0], TOP_H, 1.0, HAIRLINE_SOFT_ARGB);
        if hot {
            c.fill_rect_argb(at, if hot_kind == Hot::Close { 0xff00_0000 | CLOSE_HOT } else { 0xff1b1f27 });
        }
        c.text(label, at, 13, 600, if hot { 0xffffff } else { DIM }, LINE | DT_CENTER);
    }
}

/// What the LAUNCH button says and whether it starts the game.
fn launch_state(s: &State) -> (&'static str, bool) {
    match &s.package {
        _ if matches!(s.update, Update::Loading(..) | Update::Installing) => ("UPDATING", false),
        None => ("NOT IN PACKAGE", false),
        Some(p) if p.game_dir.is_none() => ("SET GAME FOLDER", true),
        Some(_) => ("LAUNCH", true),
    }
}

fn draw_dock(c: &Canvas, s: &State) {
    c.fill_rect_argb([0, DOCK_Y, WIDTH, DOCK_H], DOCK_BAR_ARGB);
    c.line_argb(0, DOCK_Y, WIDTH, DOCK_Y, 1.0, HAIRLINE_ARGB);
    let (headline, col) = match &s.package {
        None => ("Put the SAS launcher in the larp-amd-fix package's folder (next to series-x.cmd).".to_owned(), AMBER),
        Some(p) => match &p.game_dir {
            None => ("The game's folder is not set: SET GAME FOLDER names it (game-dir.txt).".to_owned(), AMBER),
            Some(d) => (format!("Game: {}", d.display()), GOOD),
        },
    };
    c.fill_rect_argb([24, DOCK_Y + 22, 3, 32], 0xff00_0000 | col);
    c.text(&headline, [38, DOCK_Y + 14, 830, 22], 12, 600, INK, LINE);
    c.text(&s.status, [38, DOCK_Y + 38, 830, 20], 11, 400, SUBTEXT, LINE);

    let (label, on) = launch_state(s);
    let hot = on && s.hot == Some(Hot::Launch);
    if on {
        c.round_argb(LAUNCH, 2, 0xff00_0000 | if hot { ACCENT_HOT } else { ACCENT });
        if label == "LAUNCH" {
            let tx = LAUNCH[0] as f32 + 64.0;
            let ty = LAUNCH[1] as f32 + LAUNCH[3] as f32 * 0.5;
            c.triangle_argb([(tx, ty - 6.0), (tx, ty + 6.0), (tx + 10.0, ty)], 0xff00_0000 | INK_DARK);
            c.text(label, [LAUNCH[0] + 16, LAUNCH[1], LAUNCH[2] - 16, LAUNCH[3]], 15, 800, INK_DARK, LINE | DT_CENTER);
        } else {
            c.text(label, LAUNCH, 13, 700, INK_DARK, LINE | DT_CENTER);
        }
    } else {
        c.slate_panel(LAUNCH, PANEL_BG_ARGB, HAIRLINE_ARGB);
        c.text(label, LAUNCH, 13, 700, FAINT, LINE | DT_CENTER);
    }
}

fn draw_play(c: &Canvas, s: &State, a: &Assets) {
    // The badge on black, right of the emblem; its photo's edges faded out.
    c.fill_rect_argb([0, TOP_H, WIDTH, STRIP_Y - TOP_H], 0xff000000);
    if a.background != 0 && a.background_w > 0 {
        let h = 404;
        let w = (a.background_w as f64 * h as f64 / a.background_h as f64).round() as i32;
        let at = [700 - w / 2, TOP_H + 14, w, h];
        c.image(a.background, at);
        let fade = 70;
        c.gradient_h_argb([at[0], at[1], fade, h], 0xff000000, 0x00000000);
        c.gradient_h_argb([at[0] + w - fade, at[1], fade, h], 0x00000000, 0xff000000);
        c.gradient_v_argb([at[0], at[1], w, fade], 0xff000000, 0x00000000);
        c.gradient_v_argb([at[0], at[1] + h - fade, w, fade], 0x00000000, 0xff000000);
    }
    // Mustafa Kemal Atatürk, small in the top right corner.
    if a.ataturk != 0 && a.ataturk_h > 0 {
        let w = (a.ataturk_w as f64 * ATATURK_H as f64 / a.ataturk_h as f64).round() as i32;
        c.image(a.ataturk, [ATATURK_RIGHT - w, ATATURK_TOP, w, ATATURK_H]);
    }

    // The SAS emblem on the left, out of the portrait's way.
    let (lx, ly) = (34, 72);
    let max_h = STRIP_Y - 76 - ly;
    let (draw_w, draw_h) = if a.logo_w > 0 && a.logo_h > 0 {
        let mut w = 250i32;
        let mut h = ((a.logo_h as f64 * w as f64) / a.logo_w as f64).round() as i32;
        if h > max_h {
            h = max_h;
            w = ((a.logo_w as f64 * h as f64) / a.logo_h as f64).round() as i32;
        }
        (w, h)
    } else {
        (250, 146)
    };
    c.image(a.logo, [lx + (250 - draw_w) / 2, ly, draw_w, draw_h]);
    c.text("KEYBOARD & MOUSE FOR LARP-AMD", [lx + 4, ly + draw_h + 10, 320, 18], 11, 700, INK, LINE);
    c.text("F7 MENYOO  \u{00b7}  F10 SETTINGS  \u{00b7}  V FIRST PERSON", [lx + 4, ly + draw_h + 28, 320, 18], 10, 600, SUBTEXT, LINE);

    // The summary strip.
    c.fill_rect_argb([0, STRIP_Y, WIDTH, DOCK_Y - STRIP_Y], 0xf00d0e12);
    c.line_argb(0, STRIP_Y, WIDTH, STRIP_Y, 1.0, 0xff272b34);
    let cells: [(&str, String, String, &str); 4] = match &s.package {
        Some(p) => {
            let get = |rows: &[Row], key: &str| rows.iter().find(|r| r.key == key).map_or("", |r| p.shown(r));
            let upscaler = get(UPSCALING, "upscaler");
            let fg = get(UPSCALING, "frame_generation");
            let mouse = larp_core::controls::Controls::load().mouse;
            [
                ("CONSOLE", get(DISPLAY, "console").to_owned(), "Click to switch".to_owned(), "Switch \u{203a}"),
                (
                    "DISPLAY",
                    format!("{} fps cap", get(DISPLAY, "frame_rate").split(' ').next().unwrap_or("")),
                    format!("{}  \u{00b7}  {}", if get(DISPLAY, "borderless") == "On" { "Borderless" } else { "Windowed" }, get(DISPLAY, "resolution")),
                    "Configure \u{203a}",
                ),
                (
                    "UPSCALING",
                    format!("{upscaler}  \u{00b7}  {}", get(UPSCALING, "upscaler_mode")),
                    if fg == "Off" { "Frame generation off".to_owned() } else if p.xess().is_some() { format!("Frame generation {fg} (XeSS)") } else { format!("Frame generation {fg}") },
                    "Configure \u{203a}",
                ),
                (
                    "KEYBOARD & MOUSE",
                    format!("Camera {:.2}  \u{00b7}  Aim {:.2}", mouse.look, mouse.aim),
                    format!("Scope {:.2}  \u{00b7}  Vehicle {:.2}", mouse.scope, mouse.vehicle),
                    "Keys \u{203a}",
                ),
            ]
        }
        None => std::array::from_fn(|_| ("", String::new(), String::new(), "")),
    };
    for (i, (title, line, sub, link)) in cells.iter().enumerate() {
        let at = CELLS[i];
        let hot = s.hot == Some(Hot::Cell(i));
        if hot {
            c.fill_rect_argb([at[0] + 1, at[1] + 1, at[2] - 2, at[3] - 2], 0xff14171f);
        }
        c.text(title, [at[0] + 22, at[1] + 14, 170, 16], 10, 700, DIM, LINE);
        c.text(link, [at[0] + at[2] - 106, at[1] + 14, 84, 16], 11, 600, if hot { ACCENT_HOT } else { FAINT }, LINE | DT_RIGHT);
        c.text(line, [at[0] + 22, at[1] + 36, at[2] - 40, 22], 14, 700, INK, LINE);
        c.text(sub, [at[0] + 22, at[1] + 61, at[2] - 40, 18], 11, 400, DIM, LINE);
        if i > 0 {
            c.line_argb(at[0], STRIP_Y, at[0], DOCK_Y, 1.0, HAIRLINE_ARGB);
        }
    }
}

/// An OFF / ON switch; `on`: it can be used.
fn switch(c: &Canvas, seg: [i32; 4], set: bool, on: bool, hot: bool) {
    let (half, seg_h) = (seg[2] / 2, seg[3]);
    let border = if !on { HAIRLINE_SOFT_ARGB } else if hot { BORDER_HOT_ARGB } else { BORDER_CRISP_ARGB };
    c.slate_panel(seg, INPUT_BG_ARGB, border);
    if set {
        c.fill_rect_argb([seg[0] + half, seg[1] + 1, half - 1, seg_h - 2], if on { 0xff00_0000 | ACCENT } else { 0xff2a2d35 });
    } else {
        c.fill_rect_argb([seg[0] + 1, seg[1] + 1, half - 1, seg_h - 2], if on { 0xff222733 } else { 0xff161922 });
    }
    c.line_argb(seg[0] + half, seg[1] + 1, seg[0] + half, seg[1] + seg_h - 1, 1.0, HAIRLINE_ARGB);
    c.text("OFF", [seg[0], seg[1], half, seg_h], 10, 700, if on && !set { INK } else { FAINT }, LINE | DT_CENTER);
    c.text("ON", [seg[0] + half, seg[1], half, seg_h], 10, 700, if on && set { INK_DARK } else { FAINT }, LINE | DT_CENTER);
}

fn draw_row(c: &Canvas, s: &State, i: usize, row: &Row) {
    let [x, y, w, h] = row_rect(i, s.scroll);
    let p = s.package.as_ref();
    let on = p.is_some() && !(row.file == File::Menyoo && p.is_some_and(|p| p.menyoo == Menyoo::Missing));
    let open = s.open.as_ref().is_some_and(|d| d.row == i);
    let hot = s.hot == Some(Hot::Row(i));
    if (hot || open) && on {
        c.fill_rect_argb([x - 8, y, w + 16, h], PANEL_BG_ARGB);
    }
    c.line_argb(x, y + h, x + w, y + h, 1.0, HAIRLINE_SOFT_ARGB);
    let fg = if !on { FAINT } else if hot || open { 0xffffff } else { INK };
    c.text(row.label, [x + 2, y + 6, w - BOX_W - 20, 20], 13, 600, fg, LINE);
    let sub = if row.file == File::Menyoo && !on { "Not in bin: put Menyoo DX12's files there to use it." } else { row.sub };
    c.text(sub, [x + 2, y + 27, w - BOX_W - 20, 18], 11, 400, if on { DIM } else { FAINT }, LINE);
    let current = p.map_or(row.fallback, |p| p.current(row));
    if is_switch(row) {
        switch(c, [x + w - 96, y + (h - 26) / 2, 96, 26], current == 1, on, hot);
    } else {
        let bx = [x + w - BOX_W, y + (h - 30) / 2, BOX_W, 30];
        let bg = if !on {
            0xff0d0f14
        } else if open || hot {
            PANEL_HOVER_ARGB
        } else {
            INPUT_BG_ARGB
        };
        let border = if !on {
            HAIRLINE_SOFT_ARGB
        } else if open {
            0xff00_0000 | ACCENT
        } else if hot {
            BORDER_HOT_ARGB
        } else {
            BORDER_CRISP_ARGB
        };
        c.slate_panel(bx, bg, border);
        let value = row.values.get(current).map_or("", |v| v.0);
        c.text(value, [bx[0] + 10, bx[1], bx[2] - 32, bx[3]], 12, 600, if on { INK } else { FAINT }, LINE);
        c.text(
            if open { "\u{25b4}" } else { "\u{25be}" },
            [bx[0] + bx[2] - 24, bx[1], 18, bx[3]],
            12,
            700,
            if !on { FAINT } else if open || hot { ACCENT } else { DIM },
            LINE | DT_CENTER,
        );
    }
}

fn draw_settings(c: &Canvas, s: &State) {
    c.fill_rect_argb([0, TOP_H, WIDTH, DOCK_Y - TOP_H], STAGE_BG_ARGB);
    c.fill_rect_argb([0, TOP_H, 226, DOCK_Y - TOP_H], SIDEBAR_BG_ARGB);
    c.line_argb(226, TOP_H, 226, DOCK_Y, 1.0, HAIRLINE_ARGB);
    c.text("SETTINGS", [20, 62, 186, 16], 10, 700, FAINT, LINE);
    for (i, page) in pages().iter().enumerate() {
        let title = page.title;
        let at = rail_rect(i);
        let hot = s.hot == Some(Hot::Page(i));
        if s.page == i {
            c.fill_rect_argb(at, 0xff151922);
            c.fill_rect_argb([at[0], at[1], 2, at[3]], 0xff00_0000 | ACCENT);
            c.text(title, [at[0] + 20, at[1], at[2] - 30, at[3]], 13, 600, INK, LINE);
        } else {
            if hot {
                c.fill_rect_argb(at, 0xff12151c);
            }
            c.text(title, [at[0] + 20, at[1], at[2] - 30, at[3]], 13, 400, if hot { INK } else { SUBTEXT }, LINE);
        }
    }

    // The help of the row under the pointer (or the last one).
    let rows = &pages()[s.page].rows;
    let help_y = RAIL_Y + pages().len() as i32 * RAIL_H + 18;
    c.line_argb(20, help_y - 8, 206, help_y - 8, 1.0, HAIRLINE_ARGB);
    if let Some(row) = s.selected.and_then(|i| rows.get(i)) {
        c.fill_rect_argb([20, help_y + 3, 2, 12], 0xff00_0000 | ACCENT);
        c.text(&row.label.to_ascii_uppercase(), [28, help_y, 178, 18], 10, 700, ACCENT, LINE);
        c.text(row.help, [20, help_y + 24, 186, 512 - help_y - 30], 11, 400, SUBTEXT, DT_WORDBREAK | DT_END_ELLIPSIS);
        let file = match row.file {
            File::Options => "options.ini",
            File::Game => "settings.ini (also F10 in game)",
            File::Console => "launcher.ini",
            File::Launcher => "sas-launcher.ini",
            File::Menyoo => "bin\\dxgi.dll",
        };
        c.line_argb(20, 512, 206, 512, 1.0, HAIRLINE_SOFT_ARGB);
        c.text("FILE", [20, 520, 186, 16], 10, 700, FAINT, LINE);
        c.text(file, [20, 536, 186, 18], 11, 600, GOOD, LINE);
    }

    c.text(&pages()[s.page].title.to_ascii_uppercase(), [ROW_X, 62, 400, 22], 12, 700, ACCENT, LINE);
    c.text(pages()[s.page].note, [560, 62, 404, 22], 11, 400, DIM, LINE | DT_RIGHT);
    if s.package.is_some() {
        let hot = s.hot == Some(Hot::ResetPage);
        c.slate_panel(RESET_PAGE, if hot { PANEL_HOVER_ARGB } else { PANEL_BG_ARGB }, if hot { BORDER_HOT_ARGB } else { BORDER_CRISP_ARGB });
        c.text("RESET SETTINGS", RESET_PAGE, 10, 700, if hot { 0xffffff } else { SUBTEXT }, LINE | DT_CENTER);
    }
    for i in shown_rows(s) {
        draw_row(c, s, i, &rows[i]);
    }
    if rows.len() > VISIBLE {
        // Where the shown rows are among all of the page's.
        let track = [ROW_X + ROW_W + 14, ROW_Y + 4, 3, VISIBLE as i32 * ROW_H - 8];
        c.fill_rect_argb(track, 0xff1a1d25);
        let thumb_h = (track[3] as f64 * VISIBLE as f64 / rows.len() as f64).round() as i32;
        let max = (rows.len() - VISIBLE) as f64;
        let thumb_y = track[1] + ((track[3] - thumb_h) as f64 * s.scroll as f64 / max).round() as i32;
        c.fill_rect_argb([track[0], thumb_y, 3, thumb_h], 0xff00_0000 | ACCENT);
    }
    if s.page == BUTTONS_PAGE {
        for (i, (label, at)) in BUTTONS.iter().enumerate() {
            let on = s.package.is_some();
            let hot = on && s.hot == Some(Hot::Button(i));
            let (fill, border, fg) = if !on {
                (0xff0d0f14, HAIRLINE_SOFT_ARGB, FAINT)
            } else if hot {
                (PANEL_HOVER_ARGB, BORDER_HOT_ARGB, 0xffffff)
            } else {
                (PANEL_BG_ARGB, BORDER_CRISP_ARGB, INK)
            };
            c.slate_panel(*at, fill, border);
            c.text(label, *at, 11, 700, fg, LINE | DT_CENTER);
        }
    }
}

fn draw_dropdown_popup(c: &Canvas, d: &OpenDropdown) {
    let shadow = [d.popup_rect[0] - 1, d.popup_rect[1] + 3, d.popup_rect[2] + 2, d.popup_rect[3] + 3];
    c.round_argb(shadow, 2, 0x80050608);
    c.slate_panel(d.popup_rect, DROPDOWN_BG_ARGB, 0xff00_0000 | ACCENT);
    let vis = d.visible_count();
    for row_i in 0..vis {
        let idx = d.scroll + row_i;
        let Some(label) = d.items.get(idx) else { break };
        let item_rect = [d.popup_rect[0] + 4, d.popup_rect[1] + DROP_PAD + row_i as i32 * DROP_ITEM_H, d.popup_rect[2] - 8, DROP_ITEM_H - 2];
        let is_sel = idx == d.selected;
        let is_hot = d.hot_item == Some(idx);
        if is_hot {
            c.fill_rect_argb(item_rect, 0xff1e2432);
        } else if is_sel {
            c.fill_rect_argb(item_rect, 0xff171b24);
        }
        if is_sel {
            c.fill_rect_argb([item_rect[0], item_rect[1] + 3, 2, item_rect[3] - 6], 0xff00_0000 | ACCENT);
        }
        let fg = if is_hot || is_sel { INK } else { SUBTEXT };
        c.text(label, [item_rect[0] + 12, item_rect[1], item_rect[2] - 20, item_rect[3]], 12, if is_sel { 700 } else { 400 }, fg, LINE);
    }
    if d.items.len() > vis {
        let track_x = d.popup_rect[0] + d.popup_rect[2] - 4;
        let track_y = d.popup_rect[1] + DROP_PAD;
        let track_h = d.popup_rect[3] - DROP_PAD * 2;
        let thumb_h = ((track_h as f64 * vis as f64) / d.items.len() as f64).round().max(18.0) as i32;
        let max_s = d.max_scroll().max(1);
        let thumb_y = track_y + ((track_h - thumb_h) as f64 * d.scroll as f64 / max_s as f64).round() as i32;
        c.fill_rect_argb([track_x, thumb_y, 2, thumb_h], 0xff5a6375);
    }
}

fn draw(c: &Canvas, s: &State) {
    let a = assets();
    c.fill_rect_argb([0, 0, WIDTH, HEIGHT], 0xff00_0000 | STAGE_RGB);
    match s.tab {
        Tab::Play => draw_play(c, s, a),
        Tab::Settings => draw_settings(c, s),
        Tab::Controls => controls_tab::draw(c),
        Tab::Updates => updates_tab::draw(c, s),
    }
    draw_dock(c, s);
    draw_top_bar(c, s);
    if let Some(drop) = &s.open {
        draw_dropdown_popup(c, drop);
    }
    c.stroke_round_argb([0, 0, WIDTH - 1, HEIGHT - 1], 0, 1.0, 0xff292d36);
}

/// The whole window into `memory`.
fn picture(memory: HDC, s: &State) {
    // SAFETY: a live device context with room for the window; a brush and a canvas of ours.
    unsafe {
        let night = CreateSolidBrush(colour(NIGHT_RGB));
        FillRect(memory, &RECT { left: 0, top: 0, right: px(WIDTH), bottom: px(HEIGHT) }, night);
        DeleteObject(night);
        SetBkMode(memory, TRANSPARENT as i32);
        let mut graphics = null_mut();
        if GdipCreateFromHDC(memory, &mut graphics) == Ok {
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
            draw(&Canvas { graphics, dc: memory }, s);
            GdipDeleteGraphics(graphics);
        }
    }
}

fn paint(window: HWND) {
    let mut p = PAINTSTRUCT::default();
    // SAFETY: one off-screen painting of our window, blitted once (no flicker).
    unsafe {
        let dc = BeginPaint(window, &mut p);
        let (w, h) = (px(WIDTH), px(HEIGHT));
        let memory = CreateCompatibleDC(dc);
        let bitmap = CreateCompatibleBitmap(dc, w, h);
        let old = SelectObject(memory, bitmap);
        with(|s| picture(memory, s));
        BitBlt(dc, 0, 0, w, h, memory, 0, 0, SRCCOPY);
        SelectObject(memory, old);
        DeleteObject(bitmap);
        DeleteDC(memory);
        EndPaint(window, &p);
    }
}

fn again(window: HWND) {
    // SAFETY: our window.
    unsafe { InvalidateRect(window, null(), 0) };
}

fn status(window: HWND, text: &str) {
    with(|s| s.status = text.to_owned());
    again(window);
}

fn say(window: HWND, text: &str) {
    // SAFETY: NUL-terminated texts.
    unsafe { MessageBoxW(window, wide(text).as_ptr(), wide("SAS launcher").as_ptr(), MB_OK | MB_ICONWARNING) };
}

fn under(s: &State, x: i32, y: i32) -> Option<Hot> {
    if let Some((tab, _, _)) = TABS.iter().find(|(_, _, at)| inside(*at, x, y)) {
        return Some(Hot::Tab(*tab));
    }
    if inside(MINIMIZE, x, y) {
        return Some(Hot::Minimize);
    }
    if inside(CLOSE, x, y) {
        return Some(Hot::Close);
    }
    if inside(LAUNCH, x, y) && launch_state(s).1 {
        return Some(Hot::Launch);
    }
    match s.tab {
        Tab::Play if s.package.is_some() => (0..CELLS.len()).find(|&i| inside(CELLS[i], x, y)).map(Hot::Cell),
        Tab::Settings => {
            if let Some(i) = (0..pages().len()).find(|&i| inside(rail_rect(i), x, y)) {
                return Some(Hot::Page(i));
            }
            s.package.as_ref()?;
            if inside(RESET_PAGE, x, y) {
                return Some(Hot::ResetPage);
            }
            if s.page == BUTTONS_PAGE
                && let Some(i) = (0..BUTTONS.len()).find(|&i| inside(BUTTONS[i].1, x, y))
            {
                return Some(Hot::Button(i));
            }
            shown_rows(s).find(|&i| inside(row_rect(i, s.scroll), x, y)).map(Hot::Row)
        }
        Tab::Updates => updates_tab::under(s, x, y),
        _ => None,
    }
}

fn switch_tab(window: HWND, tab: Tab) {
    with(|s| {
        s.tab = tab;
        s.scroll = 0;
        s.open = None;
        s.hot = None;
    });
    again(window);
}

fn open_path(window: HWND, path: &Path) {
    if let Err(e) = std::fs::create_dir_all(path) {
        status(window, &format!("Could not open {}: {e}", path.display()));
        return;
    }
    // SAFETY: COM for the shell, and NUL-terminated texts.
    unsafe {
        let _ = CoInitializeEx(null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
        ShellExecuteW(window, wide("open").as_ptr(), wide(&path.to_string_lossy()).as_ptr(), null(), null(), SW_SHOWNORMAL);
    }
}

/// Runs a `.cmd` of the package in a console of its own (as a double click
/// would), from the package's folder.
fn run_cmd(root: &Path, name: &str) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x10;
    let script = root.join(name);
    std::process::Command::new("cmd.exe")
        .raw_arg(format!("/c \"\"{}\"\"", script.display()))
        .current_dir(root)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map(drop)
}

/// Asks GitHub, on a thread of its own, whether a newer version is out:
/// at the start if the player did not switch it off, or because of a click
/// (`clicked`). No answer is no news: the launcher works without one.
fn look_for_update(window: HWND, clicked: bool) {
    let asking = with(|s| {
        let wanted = s.package.as_ref().is_some_and(|p| clicked || p.current(&updates_tab::LOOK) == 1);
        let free = matches!(s.update, Update::NotAsked | Update::Newest | Update::NoAnswer(_));
        if wanted && free {
            s.update = Update::Asking;
        }
        wanted && free
    });
    if asking != Some(true) {
        return;
    }
    again(window);
    let window = window as usize;
    std::thread::spawn(move || {
        let answer = update::check();
        with(|s| match answer {
            std::result::Result::Ok((Some(release), news)) => {
                s.status = format!("Version {} is out: the UPDATES tab installs it with one click.", release.version);
                s.update = Update::Ready(release);
                s.news = news;
            }
            std::result::Result::Ok((None, _)) => s.update = Update::Newest,
            Err(e) => s.update = Update::NoAnswer(e.to_string()),
        });
        again(window as HWND);
    });
}

/// Downloads and installs the version found, then starts the new launcher
/// in this one's place.
fn start_update(window: HWND) {
    let Some((release, root)) = with(|s| {
        let root = s.package.as_ref()?.root.clone();
        match std::mem::replace(&mut s.update, Update::NotAsked) {
            Update::Ready(release) => {
                s.update = Update::Loading(release.clone(), 0);
                s.open = None;
                s.hot = None;
                s.status = format!("Downloading version {} ({} MB). The launcher starts again by itself.", release.version, release.size.div_ceil(1 << 20));
                Some((release, root))
            }
            other => {
                s.update = other;
                None
            }
        }
    })
    .flatten() else {
        return;
    };
    again(window);
    let window = window as usize;
    std::thread::spawn(move || {
        let window = window as HWND;
        let mut shown = 0;
        let mut progress = |came: u64| {
            let part = came * 100 / release.size.max(1);
            if part != shown {
                shown = part;
                with(|s| {
                    if let Update::Loading(_, at) = &mut s.update {
                        *at = came;
                    }
                });
                again(window);
            }
        };
        let mut installing = || {
            with(|s| {
                s.update = Update::Installing;
                s.open = None;
            });
            status(window, "Installing. The launcher starts again in a moment.");
        };
        let done = update::update(&release, &root, &mut progress, &mut installing);
        let said = match done {
            std::result::Result::Ok(()) => {
                let exe = root.join("sas-launcher.exe");
                match std::process::Command::new(&exe).arg(UPDATED).current_dir(&root).spawn() {
                    std::io::Result::Ok(_) => {
                        with(|s| s.update = Update::Newest);
                        // SAFETY: our window, closed on its own thread.
                        unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
                        return;
                    }
                    Err(e) => {
                        with(|s| s.update = Update::Newest);
                        format!("Version {} is installed. Close the launcher and start it again ({e}).", release.version)
                    }
                }
            }
            Err(e) => {
                with(|s| s.update = Update::Ready(release));
                format!("Not updated: {e:#}.")
            }
        };
        status(window, &said);
    });
}

/// Given to the launcher an update starts.
const UPDATED: &str = "--updated";

/// Whether the package's files are being replaced.
fn installing() -> bool {
    with(|s| matches!(s.update, Update::Installing)).unwrap_or(false)
}

fn launch(window: HWND) {
    if !with(|s| launch_state(s).1).unwrap_or(false) {
        return;
    }
    let Some((root, has_game, series_s)) = with(|s| s.package.as_ref().map(|p| (p.root.clone(), p.game_dir.is_some(), p.console_s))).flatten() else {
        return;
    };
    if !has_game {
        match run_cmd(&root, "configure.cmd") {
            std::io::Result::Ok(()) => status(window, "Name the game's folder in the console; the launcher sees it when you come back."),
            Err(e) => say(window, &format!("configure.cmd could not be started: {e}")),
        }
        return;
    }
    let cmd = if series_s { "series-s.cmd" } else { "series-x.cmd" };
    match run_cmd(&root, cmd) {
        // The game runs in its console; the launcher's work is done.
        // SAFETY: our window.
        std::io::Result::Ok(()) => unsafe {
            DestroyWindow(window);
        },
        Err(e) => say(window, &format!("{cmd} could not be started: {e}")),
    }
}

fn reload(window: HWND) {
    with(|s| {
        if let Some(root) = s.package.as_ref().map(|p| p.root.clone()) {
            s.package = Some(Package::load(root));
        }
    });
    again(window);
}

/// Every option of the page shown back to its default (asked first).
fn reset_page(window: HWND) {
    let Some(title) = with(|s| pages()[s.page].title) else { return };
    let ask = wide(&format!("Reset the settings of {title} to the launcher's defaults?"));
    // SAFETY: NUL-terminated texts.
    let answer = unsafe { MessageBoxW(window, ask.as_ptr(), wide("SAS launcher").as_ptr(), MB_YESNO | MB_ICONQUESTION) };
    if answer != IDYES {
        return;
    }
    let said = with(|s| {
        s.open = None;
        let (changed, failed) = s.package.as_mut()?.reset(&pages()[s.page].rows);
        Some(match failed {
            Some(text) => text,
            None if changed == 0 => format!("{title}: everything is at its default already."),
            None => format!("{title}: {changed} option(s) back to default."),
        })
    })
    .flatten();
    if let Some(text) = said {
        status(window, &text);
    }
}

fn choose(window: HWND, row_i: usize, at: usize) {
    if installing() {
        return;
    }
    let said = with(|s| {
        let row = pages()[s.page].rows.get(row_i)?;
        let p = s.package.as_mut()?;
        Some(p.set(row, at))
    })
    .flatten();
    if let Some(text) = said {
        status(window, &text);
    }
}

fn pressed(window: HWND, hot: Hot) {
    if installing() && hot != Hot::Minimize {
        return;
    }
    match hot {
        Hot::Tab(tab) => switch_tab(window, tab),
        Hot::Minimize => {
            // SAFETY: our window.
            unsafe { ShowWindow(window, SW_MINIMIZE) };
        }
        Hot::Close => {
            // SAFETY: our window.
            unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
        }
        Hot::Launch => launch(window),
        Hot::Update if with(|s| matches!(s.update, Update::Ready(_))).unwrap_or(false) => start_update(window),
        Hot::Update => look_for_update(window, true),
        Hot::Look => {
            let said = with(|s| {
                let p = s.package.as_mut()?;
                Some(p.set(&updates_tab::LOOK, 1 - p.current(&updates_tab::LOOK).min(1)))
            });
            if let Some(text) = said.flatten() {
                status(window, &text);
            }
        }
        Hot::ResetPage => reset_page(window),
        Hot::Page(i) => {
            with(|s| {
                s.page = i;
                s.selected = Some(0);
                s.scroll = 0;
                s.open = None;
            });
            again(window);
        }
        Hot::Cell(i) => match i {
            0 => {
                let console = DISPLAY.iter().position(|r| r.file == File::Console).unwrap_or(0);
                let now = with(|s| s.package.as_ref().map(|p| p.console_s)).flatten().unwrap_or(false);
                with(|s| {
                    s.page = 0;
                    s.scroll = 0;
                });
                choose(window, console, usize::from(!now));
            }
            1 | 2 => {
                with(|s| {
                    s.tab = Tab::Settings;
                    s.page = i - 1;
                    s.selected = Some(0);
                    s.scroll = 0;
                });
                again(window);
            }
            _ => switch_tab(window, Tab::Controls),
        },
        Hot::Button(i) => {
            let Some(root) = with(|s| s.package.as_ref().map(|p| p.root.clone())).flatten() else { return };
            match i {
                0 => open_path(window, &root.join("logs")),
                1 => open_path(window, &root),
                _ => match run_cmd(&root, "configure.cmd") {
                    std::io::Result::Ok(()) => status(window, "Name the game's folder in the console; the launcher sees it when you come back."),
                    Err(e) => say(window, &format!("configure.cmd could not be started: {e}")),
                },
            }
        }
        Hot::Row(i) => {
            let toggled = with(|s| {
                let row = pages()[s.page].rows.get(i)?;
                let p = s.package.as_ref()?;
                if is_switch(row) {
                    return Some(Some(1 - p.current(row).min(1)));
                }
                // A dropdown under the row's box (above it near the bottom).
                let items: Vec<String> = row.values.iter().map(|v| v.0.to_owned()).collect();
                let selected = p.current(row);
                let n = items.len().min(DROP_MAX_VISIBLE) as i32;
                let h = n * DROP_ITEM_H + DROP_PAD * 2;
                let [x, y, w, rh] = row_rect(i, s.scroll);
                let box_y = y + (rh - 30) / 2;
                let top = if box_y + 32 + h > DOCK_Y { box_y - 2 - h } else { box_y + 32 };
                let scroll = selected.saturating_sub(DROP_MAX_VISIBLE - 1).min(items.len().saturating_sub(n as usize));
                s.open = Some(OpenDropdown { row: i, popup_rect: [x + w - BOX_W, top, BOX_W, h], items, selected, hot_item: None, scroll });
                Some(None)
            })
            .flatten();
            match toggled {
                Some(Some(at)) => choose(window, i, at),
                _ => again(window),
            }
        }
    }
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let place = || {
        let dpi = DPI.load(Ordering::Relaxed) as i32;
        let [x, y] = [l & 0xffff, l >> 16 & 0xffff].map(|v| i32::from(v as u16 as i16) * 96 / dpi);
        (x, y)
    };
    // The CONTROLS tab's own clicks and keys (its rail, tables and settings);
    // the top bar and LAUNCH stay the window's.
    let (x, y) = place();
    let mouse_msg = matches!(message, WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN);
    let in_bars = mouse_msg && (y < TOP_H || y >= DOCK_Y);
    if with(|s| s.tab == Tab::Controls).unwrap_or(false)
        && !in_bars
        && let Some(done) = controls_tab::message(window, message, w, l, (x, y))
    {
        return done;
    }
    match message {
        WM_PAINT => {
            paint(window);
            0
        }
        WM_ERASEBKGND => 1,
        WM_ACTIVATE if (w & 0xffff) != 0 => {
            // Back from configure.cmd or an editor: read the files again.
            reload(window);
            unsafe { DefWindowProcW(window, message, w, l) }
        }
        WM_MOUSEMOVE => {
            let changed = with(|s| {
                if let Some(drop) = &mut s.open {
                    let next = drop.item_at(x, y);
                    let diff = drop.hot_item != next;
                    drop.hot_item = next;
                    return diff;
                }
                let now = under(s, x, y);
                if let Some(Hot::Row(i)) = now {
                    s.selected = Some(i);
                }
                std::mem::replace(&mut s.hot, now) != now
            })
            .unwrap_or(false);
            if changed {
                again(window);
            }
            let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: window, dwHoverTime: 0 };
            // SAFETY: a filled description of our window.
            unsafe { TrackMouseEvent(&mut track) };
            0
        }
        MOUSE_LEAVE => {
            with(|s| {
                s.hot = None;
                if let Some(drop) = &mut s.open {
                    drop.hot_item = None;
                }
            });
            again(window);
            0
        }
        WM_MOUSEWHEEL => {
            let step: i32 = if ((w >> 16) as u16 as i16) > 0 { -1 } else { 1 };
            let changed = with(|s| {
                let Some(drop) = &mut s.open else {
                    if s.tab == Tab::Updates {
                        s.hot = None;
                        return updates_tab::wheel(s, step);
                    }
                    // The page's rows, two a notch.
                    if s.tab != Tab::Settings {
                        return false;
                    }
                    let max = pages()[s.page].rows.len().saturating_sub(VISIBLE) as i32;
                    let next = (s.scroll as i32 + step * 2).clamp(0, max) as usize;
                    s.hot = None;
                    return std::mem::replace(&mut s.scroll, next) != next;
                };
                let next = (drop.scroll as i32 + step).clamp(0, drop.max_scroll() as i32) as usize;
                std::mem::replace(&mut drop.scroll, next) != next
            })
            .unwrap_or(false);
            if changed {
                again(window);
            }
            0
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN => {
            // SAFETY: our window.
            unsafe { SetFocus(window) };
            let back = message == WM_RBUTTONDOWN;
            // An open dropdown takes the click first.
            let drop_hit = with(|s| {
                let drop = s.open.as_ref()?;
                if let Some(idx) = drop.item_at(x, y) {
                    let row = drop.row;
                    s.open = None;
                    Some(Some((row, idx)))
                } else if drop.contains(x, y) {
                    Some(None)
                } else {
                    s.open = None;
                    Some(None)
                }
            })
            .flatten();
            if let Some(picked) = drop_hit {
                if let Some((row, idx)) = picked
                    && !back
                {
                    choose(window, row, idx);
                }
                again(window);
                return 0;
            }
            match with(|s| under(s, x, y)).flatten() {
                Some(hot) if !back => pressed(window, hot),
                Some(_) => {}
                None if message == WM_LBUTTONDOWN && y < TOP_H => {
                    // Drag the frameless window by the top bar.
                    // SAFETY: the standard title-bar drag for our window.
                    unsafe {
                        ReleaseCapture();
                        SendMessageW(window, WM_NCLBUTTONDOWN, HTCAPTION as WPARAM, 0);
                    }
                }
                None => {}
            }
            0
        }
        WM_SETCURSOR if (l & 0xffff) as u32 == HTCLIENT => {
            let mut at = POINT::default();
            // SAFETY: the pointer in our window's client space.
            let hand = unsafe {
                GetCursorPos(&mut at);
                ScreenToClient(window, &mut at);
                let dpi = DPI.load(Ordering::Relaxed) as i32;
                let (cx, cy) = (at.x * 96 / dpi, at.y * 96 / dpi);
                with(|s| match &s.open {
                    Some(drop) => drop.item_at(cx, cy).is_some(),
                    None => under(s, cx, cy).is_some(),
                })
                .unwrap_or(false)
            };
            // SAFETY: a standard system cursor.
            unsafe { SetCursor(LoadCursorW(null_mut(), if hand { IDC_HAND } else { IDC_ARROW })) };
            1
        }
        WM_KEYDOWN if w == usize::from(VK_RETURN) => {
            launch(window);
            0
        }
        WM_KEYDOWN if w == usize::from(VK_ESCAPE) => {
            let closed = with(|s| s.open.take().is_some()).unwrap_or(false);
            if closed {
                again(window);
            } else if with(|s| s.tab == Tab::Play).unwrap_or(true) {
                // SAFETY: our window.
                unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
            } else {
                switch_tab(window, Tab::Play);
            }
            0
        }
        WM_KEYDOWN if w == usize::from(b'Q') || w == usize::from(b'E') => {
            if let Some(tab) = with(|s| s.tab) {
                switch_tab(window, tab.step(if w == usize::from(b'Q') { -1 } else { 1 }));
            }
            0
        }
        // Closed with half its files replaced, the package would be none.
        WM_CLOSE if installing() => 0,
        WM_DESTROY => {
            // SAFETY: the message loop of this thread.
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(window, message, w, l) },
    }
}

pub fn run() -> Result<()> {
    let mut token = 0;
    let startup = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
    // SAFETY: process-wide settings, once, before any window.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
        DPI.store(GetDpiForSystem().max(96), Ordering::Relaxed);
        anyhow::ensure!(GdiplusStartup(&mut token, &startup, null_mut()) == Ok, "GDI+ could not be started");
    }
    let package = Package::find().map(Package::load);
    let updated = std::env::args().nth(1).as_deref() == Some(UPDATED);
    let ready = match &package {
        Some(_) if updated => concat!("Updated to version ", env!("CARGO_PKG_VERSION"), ". Your saves, settings and shaders are as they were."),
        None => "Not in a package folder.",
        Some(p) if p.game_dir.is_none() => "First start: set the game's folder.",
        Some(_) => "Ready. Enter launches, Q / E switch tabs, Esc closes.",
    };
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) =
        Some(State { tab: Tab::Play, page: 0, hot: None, selected: Some(0), scroll: 0, open: None, status: ready.to_owned(), package, update: Update::NotAsked, news: Vec::new() });
    let class = wide("SasLauncherWindow");
    // SAFETY: the window's class, the window and its message loop, on this thread.
    unsafe {
        let instance = GetModuleHandleW(null());
        let icon = |size: (i32, i32)| LoadImageW(instance, std::ptr::without_provenance(1), IMAGE_ICON, size.0, size.1, LR_DEFAULTCOLOR);
        let icon_big = icon((GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON)));
        let icon_small = icon((GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON)));
        let description = WNDCLASSW {
            style: CS_DBLCLKS | CS_DROPSHADOW,
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            hIcon: icon_big,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        anyhow::ensure!(RegisterClassW(&description) != 0, "the launcher's window class was refused");
        let style = WS_POPUP | WS_MINIMIZEBOX | WS_SYSMENU | WS_CLIPCHILDREN;
        let (w, h) = (px(WIDTH), px(HEIGHT));
        let x = (GetSystemMetrics(SM_CXSCREEN) - w) / 2;
        let y = (GetSystemMetrics(SM_CYSCREEN) - h) / 2;
        let window = CreateWindowExW(0, class.as_ptr(), wide("SAS Launcher").as_ptr(), style, x, y, w, h, null_mut(), null_mut(), instance, null());
        anyhow::ensure!(!window.is_null(), "the launcher's window could not be made");
        if !icon_big.is_null() {
            SendMessageW(window, WM_SETICON, ICON_BIG as WPARAM, icon_big as LPARAM);
        }
        if !icon_small.is_null() {
            SendMessageW(window, WM_SETICON, ICON_SMALL as WPARAM, icon_small as LPARAM);
        }
        let corner_round = 3i32; // DWMWCP_ROUNDSMALL
        let border = colour(0x292d36);
        DwmSetWindowAttribute(window, 33, (&raw const corner_round).cast(), 4);
        DwmSetWindowAttribute(window, 34, (&raw const border).cast(), 4);
        ShowWindow(window, SW_SHOW);
        look_for_update(window, false);
        let mut message = MSG::default();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    Result::Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws the window, without showing one, into `.bmp` files in `SAS_PICTURES`.
    #[test]
    #[ignore = "writes pictures to look at"]
    fn pictures() {
        let out = PathBuf::from(std::env::var_os("SAS_PICTURES").unwrap());
        let release = || Release::for_test("1.5", 133_514_957);
        let news = || vec![update::Notes { version: "1.5".into(), lines: vec!["Something new.".into(), "Something longer ".repeat(12)] }];
        let state = |tab, page, update, status: &str| State {
            tab,
            page,
            hot: None,
            selected: Some(5),
            scroll: 0,
            open: None,
            status: status.to_owned(),
            package: {
                let mut p = Package::load(out.join("package"));
                p.game_dir = Some(PathBuf::from("D:/Games/Game"));
                Some(p)
            },
            news: if matches!(update, Update::Newest | Update::NoAnswer(_)) { Vec::new() } else { news() },
            update,
        };
        let out_of = "Version 1.5 is out: the UPDATES tab installs it with one click.";
        let mut scrolled = state(Tab::Updates, 0, Update::Newest, "Ready.");
        scrolled.scroll = 120;
        let shots = [
            ("play", state(Tab::Play, 0, Update::Ready(release()), out_of)),
            ("ready", state(Tab::Updates, 0, Update::Ready(release()), out_of)),
            ("loading", state(Tab::Updates, 0, Update::Loading(release(), 55_000_000), "Downloading version 1.5 (128 MB). The launcher starts again by itself.")),
            ("newest", scrolled),
            ("settings", state(Tab::Settings, BUTTONS_PAGE, Update::NoAnswer("x".into()), "Ready.")),
            ("upscaling", state(Tab::Settings, 1, Update::Newest, "Ready.")),
            ("offline", state(Tab::Updates, 0, Update::NoAnswer("GitHub cannot be reached (is there an internet connection? error 12007)".into()), "Ready.")),
        ];
        let mut token = 0;
        let startup = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
        // SAFETY: a picture in memory, read out of its own bits.
        unsafe {
            assert_eq!(GdiplusStartup(&mut token, &startup, null_mut()), Ok);
            for (name, s) in shots {
                let (w, h) = (px(WIDTH), px(HEIGHT));
                let mut info = BITMAPINFO::default();
                info.bmiHeader = BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
                let memory = CreateCompatibleDC(null_mut());
                let mut bits = null_mut();
                let bitmap = CreateDIBSection(memory, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
                let old = SelectObject(memory, bitmap);
                picture(memory, &s);
                GdiFlush();
                let size = (w * h * 4) as usize;
                let mut file = b"BM".to_vec();
                for v in [54 + size as u32, 0, 54, 40, w as u32, (-h) as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
                    file.extend_from_slice(&v.to_le_bytes());
                }
                file.extend_from_slice(std::slice::from_raw_parts(bits.cast::<u8>(), size));
                std::fs::write(out.join(format!("{name}.bmp")), file).unwrap();
                SelectObject(memory, old);
                DeleteObject(bitmap);
                DeleteDC(memory);
            }
        }
    }

    #[test]
    fn xess_is_one_of_the_generators() {
        let root = std::env::temp_dir().join(format!("sas-launcher-xess-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("data/7952987A")).unwrap();
        let start = |options: &str, game: &str| {
            std::fs::write(root.join("options.ini"), options).unwrap();
            std::fs::write(root.join("data/7952987A/settings.ini"), game).unwrap();
            let _ = std::fs::remove_file(root.join("sas-launcher.ini"));
            Package::load(root.clone())
        };
        let find = |key: &str| UPSCALING.iter().find(|r| r.key == key).unwrap();
        let (times, generator, upscaler) = (find(GENERATION), find(GENERATOR), find("upscaler"));
        let pick = |p: &mut Package, row: &Row, value: &str| p.set(row, row.values.iter().position(|v| v.1 == value).unwrap());
        // What the files say, read anew as at the next start.
        let files = || {
            let p = Package::load(root.clone());
            let get = |ini: &Ini, key: &str| ini.get(key).unwrap_or_default();
            [get(&p.options, "xess_fg"), get(&p.game, GENERATION), get(&p.game, GENERATOR), get(&p.game, "upscaler")].join(" ")
        };
        let mut p = start("xess_fg = off\n", "frame_generation = off\nframe_generator = fsr\nupscaler = off\n");
        assert_eq!((p.shown(times), p.shown(generator)), ("Off", "AMD FSR"));
        // Chosen while off: on, with an upscaler that gives it the motion.
        let said = pick(&mut p, generator, "xess");
        assert!(said.contains("2x") && said.contains("Automatic"), "{said}");
        assert_eq!(files(), "2 2x default default");
        assert_eq!((p.shown(times), p.shown(generator), p.shown(upscaler)), ("2x", "Intel XeSS", "Automatic"));
        pick(&mut p, times, "3x");
        assert_eq!(files(), "3 3x default default");
        // Off and on again: still Intel's, after a new start of the launcher too.
        pick(&mut p, times, "off");
        assert_eq!(files(), "off off default default");
        let mut p = Package::load(root.clone());
        assert_eq!((p.shown(times), p.shown(generator)), ("Off", "Intel XeSS"));
        pick(&mut p, times, "2x");
        assert_eq!(files(), "2 2x default default");
        // Another one takes its place.
        pick(&mut p, generator, "fsr");
        assert_eq!(files(), "off 2x fsr default");
        pick(&mut p, times, "off");
        assert_eq!(Package::load(root.clone()).shown(generator), "AMD FSR");
        // Set by the launcher before this one, or by hand.
        let p = start("xess_fg = 2\n", "frame_generation = off\n");
        assert_eq!((p.shown(times), p.shown(generator)), ("2x", "Intel XeSS"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn reset_sets_every_page_back_to_defaults() {
        let root = std::env::temp_dir().join(format!("sas-launcher-test-{}", std::process::id()));
        let game = root.join("data").join("7952987A");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(root.join("series-x.cmd"), "").unwrap();
        std::fs::write(root.join("launcher.ini"), "s\r\n").unwrap();
        std::fs::write(root.join("options.ini"), "; mine\r\nheap_first_lane = on\r\ngpu_debug = off\r\nkeyboard_mouse = darner\r\n").unwrap();
        std::fs::write(game.join("settings.ini"), "[picture]\r\nborderless = off\r\ngamma = 7\r\n[untested]\r\nwater_quality = low\r\n").unwrap();
        let mut p = Package::load(root.clone());
        let mut changed = 0;
        for page in pages() {
            let (n, failed) = p.reset(&page.rows);
            assert_eq!(failed, None, "{}", page.title);
            changed += n;
            assert!(page.rows.iter().all(|r| r.file == File::Menyoo || p.current(r) == r.fallback), "{}", page.title);
        }
        // console, borderless, gamma, water, heap, gpu debug, keyboard and mouse
        assert_eq!(changed, 7);
        let options = std::fs::read_to_string(root.join("options.ini")).unwrap();
        assert!(options.starts_with("; mine"));
        assert!(options.contains("heap_first_lane = default") && options.contains("gpu_debug = on"));
        assert!(options.contains("keyboard_mouse = sas") && options.contains("darner_mouse = off"));
        let settings = std::fs::read_to_string(game.join("settings.ini")).unwrap();
        assert!(settings.contains("borderless = on") && settings.contains("gamma = default") && settings.contains("water_quality = default"));
        assert_eq!(std::fs::read_to_string(root.join("launcher.ini")).unwrap().trim(), "x");
        std::fs::remove_dir_all(&root).ok();
    }
}
