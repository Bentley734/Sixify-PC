//! Native 3D phone blitter shared by Digamma and Plexify.
//! Atomically switch frames on app changes, preserving the game's pipeline state.

#![allow(dead_code)] // (kept as ported: the pad's X / Y actions, the phone-open state)

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;


/// Whether the in-game phone UI app (`CELLPHONE`) is currently open.
static PHONE_OPEN: AtomicBool = AtomicBool::new(false);

/// Which custom web app is currently active on the 3D phone screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum PhoneApp {
    None = 0,
    Digamma = 1,
    Plexify = 2,
}

impl PhoneApp {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Digamma,
            2 => Self::Plexify,
            _ => Self::None,
        }
    }
}

/// The low byte identifies the app and the high bytes distinguish launches.
/// A frame rendered during a switch must never overwrite a later session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Session(u64);
impl Session {
    pub fn app(self) -> PhoneApp { PhoneApp::from_u8(self.0 as u8) }
}
static ACTIVE: AtomicU64 = AtomicU64::new(0);
pub fn session() -> Session { Session(ACTIVE.load(Ordering::Acquire)) }

/// Whether the phone YouTube feature has been enabled for this run.
static FEATURE_ENABLED: AtomicBool = AtomicBool::new(false);

/// Generation counter incremented whenever a new WebView2 frame is submitted.
static FRAME_GEN: AtomicU64 = AtomicU64::new(0);

/// Virtual cursor position in normalized phone-screen coordinates (`0.0..=1.0`),
/// stored as `f32::to_bits()`.
static CURSOR_X: AtomicU32 = AtomicU32::new(0x3f00_0000); // 0.5
static CURSOR_Y: AtomicU32 = AtomicU32::new(0x3f00_0000); // 0.5
static CURSOR_VISIBLE: AtomicBool = AtomicBool::new(false);
/// Whether the cursor is over something the page can click (the hand).
static CURSOR_POINTER: AtomicBool = AtomicBool::new(false);

/// Whether the page is a Short (the arrows and the pad change Short).
static ON_SHORTS: AtomicBool = AtomicBool::new(false);

pub fn set_on_shorts(on: bool) {
    ON_SHORTS.store(on, Ordering::Relaxed);
}

pub fn on_shorts() -> bool {
    is_youtube_open() && ON_SHORTS.load(Ordering::Relaxed)
}

pub fn set_cursor_pointer(on: bool) {
    CURSOR_POINTER.store(on, Ordering::Relaxed);
}

/// The arrow (hot spot: its tip, top left).
const ARROW: [&str; 14] = [
    "#",
    "##",
    "#.#",
    "#..#",
    "#...#",
    "#....#",
    "#.....#",
    "#......#",
    "#.......#",
    "#....#####",
    "#..#..#",
    "#.# #..#",
    "##  #..#",
    "     ##",
];

/// The hand over something to click: the middle finger up (hot spot: its tip).
const HAND: [&str; 15] = [
    "      ##",
    "     #..#",
    "     #..#",
    "     #..#",
    "     #..#",
    "   ###..###",
    "  #..#..#..##",
    "  #..#..#..#.#",
    "###..........#",
    "#..#.........#",
    " #...........#",
    "  #..........#",
    "   #........#",
    "    #.......#",
    "    #########",
];
const HAND_HOT_X: i32 = 6;

/// The cursor's pixel at (`dx`, `dy`) from the hot spot, if it covers it.
fn cursor_pixel(pointer: bool, dx: i32, dy: i32, scale: i32) -> Option<[u8; 4]> {
    let (rows, hot_x): (&[&str], i32) = if pointer { (&HAND, HAND_HOT_X) } else { (&ARROW, 0) };
    let col = (dx + hot_x * scale).div_euclid(scale);
    let row = dy.div_euclid(scale);
    if dy < 0 || col < 0 {
        return None;
    }
    match rows.get(row as usize)?.as_bytes().get(col as usize)? {
        b'#' => Some([0, 0, 0, 255]),
        b'.' => Some([255, 255, 255, 255]),
        _ => None,
    }
}

/// Latest matched 3D phone render target dimensions (packed `(w << 16) | h`)
/// for diagnostics / logging.
static MATCHED_RT_DIMS: AtomicU32 = AtomicU32::new(0);

/// Monotonic start instant for diagnostic timestamps and splash timing.
static START_TIME: OnceLock<Instant> = OnceLock::new();
static APP_OPENED_MS: AtomicU64 = AtomicU64::new(0);
const SPLASH_MS: u64 = 1_000;
const SPLASH: &[u8; 864 * 1536 * 4] = include_bytes!("../build/splash.bgra");

pub(crate) fn splash_active() -> bool {
    let opened = APP_OPENED_MS.load(Ordering::Acquire);
    let now = start_time().elapsed().as_millis() as u64;
    active_app() == PhoneApp::Digamma && now.saturating_sub(opened) < SPLASH_MS
}

#[cfg(test)]
#[test]
fn splash_lasts_one_second_per_open() {
    open_app(PhoneApp::None);
    open_app(PhoneApp::Digamma);
    assert!(splash_active());
    let opened = APP_OPENED_MS.load(Ordering::Acquire);
    assert_eq!(SPLASH_MS, 1000);
    std::thread::sleep(std::time::Duration::from_millis(5));
    open_app(PhoneApp::Digamma);
    assert_eq!(APP_OPENED_MS.load(Ordering::Acquire), opened);
    open_app(PhoneApp::None);
    assert!(!splash_active());
    open_app(PhoneApp::Digamma);
    assert!(splash_active());
    assert!(APP_OPENED_MS.load(Ordering::Acquire) > opened);
    open_app(PhoneApp::None);
}

/// Persistent diagnostic log file (`%TEMP%\victory-phone-yt.log`) so runtime
/// diagnostics are always inspectable even when launched from the GUI launcher.
static DIAG_FILE: OnceLock<Mutex<Option<std::fs::File>>> = OnceLock::new();

fn start_time() -> Instant {
    *START_TIME.get_or_init(Instant::now)
}

pub fn diag_log_path() -> PathBuf {
    crate::home().join(format!("{}.log", crate::MOD_NAME))
}

/// Appends one timestamped diagnostic line to `%TEMP%\victory-phone-yt.log`.
pub fn diag_log(msg: &str) {
    let elapsed_ms = start_time().elapsed().as_millis();
    let lock = DIAG_FILE.get_or_init(|| {
        let path = diag_log_path();
        let file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(path)
            .ok();
        Mutex::new(file)
    });
    if let Ok(mut guard) = lock.lock()
        && let Some(ref mut f) = *guard
    {
        let _ = writeln!(f, "[{elapsed_ms:>8}ms] {msg}");
        let _ = f.flush();
    }
}

/// Input events forwarded from the game window / gamepad to the WebView2 host.
#[derive(Clone, Debug)]
pub enum PhoneInput {
    MouseMove { nx: f32, ny: f32 },
    MouseButton { nx: f32, ny: f32, down: bool, right: bool },
    MouseWheel { delta_y: i32 },
    Key { vk: u16, down: bool },
    Char(char),
    PadClick(bool),
    PadScroll(i32),
    PadBack,
    PadSearch,
    PadPlayPause,
    /// The next (1) or previous (-1) Short.
    Short(i32),
}

static INPUT_QUEUE: Mutex<Vec<PhoneInput>> = Mutex::new(Vec::new());

struct LatestFrame {
    width: u32,
    height: u32,
    /// Top-down BGRA8 pixels (`width * height * 4`).
    bgra: Vec<u8>,
    generation: u64,
}

static LATEST_FRAME: Mutex<LatestFrame> = Mutex::new(LatestFrame {
    width: 0,
    height: 0,
    bgra: Vec::new(),
    generation: 0,
});

/// Mark the phone YouTube feature enabled (called when hooks install).
pub fn set_feature_enabled(enabled: bool) {
    FEATURE_ENABLED.store(enabled, Ordering::Relaxed);
}

pub fn feature_enabled() -> bool {
    FEATURE_ENABLED.load(Ordering::Relaxed)
}

pub fn set_phone_open(open: bool) {
    let was = PHONE_OPEN.swap(open, Ordering::AcqRel);
    if was != open {
        diag_log(&format!("phone_open changed: {was} -> {open}"));
    }
    if was && !open {
        open_app(PhoneApp::None);
    }
}

pub fn active_app() -> PhoneApp {
    session().app()
}

pub fn open_app(app: PhoneApp) {
    change_app(app, None);
}

pub fn dismiss(previous: Session) {
    change_app(PhoneApp::None, Some(previous));
}

fn change_app(app: PhoneApp, expected: Option<Session>) {
    let mut guard = LATEST_FRAME.lock().unwrap_or_else(|e| e.into_inner());
    let current = session();
    if expected.is_some_and(|s| s != current) || current.app() == app {
        return;
    }
    let open = app != PhoneApp::None;
    if open {
        APP_OPENED_MS.store(start_time().elapsed().as_millis() as u64, Ordering::Release);
    }
    guard.width = 0;
    guard.height = 0;
    guard.bgra.clear();
    guard.generation = FRAME_GEN.fetch_add(1, Ordering::Relaxed) + 1;
    ACTIVE.store((current.0 & !255).wrapping_add(256) | app as u64, Ordering::Release);
    drop(guard);
    diag_log(&format!("phone_app changed: {:?} -> {app:?}", current.app()));
    set_cursor_norm(0.5, 0.5, false);
}

pub fn is_youtube_open() -> bool {
    active_app() != PhoneApp::None
}

/// True when YouTube is open on the phone and the F1 menu is not covering it,
/// so keyboard/gamepad controls should drive YouTube instead of game actions.
pub fn is_capturing_input() -> bool {
    is_youtube_open()
}

pub fn set_cursor_norm(nx: f32, ny: f32, visible: bool) {
    let x = nx.clamp(0.0, 1.0);
    let y = ny.clamp(0.0, 1.0);
    CURSOR_X.store(x.to_bits(), Ordering::Relaxed);
    CURSOR_Y.store(y.to_bits(), Ordering::Relaxed);
    CURSOR_VISIBLE.store(visible, Ordering::Relaxed);
}

pub fn move_cursor_delta(dx: f32, dy: f32) -> (f32, f32) {
    let x = (f32::from_bits(CURSOR_X.load(Ordering::Relaxed)) + dx).clamp(0.0, 1.0);
    let y = (f32::from_bits(CURSOR_Y.load(Ordering::Relaxed)) + dy).clamp(0.0, 1.0);
    CURSOR_X.store(x.to_bits(), Ordering::Relaxed);
    CURSOR_Y.store(y.to_bits(), Ordering::Relaxed);
    CURSOR_VISIBLE.store(true, Ordering::Relaxed);
    (x, y)
}

pub fn cursor_norm() -> (f32, f32, bool) {
    (
        f32::from_bits(CURSOR_X.load(Ordering::Relaxed)),
        f32::from_bits(CURSOR_Y.load(Ordering::Relaxed)),
        CURSOR_VISIBLE.load(Ordering::Relaxed),
    )
}

/// Submit a captured top-down BGRA8 frame from the active player.
pub fn submit_frame(owner: Session, width: u32, height: u32, bgra: &[u8]) {
    if width == 0 || height == 0 || bgra.len() < (width as usize) * (height as usize) * 4 {
        return;
    }
    let mut guard = LATEST_FRAME.lock().unwrap_or_else(|e| e.into_inner());
    if session() != owner || owner.app() == PhoneApp::None { return; }
    let generation = FRAME_GEN.fetch_add(1, Ordering::Relaxed) + 1;
    guard.width = width;
    guard.height = height;
    guard.bgra.clear();
    guard.bgra.extend_from_slice(&bgra[..(width as usize) * (height as usize) * 4]);
    guard.generation = generation;
    if generation == 1 || generation == 30 {
        diag_log(&format!("Phone submitted frame #{generation} ({width}x{height})"));
    }
}

pub fn push_input(ev: PhoneInput) {
    let mut q = INPUT_QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if q.len() < 256 {
        q.push(ev);
    }
}

pub fn take_inputs() -> Vec<PhoneInput> {
    std::mem::take(&mut *INPUT_QUEUE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Optional explicit render target size override via `LARP_PHONE_RT=WxH`.
fn forced_rt_size() -> Option<(u32, u32)> {
    static OVERRIDE: OnceLock<Option<(u32, u32)>> = OnceLock::new();
    *OVERRIDE.get_or_init(|| {
        let val = std::env::var("LARP_PHONE_RT").ok()?;
        let (w, h) = val.trim().split_once('x').or_else(|| val.trim().split_once('X'))?;
        Some((w.parse().ok()?, h.parse().ok()?))
    })
}

/// Returns whether a 2D guest render target matches the 3D in-game phone screen.
fn matches_phone_rt(desc: &D3D12_RESOURCE_DESC) -> bool {
    if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
        || desc.DepthOrArraySize != 1
        || desc.SampleDesc.Count != 1
    {
        return false;
    }
    let w = desc.Width as u32;
    let h = desc.Height;
    if let Some((fw, fh)) = forced_rt_size() {
        return w == fw && h == fh;
    }
    // Exact native MV_Phone resolution from phone_host.xml (864x1536), or any
    // portrait 9:16-ish render target (height > width, 200..=1400 wide).
    if w == 864 && h == 1536 {
        return true;
    }
    if h > w && (200..=1400).contains(&w) && (360..=2400).contains(&h) {
        let aspect = w as f32 / h as f32;
        return (0.40..=0.72).contains(&aspect);
    }
    false
}

/// Map typeless formats to concrete copy-compatible DXGI formats.
fn concrete_format(fmt: DXGI_FORMAT) -> Option<(DXGI_FORMAT, u32)> {
    match fmt {
        DXGI_FORMAT_R8G8B8A8_UNORM
        | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
        | DXGI_FORMAT_R8G8B8A8_TYPELESS => Some((DXGI_FORMAT_R8G8B8A8_UNORM, 4)),
        DXGI_FORMAT_B8G8R8A8_UNORM
        | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB
        | DXGI_FORMAT_B8G8R8A8_TYPELESS => Some((DXGI_FORMAT_B8G8R8A8_UNORM, 4)),
        DXGI_FORMAT_R10G10B10A2_UNORM | DXGI_FORMAT_R10G10B10A2_TYPELESS => {
            Some((DXGI_FORMAT_R10G10B10A2_UNORM, 4))
        }
        DXGI_FORMAT_R16G16B16A16_FLOAT | DXGI_FORMAT_R16G16B16A16_TYPELESS => {
            Some((DXGI_FORMAT_R16G16B16A16_FLOAT, 8))
        }
        _ => None,
    }
}

pub(crate) const UPLOAD_RING: usize = 6;

struct UploadSlot {
    resource: ID3D12Resource,
    mapped: *mut u8,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    row_pitch: u32,
}

// SAFETY: Upload buffers are only accessed under `BLITTER`'s Mutex.
unsafe impl Send for UploadSlot {}

struct Blitter {
    slots: [Option<UploadSlot>; UPLOAD_RING],
    next_slot: usize,
    last_uploaded_gen: u64,
    last_cursor_key: u64,
    last_slot_used: usize,
    blit_count: u64,
}

static BLITTER: Mutex<Blitter> = Mutex::new(Blitter {
    slots: [const { None }; UPLOAD_RING],
    next_slot: 0,
    last_uploaded_gen: u64::MAX,
    last_cursor_key: u64::MAX,
    last_slot_used: 0,
    blit_count: 0,
});

/// Unique render-target descriptors observed while YouTube is open, logged once
/// each to `%TEMP%\victory-phone-yt.log` to guarantee exact RT identification.
static SEEN_RTS: Mutex<Vec<(u32, u32, i32, u16, u32, &'static str)>> = Mutex::new(Vec::new());

fn note_rt_seen(desc: &D3D12_RESOURCE_DESC, copy_flags: u32, matched: bool, tag: &'static str) {
    let key = (
        desc.Width as u32,
        desc.Height,
        desc.Format.0,
        desc.MipLevels,
        desc.SampleDesc.Count,
        tag,
    );
    let mut seen = SEEN_RTS.lock().unwrap_or_else(|e| e.into_inner());
    if seen.len() < 96 && !seen.contains(&key) {
        seen.push(key);
        diag_log(&format!(
            "RT seen [{tag}]: {}x{} fmt={} mips={} samples={} array={} flags={:#x} matched={matched}",
            desc.Width,
            desc.Height,
            desc.Format.0,
            desc.MipLevels,
            desc.SampleDesc.Count,
            desc.DepthOrArraySize,
            copy_flags,
        ));
    }
}

fn ensure_slot<'a>(
    device: &ID3D12Device,
    slot: &'a mut Option<UploadSlot>,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    bpp: u32,
) -> Option<&'a mut UploadSlot> {
    let row_pitch = (width * bpp).next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT);
    let needs_alloc = match slot {
        Some(s) => s.width != width || s.height != height || s.format != format,
        None => true,
    };
    if needs_alloc {
        let total_bytes = (row_pitch as u64) * (height as u64);
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_UPLOAD,
            ..Default::default()
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: total_bytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_UNKNOWN,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut resource: Option<ID3D12Resource> = None;
        // SAFETY: valid device, upload heap, buffer desc.
        let res = unsafe {
            device.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &desc,
                D3D12_RESOURCE_STATE_GENERIC_READ,
                None,
                &mut resource,
            )
        };
        if let Err(e) = res {
            tracing::warn!(%e, width, height, "phone-yt: failed to allocate upload buffer");
            diag_log(&format!("upload alloc failed {width}x{height}: {e}"));
            return None;
        }
        let resource = resource?;
        let mut mapped = std::ptr::null_mut();
        let read_range = D3D12_RANGE { Begin: 0, End: 0 };
        // SAFETY: persistently mapping upload buffer for CPU writes.
        if let Err(e) = unsafe { resource.Map(0, Some(&read_range), Some(&mut mapped)) } {
            tracing::warn!(%e, "phone-yt: failed to map upload buffer");
            return None;
        }
        *slot = Some(UploadSlot {
            resource,
            mapped: mapped.cast::<u8>(),
            width,
            height,
            format,
            row_pitch,
        });
    }
    slot.as_mut()
}

/// Convert sRGB byte `0..=255` to linear IEEE-754 half-float (`u16`).
#[inline]
fn srgb_u8_to_f16(v: u8) -> u16 {
    let c = (v as f32) * (1.0 / 255.0);
    let lin = if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    };
    f32_to_f16(lin)
}

#[inline]
fn f32_to_f16(f: f32) -> u16 {
    let bits = f.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    let mant = bits & 0x007f_ffff;
    if exp <= 0 {
        sign
    } else if exp >= 31 {
        sign | 0x7c00
    } else {
        sign | ((exp as u16) << 10) | ((mant >> 13) as u16)
    }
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

#[test]
fn frames_and_close_requests_cannot_cross_sessions() {
    open_app(PhoneApp::Digamma);
    let game = session();
    open_app(PhoneApp::Plexify);
    assert!(!splash_active());
    submit_frame(game, 1, 1, &[1,2,3,4]);
    dismiss(game);
    assert_eq!(active_app(), PhoneApp::Plexify);
    {
        let src = LATEST_FRAME.lock().unwrap();
        assert!(src.bgra.is_empty());
        assert_eq!(sample_source_bgra(&src, false, 0,0,1,1), [0x22,0x17,0x13,255]);
    }
    let music = session();
    submit_frame(music, 1, 1, &[2,3,4,5]);
    assert_eq!(LATEST_FRAME.lock().unwrap().bgra, [2,3,4,5]);
    open_app(PhoneApp::None);
    open_app(PhoneApp::Plexify);
    submit_frame(music, 1, 1, &[2,3,4,5]);
    assert!(LATEST_FRAME.lock().unwrap().bgra.is_empty());
    open_app(PhoneApp::None);
}

/// Sample the full portrait artwork or the latest player frame.
#[inline]
fn sample_source_bgra(
    src: &LatestFrame,
    show_splash: bool,
    dx: u32,
    dy: u32,
    dst_w: u32,
    dst_h: u32,
) -> [u8; 4] {
    let (pixels, w, h) = if show_splash {
        (&SPLASH[..], 864, 1536)
    } else if src.bgra.is_empty() {
        // The music player may still be initializing its first frame.
        return [0x22, 0x17, 0x13, 0xff];
    } else {
        (&src.bgra[..], src.width, src.height)
    };
    let (x, y) = if (w, h) == (dst_w, dst_h) {
        (dx, dy)
    } else {
        (dx * w / dst_w, dy * h / dst_h)
    };
    let off = ((y * w + x) * 4) as usize;
    [pixels[off], pixels[off + 1], pixels[off + 2], 255]
}

/// Fill `slot.mapped` with the scaled/converted frame plus optional cursor dot.
fn fill_upload(
    slot: &mut UploadSlot,
    src: &LatestFrame,
    show_splash: bool,
    cursor: (f32, f32, bool),
    dst_srgb: bool,
) {
    let w = slot.width;
    let h = slot.height;
    let pitch = slot.row_pitch as usize;
    let cx = (cursor.0 * w as f32) as i32;
    let cy = (cursor.1 * h as f32) as i32;
    let show_cursor = false;
    let scale = ((w.min(h) as f32) / 300.0).round().max(2.0) as i32;
    let pointer = CURSOR_POINTER.load(Ordering::Relaxed);
    let (top, bottom) = (cy, cy + 16 * scale);

    for y in 0..h {
        // SAFETY: row `y` is within the allocated upload buffer (`height * row_pitch`).
        let row = unsafe { std::slice::from_raw_parts_mut(slot.mapped.add(y as usize * pitch), pitch) };
        let dy_c = y as i32 - cy;
        let cursor_row = show_cursor && (top..bottom).contains(&(y as i32));

        for x in 0..w {
            let mut bgra = sample_source_bgra(src, show_splash, x, y, w, h);

            if cursor_row && let Some(px) = cursor_pixel(pointer, x as i32 - cx, dy_c, scale) {
                bgra = px;
            }

            let (b, g, r, a) = (bgra[0], bgra[1], bgra[2], bgra[3]);
            match slot.format {
                DXGI_FORMAT_R8G8B8A8_UNORM => {
                    let o = (x as usize) * 4;
                    row[o] = r;
                    row[o + 1] = g;
                    row[o + 2] = b;
                    row[o + 3] = a;
                }
                DXGI_FORMAT_B8G8R8A8_UNORM => {
                    let o = (x as usize) * 4;
                    row[o] = b;
                    row[o + 1] = g;
                    row[o + 2] = r;
                    row[o + 3] = a;
                }
                DXGI_FORMAT_R10G10B10A2_UNORM => {
                    let r10 = ((r as u32) * 1023 / 255) & 0x3ff;
                    let g10 = ((g as u32) * 1023 / 255) & 0x3ff;
                    let b10 = ((b as u32) * 1023 / 255) & 0x3ff;
                    let packed = r10 | (g10 << 10) | (b10 << 20) | (3u32 << 30);
                    let o = (x as usize) * 4;
                    row[o..o + 4].copy_from_slice(&packed.to_le_bytes());
                }
                DXGI_FORMAT_R16G16B16A16_FLOAT => {
                    let rh = if dst_srgb { f32_to_f16(r as f32 / 255.0) } else { srgb_u8_to_f16(r) };
                    let gh = if dst_srgb { f32_to_f16(g as f32 / 255.0) } else { srgb_u8_to_f16(g) };
                    let bh = if dst_srgb { f32_to_f16(b as f32 / 255.0) } else { srgb_u8_to_f16(b) };
                    let ah = 0x3c00u16; // 1.0f16
                    let o = (x as usize) * 8;
                    row[o..o + 2].copy_from_slice(&rh.to_le_bytes());
                    row[o + 2..o + 4].copy_from_slice(&gh.to_le_bytes());
                    row[o + 4..o + 6].copy_from_slice(&bh.to_le_bytes());
                    row[o + 6..o + 8].copy_from_slice(&ah.to_le_bytes());
                }
                _ => {}
            }
        }
    }
}

/// Whether a texture is the 3D phone screen's render target (a portrait colour
/// target of a format we can fill).
pub(crate) fn is_phone_target(desc: &D3D12_RESOURCE_DESC) -> bool {
    (desc.Flags.0 & D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET.0) != 0
        && desc.MipLevels <= 1
        && matches_phone_rt(desc)
        && concrete_format(desc.Format).is_some()
}

/// The upload buffer holding the current web frame (plus cursor or splash)
/// for a target of `desc`, refilled when the frame or the cursor changed.
/// Returns the buffer and its footprint for `CopyTextureRegion`.
pub(crate) fn current_upload(
    device: &ID3D12Device,
    desc: &D3D12_RESOURCE_DESC,
) -> Option<(ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)> {
    let (copy_fmt, bpp) = concrete_format(desc.Format)?;
    let rt_w = desc.Width as u32;
    let rt_h = desc.Height;
    let packed_dims = (rt_w << 16) | (rt_h & 0xffff);
    if MATCHED_RT_DIMS.swap(packed_dims, Ordering::Relaxed) != packed_dims {
        diag_log(&format!("LOCKED ONTO 3D phone screen RT: {rt_w}x{rt_h} fmt={}", desc.Format.0));
    }
    note_rt_seen(desc, desc.Flags.0 as u32, true, "barrier");

    let mut blitter = BLITTER.lock().unwrap_or_else(|e| e.into_inner());
    let cursor = (0.0_f32, 0.0_f32, false);
    let owner = session();
    let app = owner.app();
    if app == PhoneApp::None { return None; }
    let src_gen = FRAME_GEN.load(Ordering::Relaxed);
    // The launch frame is static. Upload it once and invalidate on expiry.
    let in_min_splash = splash_active();
    let cursor_key = (((cursor.0.to_bits() as u64) << 33) | ((cursor.1.to_bits() as u64) << 1) | (cursor.2 as u64))
        ^ ((in_min_splash as u64) << 1)
        ^ ((app as u64) << 60)
        ^ ((CURSOR_POINTER.load(Ordering::Relaxed) as u64) << 62);
    let needs_upload = blitter.last_uploaded_gen != src_gen
        || blitter.last_cursor_key != cursor_key
        || blitter.slots[blitter.last_slot_used]
            .as_ref()
            .is_none_or(|s| s.width != rt_w || s.height != rt_h || s.format != copy_fmt);
    let slot_idx = if needs_upload {
        let idx = blitter.next_slot % UPLOAD_RING;
        blitter.next_slot = blitter.next_slot.wrapping_add(1);
        let slot = ensure_slot(device, &mut blitter.slots[idx], rt_w, rt_h, copy_fmt, bpp)?;
        let src = LATEST_FRAME.lock().unwrap_or_else(|e| e.into_inner());
        if session() != owner { return None; }
        let empty = src.width == 0 || src.height == 0 || src.bgra.is_empty();
        let show_splash = app == PhoneApp::Digamma && (in_min_splash || empty);
        let dst_srgb = matches!(desc.Format, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB);
        fill_upload(slot, &src, show_splash, cursor, dst_srgb);
        blitter.last_uploaded_gen = src.generation;
        blitter.last_cursor_key = cursor_key;
        blitter.last_slot_used = idx;
        idx
    } else {
        blitter.last_slot_used
    };
    blitter.blit_count += 1;
    if blitter.blit_count == 1 || blitter.blit_count == 60 {
        diag_log(&format!("blit #{} into {rt_w}x{rt_h} (src_gen={src_gen})", blitter.blit_count));
    }
    if session() != owner { return None; }
    let slot = blitter.slots[slot_idx].as_ref()?;
    Some((
        slot.resource.clone(),
        D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
            Offset: 0,
            Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                Format: slot.format,
                Width: slot.width,
                Height: slot.height,
                Depth: 1,
                RowPitch: slot.row_pitch,
            },
        },
    ))
}
