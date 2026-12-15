//! Per-app menu styles shared by iFruit icons and launch frames. SPDX-License-Identifier: GPL-3.0-only
use super::player::{HEIGHT, WIDTH};
use crate::phone_screen::PhoneApp;
use std::io::Read;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::Win32::{
    Foundation::{E_INVALIDARG, RPC_E_CHANGED_MODE},
    Graphics::Imaging::{
        CLSID_WICImagingFactory, CLSID_WICPngDecoder, GUID_WICPixelFormat32bppBGRA,
        IWICBitmapDecoder, IWICImagingFactory,
        WICConvertBitmapSource, WICDecodeMetadataCacheOnDemand,
    },
    System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize},
};

const IPHONE: usize = 0;
const MENU_STYLE: usize = 6; // pc/ui.h, independent of the controller skin at byte 0
const VICE_PINK_DARK: usize = 7;
const COUNT: usize = 8;
pub(super) const APPS: [PhoneApp; 3] = [PhoneApp::Digamma, PhoneApp::Plexify, PhoneApp::PlexVideo];

// One manifest in pc/ui.h order. Only the selected splash is decoded.
// Use distinct caches so a theme change in one app cannot retheme the others.
pub(super) struct ThemeSet {
    pub icons: [&'static [u8; 256*256*4]; COUNT],
    art: [&'static [u8]; COUNT],
    default: usize,
    selected: AtomicUsize,
}

macro_rules! styles {
    ($dir:literal, $fallback:expr) => {
        styles!($dir, $fallback, "iphone", "iphone-dark", "liquid-glass", "liquid-glass-dark",
                "golden-hour", "vice-pink", "golden-hour-dark", "vice-pink-dark")
    };
    ($dir:literal, $fallback:expr, $($name:literal),+) => {
        ThemeSet {
            icons: [$(include_bytes!(concat!("../../assets/icons/", $dir, $name, ".rgba"))),+],
            art: [$(include_bytes!(concat!("../../assets/intro/", $dir, $name, ".png"))),+],
            default: $fallback,
            selected: AtomicUsize::new($fallback),
        }
    };
}

pub(super) static DIGAMMA: ThemeSet = styles!("", IPHONE);
pub(super) static SIXIFY: ThemeSet = styles!("spotify/", VICE_PINK_DARK);
pub(super) static NETSIX: ThemeSet = styles!("plex/", VICE_PINK_DARK);

fn themes(app: PhoneApp) -> Option<&'static ThemeSet> {
    match app {
        PhoneApp::Digamma => Some(&DIGAMMA),
        PhoneApp::Plexify => Some(&SIXIFY),
        PhoneApp::PlexVideo => Some(&NETSIX),
        PhoneApp::None => None,
    }
}

pub(super) fn selected(app: PhoneApp) -> usize {
    themes(app).map_or(0, |set| set.selected.load(Ordering::Acquire))
}

// Keep the menu (also the launch frame) separate from the effective home icon.
// The players store zero for Match theme and 1..=8 for a fixed icon.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Appearance {
    pub menu: usize,
    icon: usize,
}

impl Appearance {
    fn new(menu: usize, choice: u8) -> Self {
        let icon = match choice as usize {
            1..=COUNT => choice as usize - 1,
            _ => menu,
        };
        Self { menu, icon }
    }
}

// Read only on startup, launch, change and exit. Tile lookups never touch disk.
// Return the menu style for the splash, even when the icon is pinned.
pub(super) fn refresh(app: PhoneApp) -> usize {
    let Some(set) = themes(app) else { return IPHONE };
    let appearance = current(app);
    set.selected.store(appearance.icon, Ordering::Release);
    appearance.menu
}

pub(super) fn current(app: PhoneApp) -> Appearance {
    let default = Appearance::new(themes(app).map_or(IPHONE, |set| set.default), 0);
    let Some(player) = super::player::player_path(app) else { return default };
    let open = |name| std::fs::File::open(player.with_file_name(name)).ok();
    match app {
        PhoneApp::Digamma => {
            // A sidecar keeps every existing skin profile byte-compatible.
            let menu = open("preferences.bin").map(read_style).unwrap_or(IPHONE);
            let mut bytes = [0; 2];
            let choice = match open("icon.bin").and_then(|mut f| f.read(&mut bytes).ok()) {
                Some(1) => bytes[0],
                _ => 0,
            };
            Appearance::new(menu, choice)
        }
        PhoneApp::Plexify => open("settings.txt").and_then(music_style).unwrap_or(default),
        PhoneApp::PlexVideo => open("prefs.bin").and_then(video_style).unwrap_or(default),
        PhoneApp::None => default,
    }
}

// The optional sixth field must be on the same line as the repeat setting.
// Keep legacy output values and invalid overrides independent of the menu.
fn music_style(reader: impl Read) -> Option<Appearance> {
    let mut record = String::new();
    reader.take(256).read_to_string(&mut record).ok()?;
    let mut remaining = record.as_str();
    let mut field = || {
        let next = remaining.trim_ascii_start();
        let end = next.find(|c: char| c.is_ascii_whitespace()).unwrap_or(next.len());
        remaining = &next[end..];
        &next[..end]
    };
    if field() != "Plexify-PC" || field() != "1" { return None; }
    let style = field().parse::<usize>().ok()?;
    let _output = field().parse::<i32>().ok()?;
    let volume = field().parse::<u32>().ok()?;
    let _shuffle = field().parse::<i32>().ok()?;
    let _repeat = field().parse::<i32>().ok()?;
    if style >= COUNT || volume > 100 { return None; }
    let line = remaining.split('\n').next().unwrap_or_default();
    let choice = match line.trim_ascii().as_bytes() {
        [digit @ b'0'..=b'8'] if line.starts_with([' ', '\t']) && line.len() < 31 => *digit - b'0',
        _ => 0,
    };
    Some(Appearance::new(style, choice))
}

fn video_style(mut reader: impl Read) -> Option<Appearance> {
    // Old files contain quality and volume with an optional menu byte.
    let mut prefs = [0; 4];
    reader.read_exact(&mut prefs[..3]).ok()?;
    if reader.read_exact(&mut prefs[3..]).is_err() { prefs[3] = 0; }
    let style = prefs[2] as usize;
    Some(Appearance::new(if style < COUNT { style } else { VICE_PINK_DARK }, prefs[3]))
}

fn read_style(reader: impl Read) -> usize {
    // Mirror pc/player.c. Custom profiles append a version byte followed
    // by an aligned 260-unit UTF-16 name. Read one extra byte to detect oversize.
    let mut bytes = Vec::new();
    if reader.take(533).read_to_end(&mut bytes).is_err() { return IPHONE; }
    match bytes.len() {
        6 => return IPHONE, // Legacy profile predating menu styles.
        7 | 8 | 10 => {}
        528 if bytes[7] == 1 => {}
        530 if bytes[8] == 2 => {}
        532 if bytes[10] == 3 => {}
        _ => return IPHONE,
    }
    let style = bytes[MENU_STYLE] as usize;
    if style < COUNT { style } else { IPHONE }
}

pub(super) fn frame(app: PhoneApp, style: usize) -> windows::core::Result<Vec<u8>> {
    let set = themes(app).ok_or_else(|| windows::core::Error::from_hresult(E_INVALIDARG))?;
    struct ComGuard;
    impl Drop for ComGuard {
        fn drop(&mut self) {
            // SAFETY: one guard per successful initialization on this worker.
            unsafe { CoUninitialize() }
        }
    }

    // SAFETY: the worker owns these interfaces and drops them before the guard.
    // The read-only memory stream is backed by static, embedded PNG data.
    unsafe {
        let _com = match CoInitializeEx(None, COINIT_MULTITHREADED) {
            RPC_E_CHANGED_MODE => None, // Reuse the worker's existing apartment.
            status => {
                status.ok()?;
                Some(ComGuard)
            }
        };
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(set.art.get(style).copied().unwrap_or(set.art[set.default]))?;
        let decoder: IWICBitmapDecoder =
            CoCreateInstance(&CLSID_WICPngDecoder, None, CLSCTX_INPROC_SERVER)?;
        decoder.Initialize(&stream, WICDecodeMetadataCacheOnDemand)?;
        let image = decoder.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        image.GetSize(&mut w, &mut h)?;
        if (w, h) != (WIDTH, HEIGHT) {
            return Err(windows::core::Error::from_hresult(E_INVALIDARG));
        }
        let bgra = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &image)?;
        let mut pixels = vec![0u8; (WIDTH * HEIGHT * 4) as usize];
        bgra.CopyPixels(std::ptr::null(), WIDTH * 4, &mut pixels)?;
        Ok(pixels)
    }
}

#[test]
fn all_apps_have_distinct_round_icons_and_opaque_launch_screens() {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut seen = std::collections::HashSet::new();
    for app in APPS {
        let set = themes(app).unwrap();
        for (style, icon) in set.icons.iter().enumerate() {
            let mut hash = DefaultHasher::new();
            icon.hash(&mut hash);
            assert!(seen.insert(hash.finish()), "duplicate icon at {app:?} style {style}");
            for (i, pixel) in icon.chunks_exact(4).enumerate() {
                let x = (i % 256) as f32 - 127.5;
                let y = (i / 256) as f32 - 127.5;
                let r2 = x*x + y*y;
                if r2 > 129.0*129.0 { assert_eq!(pixel[3], 0); }
                if r2 < 124.0*124.0 { assert!(pixel[3] >= 245, "{app:?} style {style}, pixel {i}"); }
            }
            let pixels = frame(app, style).unwrap();
            assert_eq!(pixels.len(), 864 * 1536 * 4);
            assert!(pixels.chunks_exact(4).all(|px| px[3] == 255));
            let mut hash = DefaultHasher::new();
            pixels.hash(&mut hash);
            assert!(seen.insert(hash.finish()), "duplicate intro at {app:?} style {style}");
            if style == set.default { assert!(frame(app, usize::MAX).unwrap() == pixels); }
        }
    }
}

#[test]
fn media_settings_match_each_players_storage() {
    for style in 0..COUNT {
        let text = format!("Plexify-PC 1\r\n{style} 0 100 1 0\r\n");
        assert_eq!(music_style(text.as_bytes()), Some(Appearance::new(style, 0)));
        assert_eq!(video_style(&[2, 50, style as u8][..]), Some(Appearance::new(style, 0)));
    }
    for broken in ["", "Plexify-PC 2\n5 1 70 0 1", "Plexify-PC 1\n7 1 101 0 1",
                   "Plexify-PC 1\n-1 1 100 1 0", "Plexify-PC 1\n2 1 50 1"] {
        assert_eq!(music_style(broken.as_bytes()), None);
    }
    assert_eq!(video_style(&[1, 50][..]), None);
    assert_eq!(video_style(&[1, 50, 8][..]), Some(Appearance::new(VICE_PINK_DARK, 0)));
    assert_eq!(video_style(&[255, 255, 6, 0][..]), Some(Appearance::new(6, 0)));
    for app in [PhoneApp::PlexVideo, PhoneApp::Plexify] {
        assert_eq!(themes(app).unwrap().default, VICE_PINK_DARK);
    }
}

#[test]
fn fixed_icons_are_independent_of_the_launch_palette() {
    for menu in 0..COUNT {
        for choice in 0..=COUNT as u8 {
            let icon = if choice == 0 { menu } else { choice as usize - 1 };
            let text = format!("Plexify-PC 1\r\n{menu} 1 55 1 0 {choice}\r\n");
            assert_eq!(music_style(text.as_bytes()), Some(Appearance { menu, icon }));
            assert_eq!(video_style(&[1, 55, menu as u8, choice][..]), Some(Appearance { menu, icon }));
        }
    }
    for tail in ["", " 9", " 5x", " -1", "\n2", " 1 2", " 99", " 01"] {
        let text = format!("Plexify-PC 1\n4 1 65 1 1{tail}\n");
        assert_eq!(music_style(text.as_bytes()), Some(Appearance { menu: 4, icon: 4 }));
    }
    assert_eq!(video_style(&[1, 50, 3, 255][..]), Some(Appearance { menu: 3, icon: 3 }));
}

#[test]
fn reads_all_menu_styles_in_builtin_and_custom_profiles() {
    for style in 0u8..8 {
        for (size, version) in [
            (7, None), (8, None), (10, None),
            (528, Some((7, 1))), (530, Some((8, 2))), (532, Some((10, 3))),
        ] {
            let mut data = vec![0; size];
            data[0] = (style + 1) % 8;
            data[6] = style;
            if let Some((offset, number)) = version { data[offset] = number; }
            assert_eq!(read_style(&data[..]), style as usize);
        }
    }
}

#[test]
fn old_or_unrecognized_profiles_default_to_iphone() {
    for size in [0, 5, 6, 9, 11, 527, 528, 529, 530, 531, 532, 533, 1024] {
        assert_eq!(read_style(&vec![7u8; size][..]), IPHONE);
    }
    assert_eq!(read_style(&[8u8; 10][..]), IPHONE);
    assert_eq!(read_style(&[255u8; 7][..]), IPHONE);
}
