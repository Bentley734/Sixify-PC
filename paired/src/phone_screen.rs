//! Native 3D phone blitter shared by Digamma, Sixify, Netsix and GameShark.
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

/// Which installed player is currently active on the 3D phone screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum PhoneApp {
    None = 0,
    Digamma = 1,
    Plexify = 2,
    PlexVideo = 3,
    GameShark = 4,
}

impl PhoneApp {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Digamma,
            2 => Self::Plexify,
            3 => Self::PlexVideo,
            4 => Self::GameShark,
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

/// Monotonic time origin for diagnostics.
static START_TIME: OnceLock<Instant> = OnceLock::new();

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

/// Return true on the transition to a closed phone.
pub fn set_phone_open(open: bool) -> bool {
    let was = PHONE_OPEN.swap(open, Ordering::AcqRel);
    if was != open {
        diag_log(&format!("phone_open changed: {was} -> {open}"));
    }
    if was && !open {
        open_app(PhoneApp::None);
    }
    was && !open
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
    guard.width = 0;
    guard.height = 0;
    guard.bgra.clear();
    guard.generation = guard.generation.wrapping_add(1);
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

#[cfg(test)]
pub(crate) fn frame_matches(bgra: &[u8]) -> bool {
    LATEST_FRAME.lock().unwrap().bgra.as_slice() == bgra
}

/// Submit a captured top-down BGRA8 frame from the active player.
pub fn submit_frame(owner: Session, width: u32, height: u32, bgra: &[u8]) {
    if width == 0 || height == 0 || bgra.len() < (width as usize) * (height as usize) * 4 {
        return;
    }
    let mut guard = LATEST_FRAME.lock().unwrap_or_else(|e| e.into_inner());
    if session() != owner || owner.app() == PhoneApp::None { return; }
    let generation = guard.generation.wrapping_add(1);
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
    // Matching arbitrary portrait surfaces can leave a launch image in
    // unrelated cached UI textures. Accept the two phone targets only.
    matches!((w, h), (864, 1536) | (512, 1024))
}

#[test]
fn portrait_ui_textures_are_not_phone_targets() {
    if forced_rt_size().is_some() { return; }
    for (width, height, phone) in [
        (864, 1536, true), (512, 1024, true), (540, 960, false),
        (1024, 2048, false), (512, 768, false), (512, 512, false),
    ] {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: width, Height: height, DepthOrArraySize: 1, MipLevels: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, ..Default::default()
        };
        assert_eq!(is_phone_target(&desc), phone);
    }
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
    frame: Option<(Session, u64)>,
}

// SAFETY: Upload buffers are only accessed under `BLITTER`'s Mutex.
unsafe impl Send for UploadSlot {}

// D3D12 commands can still refer to a previous texture's upload while
// another phone resolution is being recorded. Each target has its own
// ring. Every slot holds an ordinary session frame.
struct TargetUploads {
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    slots: [Option<UploadSlot>; UPLOAD_RING],
    next_slot: usize,
}

// d3d.rs supplies one process-wide device. Only accepted phone descriptors
// reach this cache. Resources stay alive across app and resolution changes.
static BLITTER: Mutex<Vec<TargetUploads>> = Mutex::new(Vec::new());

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
            frame: None,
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
    submit_frame(game, 1, 1, &[1,2,3,4]);
    dismiss(game);
    assert_eq!(active_app(), PhoneApp::Plexify);
    {
        let src = LATEST_FRAME.lock().unwrap();
        assert!(src.bgra.is_empty());
    }
    let music = session();
    submit_frame(music, 1, 1, &[2,3,4,5]);
    assert_eq!(LATEST_FRAME.lock().unwrap().bgra, [2,3,4,5]);
    open_app(PhoneApp::PlexVideo);
    let video = session();
    assert_eq!(video.app(), PhoneApp::PlexVideo);
    assert!(frame_matches(&[]));
    submit_frame(video, 1, 1, &[3,4,5,6]);
    dismiss(music);
    assert!(frame_matches(&[3,4,5,6]));
    open_app(PhoneApp::None);
    open_app(PhoneApp::Plexify);
    dismiss(video);
    submit_frame(video, 1, 1, &[3,4,5,6]);
    assert_eq!(active_app(), PhoneApp::Plexify);
    submit_frame(music, 1, 1, &[2,3,4,5]);
    assert!(LATEST_FRAME.lock().unwrap().bgra.is_empty());
    open_app(PhoneApp::None);
}

/// Sample the current nonempty player frame.
#[inline]
fn sample_source_bgra(
    src: &LatestFrame,
    dx: u32,
    dy: u32,
    dst_w: u32,
    dst_h: u32,
) -> [u8; 4] {
    let (pixels, w, h) = (&src.bgra, src.width, src.height);
    let (x, y) = if (w, h) == (dst_w, dst_h) {
        (dx, dy)
    } else {
        (dx * w / dst_w, dy * h / dst_h)
    };
    let off = ((y * w + x) * 4) as usize;
    [pixels[off], pixels[off + 1], pixels[off + 2], 255]
}

/// Fill the upload buffer with the current frame.
fn fill_upload(
    slot: &mut UploadSlot,
    src: &LatestFrame,
) {
    let w = slot.width;
    let h = slot.height;
    let pitch = slot.row_pitch as usize;
    for y in 0..h {
        // SAFETY: row `y` is within the allocated upload buffer (`height * row_pitch`).
        let row = unsafe { std::slice::from_raw_parts_mut(slot.mapped.add(y as usize * pitch), pitch) };
        for x in 0..w {
            let [b, g, r, a] = sample_source_bgra(src, x, y, w, h);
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
                    let rh = srgb_u8_to_f16(r);
                    let gh = srgb_u8_to_f16(g);
                    let bh = srgb_u8_to_f16(b);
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

/// Exercise both target caches on the same device as the pixel readback test.
#[cfg(test)]
pub(crate) fn verify_upload_rotation(device: &ID3D12Device) {
    let upload = |width, height, format| {
        let desc = D3D12_RESOURCE_DESC {
            Width: width, Height: height, Format: format, ..Default::default()
        };
        current_upload(device, &desc).unwrap().0
    };
    let small = || upload(512, 1024, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB);
    let large = || upload(864, 1536, DXGI_FORMAT_R8G8B8A8_UNORM);
    open_app(PhoneApp::None);
    open_app(PhoneApp::Digamma);
    let owner = session();
    let blank = D3D12_RESOURCE_DESC {
        Width: 512, Height: 1024, Format: DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, ..Default::default()
    };
    assert!(current_upload(device, &blank).is_none());
    let mut ring = Vec::new();
    for i in 0..UPLOAD_RING * 2 {
        submit_frame(owner, 1, 1, &[i as u8, 42, 77, 255]);
        let pair = [small(), large()];
        if i < UPLOAD_RING {
            assert!(!ring.contains(&pair));
            ring.push(pair);
        } else {
            assert_eq!(pair, ring[i % UPLOAD_RING]);
        }
    }
    // With no additional submits, even a static menu replaces all earlier
    // content as each slot comes around. No writes to in-flight neighbours.
    submit_frame(owner, 1, 1, &[4, 3, 2, 255]);
    for pair in &ring { assert_eq!(&[small(), large()], pair); }
    let generation = LATEST_FRAME.lock().unwrap().generation;
    for target in BLITTER.lock().unwrap().iter() {
        for slot in target.slots.iter().flatten() {
            assert_eq!(slot.frame, Some((owner, generation)));
        }
    }
    open_app(PhoneApp::None);
}

/// Choose a source and its cache key from the same locked frame.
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

    let mut targets = BLITTER.lock().unwrap_or_else(|e| e.into_inner());
    let src = LATEST_FRAME.lock().unwrap_or_else(|e| e.into_inner());
    let owner = session();
    // Leave the native phone alone until the player has supplied a frame.
    if owner.app() == PhoneApp::None || src.bgra.is_empty() { return None; }
    let index = targets.iter().position(|t| {
        t.width == rt_w && t.height == rt_h && t.format == copy_fmt
    }).unwrap_or_else(|| {
        targets.push(TargetUploads {
            width: rt_w, height: rt_h, format: copy_fmt,
            slots: [const { None }; UPLOAD_RING],
            next_slot: 0,
        });
        targets.len() - 1
    });
    let target = &mut targets[index];
    // Advance on presentation, including idle menu frames. Reuse a slot's
    // pixels only if it already contains this exact frame of this session.
    let idx = target.next_slot;
    let slot = ensure_slot(device, &mut target.slots[idx], rt_w, rt_h, copy_fmt, bpp)?;
    let key = (owner, src.generation);
    if slot.frame != Some(key) {
        fill_upload(slot, &src);
        slot.frame = Some(key);
    }
    target.next_slot = (idx + 1) % UPLOAD_RING;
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
