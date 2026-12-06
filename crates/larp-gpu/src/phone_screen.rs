//! The web apps of the in-game phone: what is open, its input, and its
//! picture on the phone's screen.
//!
//! `larp_hle::phone` puts tiles (YouTube, DuckDuckGo, TikTok) on the phone's home
//! screen and runs the pages in an off-screen Edge WebView2; the page's frames
//! come here ([`submit_frame`]). The title draws its phone into a portrait
//! render target the 3D phone then samples: where the title's barrier takes
//! that target out of the render target layout ([`after_barriers`]) the page
//! is copied over it, between barriers of our own that leave the target in
//! the layout the title asked for.
//!
//! The copied picture (scaled, in the target's format, with the cursor) is
//! made on a thread of its own ([`paint`]); the title's recording thread
//! records one copy.
//!
//! From VIctory (GPL-3.0): zeex64, SovietBearz0r; by way of SAS ReVIctory.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::barriers::{self, Texture};
use crate::host::{HostList, host};
use crate::resource::HostTexture;

/// A web app of the phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum PhoneApp {
    None = 0,
    YouTube = 1,
    DuckDuckGo = 2,
    TikTok = 3,
}

/// What the player does in the open app.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PhoneInput {
    /// The cursor moved ([`cursor`]).
    Move,
    /// The left button (a pad's A) went down or up at the cursor.
    Click(bool),
    /// Wheel units, up positive.
    Scroll(i32),
    /// A virtual key with the held modifiers (DevTools bits: Alt 1, Ctrl 2, Shift 8).
    Key { vk: u16, down: bool, modifiers: u8 },
    Char(char),
    /// Back in the page's history, or out of the app at its first page.
    Back,
    /// A key that is the title's back too: typed while a field is being
    /// written in, else [`PhoneInput::Back`] (once, however long it is held).
    BackKey { vk: u16, modifiers: u8, repeat: bool },
    /// The page's search field.
    Search,
    PlayPause,
}

struct Frame {
    width: usize,
    height: usize,
    /// Rows from the top, BGRA.
    bgra: Vec<u8>,
}

/// The phone's render target, as last seen: its size and format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Target {
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
}

struct Slot {
    buffer: ID3D12Resource,
    mapped: *mut u8,
    target: Target,
    pitch: usize,
}

// SAFETY: the mapped memory is written by the painting thread alone, and a
// buffer may be named from any thread.
unsafe impl Send for Slot {}

static ACTIVE: AtomicU8 = AtomicU8::new(0);
static INPUT: Mutex<Vec<PhoneInput>> = Mutex::new(Vec::new());
static FRAME: Mutex<Frame> = Mutex::new(Frame { width: 0, height: 0, bgra: Vec::new() });
/// Counts the frames, and the changes of app.
static FRAMES: AtomicU64 = AtomicU64::new(0);
/// The cursor on the phone's screen, 0 to 1 each way (`f32` bits).
static CURSOR: [AtomicU32; 2] = [const { AtomicU32::new(0x3f00_0000) }; 2];
/// When the open app was opened.
static OPENED: Mutex<Option<Instant>> = Mutex::new(None);
/// The target the next picture is made for.
static TARGET: Mutex<Option<Target>> = Mutex::new(None);
/// The picture the title's lists copy now.
static SHOWN: Mutex<Option<(ID3D12Resource, Target, usize)>> = Mutex::new(None);
static PAINTING: AtomicBool = AtomicBool::new(false);

/// The app's mark stays this long at least.
const SPLASH: Duration = Duration::from_millis(850);
/// A new picture this often at most.
const PAINT_EVERY: Duration = Duration::from_millis(16);
/// Pictures held: one is written again no sooner than seven paints after it
/// was last copied from, far behind the GPU.
const SLOTS: usize = 8;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn active() -> PhoneApp {
    match ACTIVE.load(Ordering::Acquire) {
        1 => PhoneApp::YouTube,
        2 => PhoneApp::DuckDuckGo,
        3 => PhoneApp::TikTok,
        _ => PhoneApp::None,
    }
}

pub fn is_open() -> bool {
    active() != PhoneApp::None
}

/// Opens `app` on the phone's screen, or closes the open one
/// ([`PhoneApp::None`]).
pub fn open(app: PhoneApp) {
    if active() == app {
        return;
    }
    // A frame of the app before is not the new one's.
    {
        let mut frame = lock(&FRAME);
        frame.width = 0;
        frame.height = 0;
        frame.bgra.clear();
        FRAMES.fetch_add(1, Ordering::Relaxed);
    }
    lock(&INPUT).clear();
    *lock(&SHOWN) = None;
    *lock(&OPENED) = Some(Instant::now());
    for c in &CURSOR {
        c.store(0.5f32.to_bits(), Ordering::Relaxed);
    }
    ACTIVE.store(app as u8, Ordering::Release);
    tracing::info!(?app, "phone: web app");
    if app != PhoneApp::None && !PAINTING.swap(true, Ordering::AcqRel) {
        let started = std::thread::Builder::new().name("larp-phone-paint".into()).spawn(paint);
        if started.is_err() {
            PAINTING.store(false, Ordering::Release);
        }
    }
}

pub fn close() {
    open(PhoneApp::None);
}

/// The cursor, 0 to 1 across and down the phone's screen.
pub fn cursor() -> (f32, f32) {
    let [x, y] = [&CURSOR[0], &CURSOR[1]].map(|c| f32::from_bits(c.load(Ordering::Relaxed)));
    (x, y)
}

/// Moves the cursor (in parts of the screen's width and height).
pub fn move_cursor(dx: f32, dy: f32) {
    let (x, y) = cursor();
    CURSOR[0].store((x + dx).clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    CURSOR[1].store((y + dy).clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    push_input(PhoneInput::Move);
}

/// Gives the page what the player does: nothing with no app open.
pub fn push_input(input: PhoneInput) {
    if !is_open() {
        return;
    }
    let mut queue = lock(&INPUT);
    // Moves in a row are one, to where the cursor is by then.
    if input == PhoneInput::Move && queue.last() == Some(&PhoneInput::Move) {
        return;
    }
    if queue.len() < 256 {
        queue.push(input);
    }
}

pub fn take_inputs() -> Vec<PhoneInput> {
    std::mem::take(&mut *lock(&INPUT))
}

/// The page's picture: rows from the top, BGRA.
pub fn submit_frame(width: usize, height: usize, bgra: &[u8]) {
    let len = width * height * 4;
    if len == 0 || bgra.len() < len {
        return;
    }
    let mut frame = lock(&FRAME);
    frame.width = width;
    frame.height = height;
    frame.bgra.clear();
    frame.bgra.extend_from_slice(&bgra[..len]);
    FRAMES.fetch_add(1, Ordering::Relaxed);
}

/// Whether a render target of this size may be the phone's: its own size
/// (`phone_host.xml`), or a portrait near 9:16 for a scaled one.
fn phone_sized(width: u32, height: u32) -> bool {
    (width, height) == OWN_SIZE
        || (height > width
            && (200..=1400).contains(&width)
            && (360..=2400).contains(&height)
            && (0.40..=0.72).contains(&(width as f32 / height as f32)))
}

const OWN_SIZE: (u32, u32) = (864, 1536);

/// The copy's format for a target's, and its bytes a pixel.
fn copied_as(format: DXGI_FORMAT) -> Option<(DXGI_FORMAT, usize)> {
    Some(match format {
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB | DXGI_FORMAT_R8G8B8A8_TYPELESS => {
            (DXGI_FORMAT_R8G8B8A8_UNORM, 4)
        }
        DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB | DXGI_FORMAT_B8G8R8A8_TYPELESS => {
            (DXGI_FORMAT_B8G8R8A8_UNORM, 4)
        }
        DXGI_FORMAT_R10G10B10A2_UNORM | DXGI_FORMAT_R10G10B10A2_TYPELESS => (DXGI_FORMAT_R10G10B10A2_UNORM, 4),
        DXGI_FORMAT_R11G11B10_FLOAT => (DXGI_FORMAT_R11G11B10_FLOAT, 4),
        DXGI_FORMAT_R16G16B16A16_FLOAT | DXGI_FORMAT_R16G16B16A16_TYPELESS => (DXGI_FORMAT_R16G16B16A16_FLOAT, 8),
        _ => return None,
    })
}

/// After a barrier call of the title's is recorded into `list`: the open
/// app's picture is copied over the phone's render target where the call
/// takes it out of the render target layout (`textures`, host layouts, each
/// with its place in `copies`).
pub(crate) fn after_barriers(
    list: &HostList,
    textures: &[Texture],
    says: &[(usize, bool)],
    copies: &[std::sync::Arc<HostTexture>],
) {
    if ACTIVE.load(Ordering::Acquire) == 0 {
        return;
    }
    for (barrier, &(at, _)) in textures.iter().zip(says) {
        let left = barrier.layout[0] == barriers::LAYOUT_RENDER_TARGET
            && !matches!(barrier.layout[1], barriers::LAYOUT_RENDER_TARGET | barriers::LAYOUT_UNDEFINED);
        // (The first subresource: alone, the first of a range, or all.)
        if left && matches!(barrier.sub[0], 0 | u32::MAX) {
            draw_over(list, &copies[at], barrier.layout[1]);
        }
    }
}

/// Copies the picture over `copy`'s first subresource, in host layout
/// `layout` now and after, if it is the phone's target.
fn draw_over(list: &HostList, copy: &std::sync::Arc<HostTexture>, layout: u32) {
    // SAFETY: a plain query on a live resource.
    let desc = unsafe { copy.texture.GetDesc() };
    let size = (desc.Width as u32, desc.Height);
    if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
        || desc.DepthOrArraySize != 1
        || desc.SampleDesc.Count != 1
        || !phone_sized(size.0, size.1)
    {
        return;
    }
    // Once the phone's own size was seen, no other portrait target is it.
    static OWN_SEEN: AtomicBool = AtomicBool::new(false);
    if size == OWN_SIZE {
        OWN_SEEN.store(true, Ordering::Relaxed);
    } else if OWN_SEEN.load(Ordering::Relaxed) {
        return;
    }
    let target = Target { width: size.0, height: size.1, format: desc.Format };
    static SAID: Mutex<Vec<Target>> = Mutex::new(Vec::new());
    {
        let mut said = lock(&SAID);
        if !said.contains(&target) && said.len() < 16 {
            said.push(target);
            tracing::info!(?target, copied = copied_as(desc.Format).is_some(), "phone: the screen's render target");
        }
    }
    let Some((format, _)) = copied_as(desc.Format) else { return };
    *lock(&TARGET) = Some(target);
    let shown = lock(&SHOWN);
    let Some((buffer, made_for, pitch)) = shown.as_ref() else { return };
    if *made_for != target {
        return;
    }
    const FIRST: [u32; 6] = [0, 0, 0, 0, 0, 0];
    let [to, back] = barriers::around(&copy.texture, FIRST, layout, barriers::ACCESS_COPY_DEST);
    let onto = D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer: the location releases nothing.
        pResource: unsafe { std::mem::transmute_copy(&copy.texture) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
    };
    let from = D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: as above.
        pResource: unsafe { std::mem::transmute_copy(buffer) },
        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: 0,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                    Format: format,
                    Width: target.width,
                    Height: target.height,
                    Depth: 1,
                    RowPitch: *pitch as u32,
                },
            },
        },
    };
    barriers::record_textures(&list.list, &[to]);
    // SAFETY: an open list; the target is in the copy's layout and held by
    // the list, the buffer is whole and lives on (`SLOTS`, `retire`).
    unsafe { list.list.CopyTextureRegion(&onto, 0, 0, 0, &from, None) };
    barriers::record_textures(&list.list, &[back]);
    // (The list writes the texture: for the order between the queues.)
    list.stated(copy, FIRST, layout, true);
}

/// The painting thread: while an app is open, a picture whenever the page,
/// the cursor or the app's mark changed.
fn paint() {
    loop {
        let mut slots: Vec<Option<Slot>> = (0..SLOTS).map(|_| None).collect();
        let mut next = 0;
        let mut last = None;
        while is_open() {
            let began = Instant::now();
            if let Some(target) = *lock(&TARGET) {
                let since = lock(&OPENED).map_or(Duration::ZERO, |t| t.elapsed());
                let frames = FRAMES.load(Ordering::Relaxed);
                let waiting = since < SPLASH || lock(&FRAME).bgra.is_empty();
                // The mark's ring turns at about 30 steps a second.
                let step = if waiting { since.as_millis() as u64 / 33 + 1 } else { 0 };
                let (x, y) = cursor();
                let key = (target, active(), frames, step, x.to_bits(), y.to_bits());
                if last != Some(key) && painted(&mut slots[next], target, waiting, since, (x, y)).is_some() {
                    last = Some(key);
                    if let Some(slot) = &slots[next]
                        && is_open()
                    {
                        *lock(&SHOWN) = Some((slot.buffer.clone(), slot.target, slot.pitch));
                    }
                    next = (next + 1) % SLOTS;
                }
            }
            std::thread::sleep(PAINT_EVERY.saturating_sub(began.elapsed()).max(Duration::from_millis(1)));
        }
        *lock(&SHOWN) = None;
        // Lists recorded but not submitted yet may name the pictures.
        std::thread::sleep(Duration::from_millis(500));
        for slot in slots.into_iter().flatten() {
            crate::host::retire(slot.buffer);
        }
        PAINTING.store(false, Ordering::Release);
        if !is_open() || PAINTING.swap(true, Ordering::AcqRel) {
            return;
        }
    }
}

/// Makes the picture for `target` in `slot` (its buffer made or replaced).
fn painted(slot: &mut Option<Slot>, target: Target, waiting: bool, since: Duration, cursor: (f32, f32)) -> Option<()> {
    let (format, bytes) = copied_as(target.format)?;
    if slot.as_ref().is_none_or(|s| s.target != target) {
        let pitch = (target.width as usize * bytes).next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT as usize);
        let (buffer, mapped) =
            host()?.upload_buffer(crate::hostmem::Pool::Upload, (pitch * target.height as usize) as u64)?;
        if let Some(old) = slot.replace(Slot { buffer, mapped, target, pitch }) {
            crate::host::retire(old.buffer);
        }
    }
    let slot = slot.as_ref()?;
    let app = active();
    let (width, height) = (target.width as usize, target.height as usize);
    // SAFETY: the buffer's whole mapped memory, which only this thread writes.
    let into = unsafe { std::slice::from_raw_parts_mut(slot.mapped, slot.pitch * height) };
    if waiting {
        // The mark is drawn at half the phone's size at most, and scaled.
        let (w, h) = (width.div_ceil(2), height.div_ceil(2));
        let turn = (since.as_secs_f32() * 7.5).rem_euclid(std::f32::consts::TAU);
        let mut mark = vec![0u8; w * h * 4];
        for (i, pixel) in mark.chunks_exact_mut(4).enumerate() {
            pixel.copy_from_slice(&sample_splash_bgra(app, turn, (i % w) as u32, (i / w) as u32, w as u32, h as u32));
        }
        write_picture(into, slot.pitch, (width, height), format, (&mark, w, h), None);
    } else {
        let frame = lock(&FRAME);
        if frame.bgra.is_empty() {
            return None;
        }
        let ring = match app {
            PhoneApp::DuckDuckGo => [51, 88, 222],
            PhoneApp::TikTok => [85, 44, 254],
            _ => [30, 30, 235],
        };
        write_picture(
            into,
            slot.pitch,
            (width, height),
            format,
            (&frame.bgra, frame.width, frame.height),
            Some((cursor, ring)),
        );
    }
    Some(())
}

/// Writes the BGRA picture `(pixels, width, height)` scaled to `size` in
/// `format` into rows of `pitch` bytes, with a round cursor at `cursor` (parts
/// of the picture, its ring's colour).
fn write_picture(
    into: &mut [u8],
    pitch: usize,
    (width, height): (usize, usize),
    format: DXGI_FORMAT,
    (pixels, from_width, from_height): (&[u8], usize, usize),
    cursor: Option<((f32, f32), [u8; 3])>,
) {
    let bytes = if format == DXGI_FORMAT_R16G16B16A16_FLOAT { 8 } else { 4 };
    let columns: Vec<usize> = (0..width).map(|x| (x * from_width / width) * 4).collect();
    let mut row = vec![0u8; width * bytes];
    let mut made = usize::MAX;
    let put = |row: &mut [u8], x: usize, bgr: [u8; 3]| {
        let at = x * bytes;
        encode(&mut row[at..at + bytes], format, bgr);
    };
    let radius = (width.min(height) as i32 / 48).max(6);
    for (y, out) in into.chunks_exact_mut(pitch).take(height).enumerate() {
        let from = y * from_height / height;
        if from != made {
            made = from;
            let line = &pixels[from * from_width * 4..][..from_width * 4];
            for (x, &at) in columns.iter().enumerate() {
                put(&mut row, x, [line[at], line[at + 1], line[at + 2]]);
            }
        }
        out[..row.len()].copy_from_slice(&row);
        let Some(((cx, cy), ring)) = cursor else { continue };
        let (cx, dy) = ((cx * width as f32) as i32, y as i32 - (cy * height as f32) as i32);
        if dy.abs() > radius {
            continue;
        }
        for x in (cx - radius).max(0)..=(cx + radius).min(width as i32 - 1) {
            let far = (x - cx).pow(2) + dy.pow(2);
            if far <= radius.pow(2) {
                put(out, x as usize, if far <= (radius - 2).pow(2) { [255; 3] } else { ring });
            }
        }
    }
}

/// One pixel in `format` (those of [`copied_as`]), opaque.
fn encode(out: &mut [u8], format: DXGI_FORMAT, [b, g, r]: [u8; 3]) {
    /// An sRGB byte as a linear half float.
    static LINEAR: LazyLock<[u16; 256]> = LazyLock::new(|| {
        std::array::from_fn(|v| {
            let c = v as f32 / 255.0;
            half(if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) })
        })
    });
    let packed = match format {
        DXGI_FORMAT_R8G8B8A8_UNORM => u32::from_le_bytes([r, g, b, 255]),
        DXGI_FORMAT_B8G8R8A8_UNORM => u32::from_le_bytes([b, g, r, 255]),
        DXGI_FORMAT_R10G10B10A2_UNORM => {
            let [r, g, b] = [r, g, b].map(|v| u32::from(v) * 1023 / 255);
            r | g << 10 | b << 20 | 3 << 30
        }
        DXGI_FORMAT_R11G11B10_FLOAT => {
            // The half float's exponent and its upper 6 (5) mantissa bits.
            let [r, g, b] = [r, g, b].map(|v| u32::from(LINEAR[v as usize]));
            r >> 4 | (g >> 4) << 11 | (b >> 5) << 22
        }
        _ => {
            for (out, v) in out.chunks_exact_mut(2).zip([LINEAR[r as usize], LINEAR[g as usize], LINEAR[b as usize], 0x3c00]) {
                out.copy_from_slice(&v.to_le_bytes());
            }
            return;
        }
    };
    out.copy_from_slice(&packed.to_le_bytes());
}

/// `v` (0 to 1) as a half float; what it has no normal number for is 0.
fn half(v: f32) -> u16 {
    let bits = v.to_bits();
    let exponent = ((bits >> 23) & 0xff) as i32 - 112;
    if exponent <= 0 { 0 } else { ((exponent as u16) << 10) | ((bits >> 13) & 0x3ff) as u16 }
}

#[inline]
fn sd_rounded_box(x: f32, y: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = x.abs() - hx + r;
    let qy = y.abs() - hy + r;
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn point_in_triangle(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32, cx: f32, cy: f32) -> bool {
    let d1 = (px - bx) * (ay - by) - (ax - bx) * (py - by);
    let d2 = (px - cx) * (by - cy) - (bx - cx) * (py - cy);
    let d3 = (px - ax) * (cy - ay) - (cx - ax) * (py - ay);
    let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_neg && has_pos)
}

#[inline]
fn in_ellipse(x: f32, y: f32, cx: f32, cy: f32, rx: f32, ry: f32) -> bool {
    let dx = (x - cx) / rx;
    let dy = (y - cy) / ry;
    dx * dx + dy * dy <= 1.0
}

#[inline]
fn lerp_rgb(a: (f32, f32, f32), b: (f32, f32, f32), t: f32) -> (f32, f32, f32) {
    let t = t.clamp(0.0, 1.0);
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t)
}

#[inline]
fn rgb_to_bgra(c: (f32, f32, f32)) -> [u8; 4] {
    [
        (c.2.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        (c.1.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        (c.0.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        255,
    ]
}

/// TikTok's note about its middle, some 170 high: the white one between a cyan
/// and a red one, each a little off it. `None` beside them.
pub fn tiktok_mark(x: f32, y: f32) -> Option<[f32; 3]> {
    const OFF: f32 = 4.5;
    fn note(x: f32, y: f32) -> bool {
        // A ring without its upper right quarter, the stem along its right
        // side, and the flag: a quarter of a ring from the stem's top.
        let x = x + 12.0;
        let (bx, by) = (x + 18.0, y - 34.0);
        let bowl = (20.0..=44.0).contains(&bx.hypot(by)) && (bx <= 4.0 || by >= 0.0);
        let stem = (2.0..=26.0).contains(&x) && (-72.0..=34.0).contains(&y);
        let (fx, fy) = (x - 68.0, y + 72.0);
        let flag = fx <= 0.0 && fy >= 0.0 && (42.0..=66.0).contains(&fx.hypot(fy));
        bowl || stem || flag
    }
    Some(match (note(x, y), note(x + OFF, y + OFF), note(x - OFF, y - OFF)) {
        (true, ..) | (_, true, true) => [1.0, 1.0, 1.0],
        (_, true, _) => [0.145, 0.957, 0.933],
        (_, _, true) => [0.996, 0.173, 0.333],
        _ => return None,
    })
}

/// Renders a polished dark splash screen + animated loading spinner for the
/// active phone web app during launch (~850ms) and while WebView2 initializes.
#[inline]
fn sample_splash_bgra(
    app: PhoneApp,
    spin_rad: f32,
    dx: u32,
    dy: u32,
    dst_w: u32,
    dst_h: u32,
) -> [u8; 4] {
    let scale = (dst_w.min(dst_h) as f32) / 512.0;
    let fx = (dx as f32 - dst_w as f32 * 0.5) / scale;
    let fy_raw = (dy as f32 - dst_h as f32 * 0.5) / scale;
    // Place the app mark slightly above center and the animated spinner below it.
    let fy = fy_raw + 48.0;
    let dist = (fx * fx + fy * fy).sqrt();

    let mut base_col = match app {
        PhoneApp::DuckDuckGo => {
            // Sleek dark slate background with a soft warm orange ambient glow.
            let glow = (1.0 - dist / 280.0).clamp(0.0, 1.0);
            let bg = lerp_rgb((0.082, 0.086, 0.098), (0.165, 0.115, 0.098), glow * glow * 0.7);

            let badge_r = 114.0_f32;
            let cov = (badge_r + 1.0 - dist).clamp(0.0, 1.0);
            if cov <= 0.0 {
                bg
            } else {
                let lx = fx * (122.0 / badge_r);
                let ly = fy * (122.0 / badge_r);
                let ldist = dist * (122.0 / badge_r);
                let t = ((ly + 122.0) / 244.0).clamp(0.0, 1.0);
                let mut col = (0.890 - 0.105 * t, 0.365 - 0.110 * t, 0.220 - 0.105 * t);

                let inner_r = 96.0_f32;
                if ldist >= inner_r - 4.0 && ldist <= inner_r + 3.0 {
                    col = (1.0, 1.0, 1.0);
                }
                if ldist <= inner_r - 2.0 {
                    let in_head = in_ellipse(lx, ly, -10.0, -24.0, 38.0, 36.0);
                    let in_tuft1 = in_ellipse(lx, ly, -18.0, -61.0, 16.0, 10.0);
                    let in_tuft2 = in_ellipse(lx, ly, -4.0, -63.0, 14.0, 9.0);
                    let in_neck = in_ellipse(lx, ly, -14.0, 34.0, 38.0, 56.0);
                    let in_chest = in_ellipse(lx, ly, -8.0, 74.0, 62.0, 44.0);
                    if in_head || in_tuft1 || in_tuft2 || in_neck || in_chest {
                        let sh = ((ly + 60.0) / 160.0).clamp(0.0, 1.0);
                        col = (1.0 - 0.04 * sh, 1.0 - 0.04 * sh, 1.0 - 0.03 * sh);
                    }
                    if in_ellipse(lx, ly, -24.0, -27.0, 8.5, 10.5)
                        || in_ellipse(lx, ly, 4.0, -28.0, 8.5, 10.5)
                    {
                        col = (0.11, 0.16, 0.24);
                    }
                    if in_ellipse(lx, ly, -21.5, -30.5, 2.8, 3.0)
                        || in_ellipse(lx, ly, 6.5, -31.5, 2.8, 3.0)
                    {
                        col = (1.0, 1.0, 1.0);
                    }
                    if in_ellipse(lx, ly, 26.0, -9.0, 33.0, 14.0)
                        || in_ellipse(lx, ly, 20.0, 3.0, 26.0, 11.0)
                    {
                        let bt = ((ly + 23.0) / 36.0).clamp(0.0, 1.0);
                        col = (1.0 - 0.05 * bt, 0.75 - 0.20 * bt, 0.06);
                        if ly > -2.0 && ly < 2.2 && lx > 8.0 && lx < 46.0 {
                            col = (0.78, 0.42, 0.02);
                        }
                    }
                    let bow_l = point_in_triangle(lx, ly, -44.0, 38.0, -44.0, 74.0, -6.0, 56.0);
                    let bow_r = point_in_triangle(lx, ly, 32.0, 38.0, 32.0, 74.0, -6.0, 56.0);
                    if bow_l || bow_r {
                        col = (0.365, 0.690, 0.243);
                    }
                    if in_ellipse(lx, ly, -6.0, 56.0, 11.0, 11.0) {
                        col = (0.255, 0.560, 0.165);
                    }
                }
                lerp_rgb(bg, col, cov)
            }
        }
        PhoneApp::TikTok => {
            let [r, g, b] = tiktok_mark(fx / 1.1, fy / 1.1).unwrap_or([0.024, 0.024, 0.031]);
            (r, g, b)
        }
        _ => {
            // Sleek YouTube mobile dark splash with soft red radial glow + crisp
            // anti-aliased rounded red pill + optically centered white play triangle.
            let glow = (1.0 - dist / 270.0).clamp(0.0, 1.0);
            let bg = lerp_rgb((0.047, 0.047, 0.051), (0.145, 0.048, 0.052), glow * glow * 0.75);

            let hx = 104.0_f32;
            let hy = 73.0_f32;
            let r = 34.0_f32;
            let sd = sd_rounded_box(fx, fy, hx, hy, r);
            let cov = (1.0 - sd).clamp(0.0, 1.0);
            if cov <= 0.0 {
                bg
            } else {
                let t = ((fy + hy) / (2.0 * hy)).clamp(0.0, 1.0);
                let pill = (1.0 - 0.16 * t, 0.06 * (1.0 - t), 0.06 * (1.0 - t));
                let col = if point_in_triangle(fx, fy, -26.0, -37.0, -26.0, 37.0, 40.0, 0.0) {
                    (1.0, 1.0, 1.0)
                } else {
                    pill
                };
                lerp_rgb(bg, col, cov)
            }
        }
    };

    // Animated circular loading spinner centered cleanly below the logo.
    let sy = fy_raw - 140.0;
    let sdist = (fx * fx + sy * sy).sqrt();
    let ring_r = 28.0_f32;
    let ring_half_w = 4.2_f32;
    let ring_cov = (ring_half_w + 1.0 - (sdist - ring_r).abs()).clamp(0.0, 1.0);
    if ring_cov > 0.0 {
        // Subtle track ring.
        let track = (0.24, 0.24, 0.27);
        base_col = lerp_rgb(base_col, track, ring_cov * 0.65);

        // Rotating bright arc (~115 deg sweep) with smooth tail fade.
        let mut a = sy.atan2(fx) - spin_rad;
        a = a.rem_euclid(std::f32::consts::TAU);
        let sweep = 2.0_f32; // ~115 deg
        if a <= sweep {
            let tail = (a / sweep).powf(0.6);
            let accent = match app {
                PhoneApp::DuckDuckGo => (0.95, 0.45, 0.25),
                _ => (0.96, 0.96, 0.98),
            };
            base_col = lerp_rgb(base_col, accent, ring_cov * tail);
        }
    }

    rgb_to_bgra(base_col)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phones_target_is_known_by_its_size() {
        assert!(phone_sized(864, 1536));
        assert!(phone_sized(576, 1024));
        for (w, h) in [(1920, 1080), (1024, 1024), (864, 600), (100, 178), (1440, 2560)] {
            assert!(!phone_sized(w, h), "{w}x{h}");
        }
    }

    #[test]
    fn pixels_in_each_format() {
        let put = |format, bgr| {
            let mut out = vec![0u8; if format == DXGI_FORMAT_R16G16B16A16_FLOAT { 8 } else { 4 }];
            encode(&mut out, format, bgr);
            out
        };
        assert_eq!(put(DXGI_FORMAT_R8G8B8A8_UNORM, [1, 2, 3]), [3, 2, 1, 255]);
        assert_eq!(put(DXGI_FORMAT_B8G8R8A8_UNORM, [1, 2, 3]), [1, 2, 3, 255]);
        assert_eq!(put(DXGI_FORMAT_R10G10B10A2_UNORM, [0, 255, 255]), 0xc00f_ffffu32.to_le_bytes());
        assert_eq!(put(DXGI_FORMAT_R16G16B16A16_FLOAT, [0, 255, 255]), [0, 0x3c, 0, 0x3c, 0, 0, 0, 0x3c]);
        // 1.0 in an 11 bit float is 0x3c0, in a 10 bit one 0x1e0.
        assert_eq!(put(DXGI_FORMAT_R11G11B10_FLOAT, [255; 3]), (0x3c0u32 | 0x3c0 << 11 | 0x1e0 << 22).to_le_bytes());
    }

    #[test]
    fn a_picture_is_scaled_and_has_its_cursor() {
        // Two pixels across, one down, onto 40 x 40: left red, right blue.
        let (w, h, pitch) = (40, 40, 256);
        let mut out = vec![0u8; pitch * h];
        let pixels = [0, 0, 255, 0, 255, 0, 0, 0];
        write_picture(&mut out, pitch, (w, h), DXGI_FORMAT_B8G8R8A8_UNORM, (&pixels, 2, 1), Some(((0.0, 0.0), [9, 9, 9])));
        let at = |x: usize, y: usize| &out[y * pitch + x * 4..][..3];
        assert_eq!(at(19, 39), [0, 0, 255]);
        assert_eq!(at(20, 39), [255, 0, 0]);
        assert_eq!(at(0, 0), [255, 255, 255]);
        assert_eq!(at(6, 0), [9, 9, 9]);
        assert_eq!(at(7, 0), [0, 0, 255]);
    }
}
