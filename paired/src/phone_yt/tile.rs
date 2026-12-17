//! Native app entries for the VODKA phone. SPDX-License-Identifier: GPL-3.0-only
use super::super::icon_style;
use super::{PhoneApp, STOCK_PHONE_APP_IDS, is_readable_ptr, joaat_lower};
use std::ffi::{CStr, c_void};
use std::sync::{OnceLock, atomic::AtomicUsize};

type Pixels = [u8; 256 * 256 * 4];

// The renderer can retain a previously bound texture. Give each style an
// immutable ID and its own lazy texture cache, never overwrite live pixels.
pub(super) struct Icon {
    pub texture: u64,
    pub pixels: &'static Pixels,
    pub texture_ptr: AtomicUsize,
}

pub(super) struct Entry {
    pub app: PhoneApp,
    pub id: u32,
    pub label: u32,
    pub name: &'static CStr,
    icons: Box<[Icon]>,
    rows: OnceLock<Box<[Tile]>>,
}

impl Entry {
    fn style(&self) -> usize {
        icon_style::selected(self.app)
    }

    pub(super) fn selected(&self) -> &Icon {
        &self.icons[self.style()]
    }

    fn row(&self) -> Option<&Tile> {
        self.rows.get()?.get(self.style())
    }
}

fn icons(first: u64, variants: &[&'static Pixels]) -> Box<[Icon]> {
    variants.iter().enumerate().map(|(i, pixels)| Icon {
        texture: first + i as u64,
        pixels,
        texture_ptr: AtomicUsize::new(0),
    }).collect()
}

fn catalog(present: impl Fn(PhoneApp) -> bool) -> Vec<Entry> {
    [
        Entry {
            app: PhoneApp::Digamma, name: c"Digamma",
            id: joaat_lower(b"APP_DIGAMMA"), label: joaat_lower(b"CT_DIGAMMA"),
            icons: icons(0x4447_414d_4d41_0001, &icon_style::DIGAMMA.icons),
            rows: OnceLock::new(),
        },
        Entry {
            // Keep the original IDs so existing phone layouts survive the rename.
            app: PhoneApp::Plexify, name: c"Sixify",
            id: joaat_lower(b"APP_PLEXIFY"), label: joaat_lower(b"CT_PLEXIFY"),
            icons: icons(0x504c_4558_4659_0001, &icon_style::SIXIFY.icons),
            rows: OnceLock::new(),
        },
        Entry {
            app: PhoneApp::PlexVideo, name: c"Netsix",
            id: joaat_lower(b"APP_PLEXVIDEO"), label: joaat_lower(b"CT_PLEXVIDEO"),
            icons: icons(0x504c_5856_4944_0001, &icon_style::NETSIX.icons),
            rows: OnceLock::new(),
        },
        Entry {
            app: PhoneApp::GameShark, name: c"GameShark",
            id: joaat_lower(b"APP_IFRUIT_GAMESHARK"), label: joaat_lower(b"CT_IFRUIT_GAMESHARK"),
            icons: icons(0x4741_4d45_5348_0001, &[include_bytes!("../../assets/gameshark.rgba")]),
            rows: OnceLock::new(),
        },
    ].into_iter().filter(|item| present(item.app)).collect()
}

// Snapshot once. All count, item, enumeration and focus callbacks must agree
// even if files are added or removed while the phone is on screen.
pub(super) fn entries() -> &'static [Entry] {
    static LIST: OnceLock<Vec<Entry>> = OnceLock::new();
    LIST.get_or_init(|| catalog(|app| {
        super::super::player::player_path(app).is_some_and(|path| path.is_file())
    }))
}

pub(super) fn focused(value: u8) -> Option<&'static Entry> {
    entries().iter().find(|item| item.app as u8 == value)
}

pub(super) fn icon(id: u64) -> Option<(&'static Entry, &'static Icon)> {
    entries().iter().find_map(|entry| {
        let offset = id.checked_sub(entry.icons[0].texture)?;
        Some((entry, entry.icons.get(offset as usize)?))
    })
}

// On the supported x64 build each list item consists of exactly two words.
// In particular +0x38 is the data of the item THREE rows later, not a
// second candidate for this row. Never search for an icon in adjacent rows.
#[repr(C, align(16))]
pub(super) struct Tile {
    row_type: usize,
    data: Box<AppData>,
}

#[repr(C, align(16))]
struct AppData {
    data_type: usize,
    app_id: u32,
    label: u32,
    texture: u64,
    notification: u8,
    enabled: u8,
    reserved: [u8; 6],
}

const _: () = assert!(size_of::<Tile>() == 16 && size_of::<AppData>() == 32);

// The game can disable individual apps while sitting or driving. Only use
// neutral, currently enabled rows to refresh its native focus label.
const NEUTRAL: [(u32, u32); 3] = [
    (0xde4c_1007, joaat_lower(b"CT_TEXTS")),
    (0x5e18_de2b, joaat_lower(b"CT_WEATHER")),
    (0xa4fe_b6f7, joaat_lower(b"CT_SETTINGS")),
];

#[derive(Clone, Copy)]
pub(super) struct StockRow {
    id: u32,
    label: u32,
    enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FocusProxy {
    pub id: u32,
    pub index: i32,
    label: u32,
}

// Copy only scalar fields. Never retain a reference to the host's rows.
#[derive(Default)]
pub(super) struct FocusRows {
    rows: [Option<FocusProxy>; NEUTRAL.len()],
    active: Option<usize>,
}

impl FocusRows {
    pub(super) fn observe(&mut self, index: i32, stock: Option<StockRow>) {
        for (slot, &(id, fallback)) in NEUTRAL.iter().enumerate() {
            if let Some(row) = stock.filter(|row| row.id == id) {
                self.rows[slot] = row.enabled.then_some(FocusProxy {
                    id, index, label: if row.label == 0 { fallback } else { row.label },
                });
            } else if self.rows[slot].is_some_and(|old| old.index == index) {
                self.rows[slot] = None;
            }
            if self.active == Some(slot) && self.rows[slot].is_none() {
                self.active = None;
            }
        }
    }

    pub(super) fn choose(&mut self, previous: u32) -> Option<FocusProxy> {
        // A changed ID makes the native phone re-evaluate a cached label.
        self.active = self.rows.iter().position(|row| row.is_some_and(|r| r.id != previous))
            .or_else(|| self.rows.iter().position(Option::is_some));
        self.rows[self.active?]
    }

    pub(super) fn matches(&self, label: u32) -> bool {
        self.active.and_then(|slot| self.rows[slot]).is_some_and(|r| r.label == label)
    }
}


impl Tile {
    /// The caller supplies the current row during the list callback.
    pub(super) unsafe fn observe(entries: &[Entry], row: *mut c_void) -> Option<StockRow> {
        if !row.cast::<usize>().is_aligned()
            || !is_readable_ptr(row as usize, size_of::<Self>())
        {
            return None;
        }
        // SAFETY: the callback owns this row for the duration of the read.
        let [row_type, data] = unsafe { row.cast::<[usize; 2]>().read() };
        if row_type == 0
            || data % align_of::<usize>() != 0
            || !is_readable_ptr(data, size_of::<AppData>())
        {
            return None;
        }
        // Type information is stable, but availability and labels can change
        // on subsequent callbacks even after all custom tiles are cached.
        let data_type = unsafe { (data as *const usize).read() };
        let app_id = unsafe { (data as *const u32).add(2).read() };
        if data_type == 0 || !STOCK_PHONE_APP_IDS.contains(&app_id) {
            return None;
        }
        for item in entries {
            item.rows.get_or_init(|| item.icons.iter().map(|icon| Self {
                row_type,
                data: Box::new(AppData {
                    data_type,
                    app_id: item.id,
                    label: item.label,
                    texture: icon.texture,
                    notification: 0,
                    enabled: 1,
                    reserved: [0; 6],
                }),
            }).collect());
        }
        let bytes = data as *const u8;
        // SAFETY: the two existing AppData fields are inside the validated row.
        let label = unsafe { bytes.add(std::mem::offset_of!(AppData, label)).cast::<u32>().read() };
        let enabled = unsafe { bytes.add(std::mem::offset_of!(AppData, enabled)).read() };
        Some(StockRow { id: app_id, label, enabled: enabled == 1 })
    }

    pub(super) fn row_type(&self) -> *mut c_void {
        self.row_type as *mut c_void
    }

    // The UI's callback takes an opaque pointer but only reads the binding.
    pub(super) fn as_row(&self) -> *mut c_void {
        std::ptr::from_ref(self).cast_mut().cast()
    }
}

// Item lookups and enumeration use the same immutable tile. Never ask the
// stock list for the extra index, even if it has not supplied a valid row yet.
pub(super) fn bind_extra(
    entries: &[Entry],
    index: u32,
    count: u32,
    bind: impl FnOnce(&Tile),
) -> bool {
    let Some(offset) = index.checked_sub(count) else { return false; };
    let Some(item) = entries.get(offset as usize) else { return false; };
    if let Some(tile) = item.row() {
        bind(tile);
    }
    true
}

// An original enumeration that stopped early is never extended. Preserve
// consecutive indices and the callback's request to stop at the first match.
pub(super) fn enumerate(entries: &[Entry], start: i32, mut visit: impl FnMut(i32, &Tile) -> i32) {
    for (offset, item) in entries.iter().enumerate() {
        let Some(tile) = item.row() else { break; };
        if visit(start + offset as i32, tile) == 1 { break; }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum HomeEvent {
    Focus,
    Launched,
    Pass,
}

// The slot number can change when the phone is reopened. Route only the
// currently installed app IDs, and leave stock launches with the game.
pub(super) fn home_event(hash: u32, phone_open: bool) -> HomeEvent {
    use super::{
        is_hash, phone_screen, PhoneApp, FOCUSED_CUSTOM_APP, LAST_STOCK_APP_ID,
        HASH_EXIT_CASE, HASH_EXIT_LOWER, HASH_LAUNCH_CASE, HASH_LAUNCH_LOWER,
        HASH_TEMP_EXIT_CASE, HASH_TEMP_EXIT_LOWER,
    };
    use std::sync::atomic::Ordering;
    super::update_phone_open(phone_open);
    if !phone_open {
        return HomeEvent::Pass;
    }
    if let Some(entry) = entries().iter().find(|item| item.id == hash) {
        FOCUSED_CUSTOM_APP.store(entry.app as u8, Ordering::Release);
        return HomeEvent::Focus;
    }
    // A launch is a single use of the current selection. Clear it on
    // cancellation, a new home screen, or a move to any other app, too.
    let selected = FOCUSED_CUSTOM_APP.swap(PhoneApp::None as u8, Ordering::AcqRel);
    if is_hash(hash, HASH_LAUNCH_LOWER, HASH_LAUNCH_CASE) {
        if let Some(item) = focused(selected) {
            phone_screen::diag_log(&format!("Launching {} from the phone home screen", item.name.to_string_lossy()));
            phone_screen::open_app(item.app);
            return HomeEvent::Launched;
        }
    } else if hash != 0
        && !is_hash(hash, HASH_EXIT_LOWER, HASH_EXIT_CASE)
        && !is_hash(hash, HASH_TEMP_EXIT_LOWER, HASH_TEMP_EXIT_CASE)
    {
        LAST_STOCK_APP_ID.store(hash, Ordering::Relaxed);
    }
    HomeEvent::Pass
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{
        HASH_LAUNCH_CASE, HASH_LAUNCH_LOWER, is_custom_icon_id, phone_screen, PhoneApp,
    };

    #[test]
    fn couch_and_vehicle_focus_use_only_current_enabled_neutral_rows() {
        let entries = catalog(|_| true);
        let mut rows = FocusRows::default();
        let observe = |rows: &mut FocusRows, index, id: u32, label: u32, enabled: bool| {
            let mut data = [1usize, id as usize | ((label as usize) << 32), 0,
                            if enabled { 0x100 } else { 0 }];
            let mut row = [1usize, data.as_mut_ptr() as usize];
            let stock = unsafe { Tile::observe(&entries, row.as_mut_ptr().cast()) };
            rows.observe(index, stock);
        };
        let [(messages, texts), (weather, forecast), (settings, options)] = NEUTRAL;
        let camera = 0x2558_4db6;
        // Seated: Camera is blocked and Messages is not in slot 0.
        observe(&mut rows, 2, camera, 0, false);
        observe(&mut rows, 6, messages, 0, true);
        observe(&mut rows, 1, weather, 0, true);
        observe(&mut rows, 5, settings, 0, true);
        assert_eq!(rows.choose(0), Some(FocusProxy {id: messages, index: 6, label: texts}));
        assert!(rows.matches(texts));
        assert_eq!(rows.choose(messages), Some(FocusProxy {id: weather, index: 1, label: forecast}));
        assert!(!rows.matches(texts));
        // Native labels can arrive after the initial binding.
        let observed = joaat_lower(b"OBSERVED_WEATHER");
        observe(&mut rows, 1, weather, observed, true);
        assert!(rows.matches(observed));
        assert!(!rows.matches(forecast));
        // Driving: the list reorders and availability changes in place.
        observe(&mut rows, 6, messages, 0, false);
        observe(&mut rows, 1, camera, 0, true);
        assert!(!rows.matches(observed));
        assert_eq!(rows.choose(settings), Some(FocusProxy {id: settings, index: 5, label: options}));
        observe(&mut rows, 7, settings, options, true);
        assert_eq!(rows.choose(0).unwrap().index, 7);
        observe(&mut rows, 7, settings, options, false);
        assert!(rows.choose(0).is_none());
        assert!(!rows.matches(options));
        observe(&mut rows, 3, messages, texts, true);
        assert_eq!(rows.choose(0).unwrap().index, 3);
        rows.observe(3, None);
        assert!(rows.choose(0).is_none());
    }

    #[test]
    fn adjacent_news_cannot_override_the_real_tile() {
        // Rows have a two-word wrapper. The News data in row 6 lies three
        // wrappers after row 3. Seeing it must never switch row 3 to News.
        let mut messages = [0usize; 12];
        messages[0] = 0x1d16af7690;
        messages[1] = 0xde4c1007; // app id + zero label during population
        messages[2] = 0xcd6d915afe40b53a;
        messages[3] = 0x100;
        let mut other = messages;
        other[1] = 0x00945ad8;
        let mut news = messages;
        news[1] = 0x6eaf6b7d;
        news[2] = 0x7b83e24910c3369e;
        let mut rows = [[0usize; 2]; 13];
        let mt = 0x1d11110000usize;
        rows[0] = [mt, messages.as_ptr() as usize];
        rows[3] = [mt, other.as_ptr() as usize];
        rows[6] = [mt, news.as_ptr() as usize];

        let cache = catalog(|app| entries().iter().any(|item| item.app == app));
        assert!(!cache.is_empty());
        assert_eq!(HASH_LAUNCH_LOWER, 0xe15de0a1);
        // An unfamiliar stock row cannot become the template just because
        // the row three places over is News.
        unsafe { Tile::observe(&cache, rows[3].as_mut_ptr().cast()) };
        assert!(cache.iter().all(|item| item.row().is_none()));
        for index in [0, 3, 6] {
            unsafe { Tile::observe(&cache, rows[index].as_mut_ptr().cast()) };
        }
        let tile = cache[0].row().unwrap();
        assert_eq!(tile.row_type() as usize, mt);
        assert_eq!(tile.data.data_type, messages[0]);
        assert_eq!(messages[1], 0xde4c1007);
        assert_eq!(other[1], 0x00945ad8);
        assert_eq!(news[1], 0x6eaf6b7d);
        // Reuse the original storage. Neither refresh may point back to it.
        rows.fill([0; 2]);
        messages.fill(0);
        other.fill(0);
        news.fill(0);
        phone_screen::open_app(PhoneApp::None);
        for count in [11, 10] {
            let mut custom_count = 0;
            let end = count + cache.len() as u32;
            for index in 0..=end {
                let handled = bind_extra(&cache, index, count, |item| {
                    custom_count += 1;
                    // Read the binding as the phone does, independent of Rust field access.
                    let row = item.as_row().cast::<usize>();
                    let data = unsafe { *row.add(1) as *const u32 };
                    let id = unsafe { *data.add(2) };
                    let app = &cache[(index - count) as usize];
                    assert_eq!(id, app.id);
                    assert_eq!(unsafe { *data.add(3) }, app.label);
                    assert_eq!(unsafe { *data.add(4).cast::<u64>() }, app.selected().texture);
                    assert!(is_custom_icon_id(unsafe { *data.add(4).cast::<u64>() }));
                    assert_eq!(unsafe { *data.add(6) }, 0x100);
                    assert_eq!(home_event(id, true), HomeEvent::Focus);
                    let launch = if count == 11 {
                        HASH_LAUNCH_CASE
                    } else {
                        HASH_LAUNCH_LOWER
                    };
                    assert_eq!(home_event(launch, true), HomeEvent::Launched);
                    assert_eq!(phone_screen::active_app(), app.app);
                    assert!(phone_screen::frame_matches(&[]));
                    phone_screen::open_app(PhoneApp::None);
                });
                assert_eq!(handled, (count..end).contains(&index));
            }
            assert_eq!(custom_count, cache.len());
            let mut visited = vec![];
            enumerate(&cache, count as i32, |i, row| { visited.push((i, row.data.app_id)); 0 });
            let expected: Vec<_> = (count as i32..).zip(cache.iter().map(|item| item.id)).collect();
            assert_eq!(visited, expected);
            let mut calls = 0;
            enumerate(&cache, count as i32, |_, _| { calls += 1; 1 });
            assert_eq!(calls, 1);
            for stock in [0x00945ad8, 0x6eaf6b7d, 0xde4c1007] {
                assert_eq!(home_event(stock, true), HomeEvent::Pass);
                assert_eq!(home_event(HASH_LAUNCH_LOWER, true), HomeEvent::Pass);
                assert!(!phone_screen::is_youtube_open());
            }
        }
        super::super::update_phone_open(false);
    }

    #[test]
    fn only_a_focused_tile_on_the_open_phone_can_launch() {
        use super::super::{HASH_EXIT_CASE, HASH_EXIT_LOWER, HASH_TEMP_EXIT_CASE, HASH_TEMP_EXIT_LOWER,
                           update_phone_open};
        phone_screen::open_app(PhoneApp::None);
        update_phone_open(false);
        for app in entries() {
        for launch in [HASH_LAUNCH_CASE, HASH_LAUNCH_LOWER] {
            assert_eq!(home_event(app.id, false), HomeEvent::Pass);
            assert_eq!(home_event(launch, false), HomeEvent::Pass);
            // Even if the phone manager reports open throughout, that alone
            // must never activate Digamma or resurrect the previous selection.
            update_phone_open(true);
            assert_eq!(home_event(launch, true), HomeEvent::Pass);
            for cancel in [0, HASH_EXIT_CASE, HASH_EXIT_LOWER, HASH_TEMP_EXIT_CASE,
                           HASH_TEMP_EXIT_LOWER, 0xde4c1007] {
                assert_eq!(home_event(app.id, true), HomeEvent::Focus);
                assert!(!phone_screen::is_youtube_open());
                assert_eq!(home_event(cancel, true), HomeEvent::Pass);
                assert_eq!(home_event(launch, true), HomeEvent::Pass);
            }
            assert_eq!(home_event(app.id, true), HomeEvent::Focus);
            update_phone_open(false);
            assert_eq!(home_event(launch, true), HomeEvent::Pass);
            assert_eq!(home_event(app.id, true), HomeEvent::Focus);
            assert_eq!(home_event(launch, false), HomeEvent::Pass);
            assert!(!phone_screen::is_youtube_open());
            assert_eq!(home_event(app.id, true), HomeEvent::Focus);
            assert_eq!(home_event(launch, true), HomeEvent::Launched);
            assert_eq!(phone_screen::active_app(), app.app);
            assert!(phone_screen::frame_matches(&[]));
            phone_screen::open_app(PhoneApp::None);
            assert_eq!(home_event(launch, true), HomeEvent::Pass);
            assert_eq!(home_event(app.id, true), HomeEvent::Focus);
            assert_eq!(home_event(launch, true), HomeEvent::Launched);
            update_phone_open(false);
            assert!(!phone_screen::is_youtube_open());
        }
        }
    }

    #[test]
    fn menu_styles_keep_one_app_and_rebind_both_home_lists() {
        use crate::phone_yt::{icon_style, player};
        let all = catalog(|_| true);
        let mut data = [1usize, 0xde4c1007, 0, 0x100];
        let mut row = [1usize, data.as_mut_ptr() as usize];
        unsafe { Tile::observe(&all, row.as_mut_ptr().cast()) };
        let mut visited = std::collections::HashSet::new();
        for (target, app) in icon_style::THEMED_APPS.into_iter().enumerate() {
            let name = ["preferences.bin", "settings.txt", "prefs.bin"][target];
            let prefs = player::player_path(app).unwrap().with_file_name(name);
            assert!(prefs.starts_with(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("build")));
            std::fs::create_dir_all(prefs.parent().unwrap()).unwrap();
            assert!(!prefs.exists());
            let default = icon_style::refresh(app);
            let initial: Vec<_> = all.iter().map(|entry| entry.row().unwrap()).collect();
            let installed = entries().iter().any(|item| item.app == app);
            for style in [5, 6, 1, 7, 3, 4, 2, 0] {
                let profile = match app {
                    PhoneApp::Digamma => vec![9, 0, 0, 0, 0, 0, style, 0, 0, 10],
                    PhoneApp::Plexify => format!("Plexify-PC 1\n{style} 1 50 0 0\n").into_bytes(),
                    PhoneApp::PlexVideo => vec![2, 45, style],
                    PhoneApp::GameShark | PhoneApp::None => unreachable!(),
                };
                std::fs::write(&prefs, profile).unwrap();
                assert_eq!(icon_style::refresh(app), style as usize);
                let mut ids = Vec::new();
                enumerate(&all, 10, |i, tile| {
                    let index = (i - 10) as usize;
                    let entry = &all[index];
                    assert_eq!((tile.data.app_id, tile.data.label), (entry.id, entry.label));
                    assert_eq!(tile.data.texture, entry.selected().texture);
                    assert!(bind_extra(&all, i as u32, 10, |other| assert!(std::ptr::eq(tile, other))));
                    if index != target { assert!(std::ptr::eq(tile, initial[index])); }
                    ids.push(tile.data.texture);
                    0
                });
                assert_eq!(ids.len(), all.len());
                assert!(visited.insert(ids[target]));
                assert_eq!(icon(ids[target]).is_some(), installed);
                if installed {
                    let (entry, old) = icon(initial[target].data.texture).unwrap();
                    assert_eq!(entry.selected().texture, ids[target]);
                    assert_eq!(old.texture, initial[target].data.texture);
                    assert!(std::ptr::eq(icon(ids[target]).unwrap().1, entry.selected()));
                }
            }
            std::fs::remove_file(prefs).unwrap();
            assert_eq!(icon_style::refresh(app), default);
            assert!(std::ptr::eq(all[target].row().unwrap(), initial[target]));
        }
        assert_eq!(visited.len(), 24);
    }

    #[test]
    fn optional_entries_and_icons_are_independent() {
        let all = catalog(|_| true);
        let [games, music, video, gameshark] = all.as_slice() else { panic!("unexpected app catalog") };
        assert_eq!(games.id, 0xb9b873aa);
        assert_eq!(games.name, c"Digamma");
        assert_eq!(music.name, c"Sixify");
        assert_eq!(music.id, joaat_lower(b"APP_PLEXIFY"));
        assert_eq!(music.label, joaat_lower(b"CT_PLEXIFY"));
        assert_eq!(video.name, c"Netsix");
        assert_eq!(video.id, joaat_lower(b"APP_PLEXVIDEO"));
        assert_eq!(video.label, joaat_lower(b"CT_PLEXVIDEO"));
        assert_eq!(gameshark.name, c"GameShark");
        assert_eq!(gameshark.app, PhoneApp::GameShark);
        assert_eq!(gameshark.icons.len(), 1);
        assert_eq!(gameshark.style(), 0);
        assert_eq!(gameshark.selected().pixels[3], 0);
        assert_ne!(gameshark.selected().pixels[(128 * 256 + 128) * 4 + 3], 0);
        assert!(icon(0xcd6d915afe40b53a).is_none());
        for (index, item) in all.iter().enumerate() {
            for previous in &all[..index] {
                assert_ne!(item.id, previous.id);
                assert_ne!(item.label, previous.label);
                assert_ne!(item.selected().texture, previous.selected().texture);
                assert!(item.selected().pixels.as_slice() != previous.selected().pixels.as_slice());
            }
            let app = item.app;
            let installed = entries().iter().find(|entry| entry.app == app);
            assert_eq!(icon(item.selected().texture).map(|(entry, _)| entry.app), installed.map(|entry| entry.app));
            let one = catalog(|p| p==app);
            assert_eq!(one.len(),1);
            assert_eq!(one[0].app,app);
            assert!(bind_extra(&one, 10,10, |_| unreachable!()));
            assert!(!bind_extra(&one, 11,10, |_| unreachable!()));
        }
        assert!(catalog(|_|false).is_empty());
        // Moving focus several times can only launch the last selection.
        for entry in entries() {
            assert_eq!(home_event(entry.id,true),HomeEvent::Focus);
        }
        assert_eq!(home_event(HASH_LAUNCH_CASE,true),HomeEvent::Launched);
        assert_eq!(phone_screen::active_app(),entries().last().unwrap().app);
        super::super::update_phone_open(false);
    }

    #[test]
    fn only_installed_entries_register_and_activate() {
        let expected = std::env::var("PAIRED_TEST_APPS").unwrap();
        let actual = entries().iter().map(|item| item.name.to_str().unwrap())
            .collect::<Vec<_>>().join(",");
        assert_eq!(actual, expected);
        for app in catalog(|_|true) {
            let installed = entries().iter().any(|item| item.app == app.app);
            let focus = home_event(app.id, true);
            let launch = home_event(HASH_LAUNCH_LOWER, true);
            if installed {
                assert_eq!(focus,HomeEvent::Focus);
                assert_eq!(launch,HomeEvent::Launched);
                assert_eq!(phone_screen::active_app(),app.app);
            } else {
                assert_eq!(focus,HomeEvent::Pass);
                assert_eq!(launch,HomeEvent::Pass);
                assert_eq!(phone_screen::active_app(),PhoneApp::None);
            }
            super::super::update_phone_open(false);
        }
    }

    #[test]
    fn no_stock_fallback_for_an_unpopulated_extra_row() {
        let cache = catalog(|_| true);
        let mut row = [1usize, 0];
        unsafe { Tile::observe(&cache, row.as_mut_ptr().cast()) };
        assert!(bind_extra(&cache, 10, 10, |_| panic!("invalid tile")));
    }
}
