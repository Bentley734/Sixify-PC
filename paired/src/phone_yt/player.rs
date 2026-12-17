//! Sole owner of the native frame producers. SPDX-License-Identifier: GPL-3.0-only
use super::icon_style;
use crate::phone_screen::{self as screen, PhoneApp, Session, diag_log};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetProcAddress, LoadLibraryExW,
    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

pub(super) const WIDTH: u32 = 864;
pub(super) const HEIGHT: u32 = 1536;
type Update = unsafe extern "C" fn(i32, *mut *const u8) -> i32;
const FRAME_PAD_LOCKED: i32 = 2;
const FRAME_MENU_STYLE_CHANGED: i32 = 3; // Digamma pc/player.h
const FRAME_LOCKED_STYLE_CHANGED: i32 = 4; // Sixify and Netsix v2
static PAD_LOCKED: AtomicBool = AtomicBool::new(false);
const MUSIC_INTERVAL: Duration = Duration::from_millis(100);

pub(super) fn pad_locked() -> bool {
    PAD_LOCKED.load(Ordering::Acquire)
}

#[cfg(test)]
fn player_root() -> Option<PathBuf> {
    std::env::var_os("PAIRED_TEST_ROOT").map(PathBuf::from)
}

#[cfg(not(test))]
fn player_root() -> Option<PathBuf> {
    let mut buf = vec![0u16; 32768];
    let module = crate::MODULE.load(Ordering::Acquire);
    // SAFETY: the runtime keeps the mod loaded until process exit.
    let n = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() { return None; }
    let path = PathBuf::from(std::ffi::OsString::from_wide(&buf[..n]));
    Some(path.parent()?.to_owned())
}

pub(super) fn player_path(app: PhoneApp) -> Option<PathBuf> {
    let folder = match app {
        PhoneApp::Digamma => "Digamma",
        PhoneApp::Plexify => "Plexify",
        PhoneApp::PlexVideo => "PlexVideo",
        PhoneApp::GameShark => "GameShark",
        PhoneApp::None => return None,
    };
    Some(player_root()?.join(folder).join("Player.dll"))
}

fn load_player(app: PhoneApp) -> Option<Update> {
    // v2 signals theme changes without giving up the media controller lock.
    // Older players still refresh their icons on the way back home.
    let (export, legacy) = match app {
        PhoneApp::Digamma => (c"digamma_update", None),
        PhoneApp::Plexify => (c"plexify_update_v2", Some(c"plexify_update")),
        PhoneApp::PlexVideo => (c"plexvideo_update_v2", Some(c"plexvideo_update")),
        PhoneApp::GameShark => (c"gameshark_update", None),
        PhoneApp::None => return None,
    };
    let path = player_path(app)?;
    if !path.is_absolute() { return None; }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: absolute per-app path. All DLLs share a basename, so never
    // query a module by basename or search the game's working directory.
    let dll = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(),
        LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if dll.is_null() { return None; }
    // SAFETY: all players expose the same C frame ABI. Keep each loaded.
    let entry = unsafe {
        GetProcAddress(dll, export.as_ptr().cast())
            .or_else(|| legacy.and_then(|name| GetProcAddress(dll, name.as_ptr().cast())))
    };
    let Some(func) = entry else {
        unsafe { windows_sys::Win32::Foundation::FreeLibrary(dll); }
        return None;
    };
    Some(unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, Update>(func) })
}

fn update(player: Update, visible: Option<Session>) -> bool {
    let mut pixels = std::ptr::null();
    // SAFETY: only this worker calls a player. Its buffer is valid until the
    // next call, and submit_frame copies it into the renderer's owned storage.
    let result = unsafe { player(i32::from(visible.is_some()), &mut pixels) };
    // A hidden poll never controls the phone, its framebuffer, or the pad.
    let Some(owner) = visible else { return true; };
    if matches!((owner.app(), result),
        (PhoneApp::Digamma, FRAME_MENU_STYLE_CHANGED) |
        (PhoneApp::Plexify | PhoneApp::PlexVideo, FRAME_LOCKED_STYLE_CHANGED))
    {
        // The player has just committed its menu or icon choice. Refresh on this
        // worker even if the home screen was requested during this update.
        icon_style::refresh(owner.app());
    }
    if screen::session() != owner { return true; }
    if result != 0 {
        PAD_LOCKED.store(matches!(result, FRAME_PAD_LOCKED | FRAME_LOCKED_STYLE_CHANGED), Ordering::Release);
    }
    if result > 0 && !pixels.is_null() {
        let bgra = unsafe { std::slice::from_raw_parts(pixels, (WIDTH * HEIGHT * 4) as usize) };
        screen::submit_frame(owner, WIDTH, HEIGHT, bgra);
    }
    result >= 0
}

#[derive(Default)]
struct Players {
    games: Option<Update>,
    music: Option<Update>,
    video: Option<Update>,
    gameshark: Option<Update>,
    active: Option<(Session, Update)>,
    next_music: Option<Instant>,
}

impl Players {
    fn tick(&mut self, now: Instant, visible: Option<Session>) {
        // A close/reopen can race the worker's foreground check. Retire the
        // old session even if it still matches the worker's stale snapshot.
        let visible = visible.filter(|&s| s.app() != PhoneApp::None && s == screen::session());
        if let Some((previous, player)) = self.active && Some(previous) != visible {
            // Unlock and let the outgoing app release SDL before giving the
            // next player any input. Games and video suspend exactly once.
            update(player, None);
            // Also cover direct phone closure, older players and loss of focus.
            icon_style::refresh(previous.app());
            PAD_LOCKED.store(false, Ordering::Release);
            self.active = None;
            if previous.app() == PhoneApp::Plexify {
                self.next_music = Some(now + MUSIC_INTERVAL);
            }
        }
        // The first visible tick belongs to the native player. Continue
        // polling music in the background while the phone is elsewhere.
        if visible.map(Session::app) != Some(PhoneApp::Plexify)
            && let Some(music) = self.music
            && self.next_music.is_none_or(|next| now >= next)
        {
            update(music, None);
            self.next_music = Some(now + MUSIC_INTERVAL);
        }
        let Some(owner) = visible else { return; };
        if owner != screen::session() { return; }
        let app = owner.app();
        if self.active.is_none() { icon_style::refresh(app); }
        let slot = match app {
            PhoneApp::Digamma => &mut self.games,
            PhoneApp::Plexify => &mut self.music,
            PhoneApp::PlexVideo => &mut self.video,
            PhoneApp::GameShark => &mut self.gameshark,
            PhoneApp::None => return,
        };
        if slot.is_none() { *slot = load_player(app); }
        let Some(player) = *slot else {
            diag_log(&format!("Missing or incompatible {app:?}/Player.dll"));
            screen::dismiss(owner);
            return;
        };
        if owner != screen::session() { return; }
        self.active = Some((owner,player));
        if !update(player, Some(owner)) {
            // Older player builds do not signal style changes.
            icon_style::refresh(app);
            screen::dismiss(owner);
        }
    }
}

pub(super) fn start_background_thread() {
    if let Err(e) = std::thread::Builder::new().name("iFruit players".into()).spawn(run) {
        diag_log(&format!("Cannot start phone players: {e}"));
    }
}

fn run() {
    let mut players = Players::default();
    let mut poll = Instant::now();
    let mut check_window = Instant::now();
    loop {
        let now = Instant::now();
        if now >= check_window {
            crate::input::subclass();
            check_window = now + Duration::from_secs(1);
        }
        let mut pid = 0;
        // SAFETY: standard Win32 foreground window query.
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut pid); }
        // Polling can close an app. Only a phone tile can launch one.
        if now >= poll {
            super::hooks::update_phone_open(super::hooks::poll_phone_open());
            poll = now + Duration::from_millis(100);
        }
        let owner = screen::session();
        let open = pid == std::process::id() && owner.app() != PhoneApp::None;
        players.tick(now, open.then_some(owner));
        // Each player polls its own keyboard and XInput state.
        let _ = screen::take_inputs();
        std::thread::sleep(Duration::from_millis(if open { 3 } else { 25 }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::hooks::{handle_app_event, joaat_case, joaat_lower};
    use std::sync::Mutex;

    static CALLS: Mutex<Vec<&str>> = Mutex::new(Vec::new());
    unsafe extern "C" fn game(show: i32, _: *mut *const u8) -> i32 {
        CALLS.lock().unwrap().push(if show == 1 { "game" } else { "suspend" });
        FRAME_PAD_LOCKED
    }
    unsafe extern "C" fn music(show: i32, _: *mut *const u8) -> i32 {
        CALLS.lock().unwrap().push(if show == 1 { "music" } else { "background" });
        // A negative background return must not close another app.
        if show == 1 { FRAME_PAD_LOCKED } else { -1 }
    }

    #[test]
    fn music_ticks_while_hidden_without_stealing_input_or_screen() {
        let mut p = Players { games: Some(game), music: Some(music), ..Players::default() };
        let now = Instant::now();
        screen::open_app(PhoneApp::Plexify);
        p.tick(now, Some(screen::session()));
        assert!(pad_locked());
        screen::open_app(PhoneApp::None);
        p.tick(now, None);
        assert!(!pad_locked());
        p.tick(now + MUSIC_INTERVAL / 2, None);
        p.tick(now + MUSIC_INTERVAL, None);
        assert_eq!(&*CALLS.lock().unwrap(), &["music","background","background"]);
        CALLS.lock().unwrap().clear();
        screen::open_app(PhoneApp::Digamma);
        p.tick(now + MUSIC_INTERVAL, Some(screen::session()));
        assert!(pad_locked());
        p.tick(now + MUSIC_INTERVAL * 2, Some(screen::session()));
        assert_eq!(screen::active_app(),PhoneApp::Digamma);
        assert!(pad_locked());
        screen::open_app(PhoneApp::Plexify);
        p.tick(now + MUSIC_INTERVAL * 2, Some(screen::session()));
        assert!(pad_locked());
        screen::open_app(PhoneApp::None);
        p.tick(now + MUSIC_INTERVAL * 2, None);
        assert_eq!(&*CALLS.lock().unwrap(), &["game","background","game","suspend","music","background"]);
        assert!(!pad_locked());
    }

    #[test]
    fn video_suspends_once_while_music_keeps_ticking() {
        static EVENTS: Mutex<Vec<&str>> = Mutex::new(Vec::new());
        unsafe extern "C" fn video(show: i32, _: *mut *const u8) -> i32 {
            EVENTS.lock().unwrap().push(if show != 0 { "show" } else { "pause" });
            FRAME_PAD_LOCKED
        }
        unsafe extern "C" fn songs(show: i32, _: *mut *const u8) -> i32 {
            EVENTS.lock().unwrap().push(if show != 0 { "music" } else { "tick" });
            FRAME_PAD_LOCKED
        }
        let mut p = Players { video: Some(video), music: Some(songs), ..Players::default() };
        screen::open_app(PhoneApp::PlexVideo);
        let owner = screen::session();
        let now = Instant::now();
        p.tick(now, Some(owner));
        assert!(pad_locked());
        p.tick(now, None); // Focus loss.
        assert!(!pad_locked());
        p.tick(now + MUSIC_INTERVAL, None);
        p.tick(now + MUSIC_INTERVAL, Some(owner));
        assert!(pad_locked());
        screen::open_app(PhoneApp::Plexify);
        p.tick(now + MUSIC_INTERVAL, Some(screen::session()));
        assert_eq!(&*EVENTS.lock().unwrap(), &["tick","show","pause","tick","show","pause","music"]);
        screen::open_app(PhoneApp::PlexVideo);
        p.tick(now + MUSIC_INTERVAL, Some(screen::session()));
        screen::open_app(PhoneApp::None);
        p.tick(now + MUSIC_INTERVAL, None);
        p.tick(now + MUSIC_INTERVAL, None);
        assert_eq!(&EVENTS.lock().unwrap()[7..], &["tick","show","pause"]);
        assert!(!pad_locked());
    }

    unsafe extern "C" fn idle_player(_: i32, _: *mut *const u8) -> i32 { 0 }

    #[test]
    fn first_tick_runs_the_player_without_inserting_a_frame_even_after_focus_loss() {
        let mut players = Players {
            games: Some(idle_player), music: Some(idle_player), video: Some(idle_player),
            gameshark: Some(idle_player),
            ..Players::default()
        };
        let now = Instant::now();
        screen::open_app(PhoneApp::None);
        for app in icon_style::THEMED_APPS.into_iter().chain([PhoneApp::GameShark]) {
            screen::open_app(app);
            let owner = screen::session();
            players.tick(now, Some(owner));
            assert_eq!(players.active.map(|(s,_)| s), Some(owner));
            assert!(screen::frame_matches(&[]));
            let menu = [42, 17, 3, 255];
            screen::submit_frame(owner, 1, 1, &menu);
            for i in 0..20 {
                let at = now + Duration::from_millis(i * 100);
                screen::open_app(app);
                if i % 7 == 0 { players.tick(at, None); }
                players.tick(at, Some(owner));
                assert!(screen::frame_matches(&menu));
                assert_eq!(players.active.map(|(s,_)| s), Some(owner));
            }
            screen::open_app(PhoneApp::None);
            screen::open_app(app);
            let next = screen::session();
            assert_ne!(next, owner);
            players.tick(now, Some(owner));
            assert!(players.active.is_none() && screen::frame_matches(&[]));
            players.tick(now, Some(next));
            assert_eq!(players.active.map(|(s,_)| s), Some(next));
            assert!(screen::frame_matches(&[]));
            screen::open_app(PhoneApp::None);
            players.tick(now, None);
        }
    }

    #[test]
    fn only_digamma_can_signal_a_new_emulator_icon() {
        unsafe extern "C" fn changed(_: i32, _: *mut *const u8) -> i32 { FRAME_MENU_STYLE_CHANGED }
        let root = player_root().unwrap();
        assert!(root.starts_with(Path::new(env!("CARGO_MANIFEST_DIR")).join("build")));
        let prefs = root.join("Digamma/preferences.bin");
        assert!(!prefs.exists());
        assert_eq!(icon_style::refresh(PhoneApp::Digamma), 0);
        std::fs::write(&prefs, [4, 0, 0, 0, 0, 0, 7, 0, 0, 10]).unwrap();
        for app in [PhoneApp::PlexVideo, PhoneApp::Plexify, PhoneApp::Digamma] {
            screen::open_app(app);
            assert!(update(changed, Some(screen::session())));
            assert_eq!(icon_style::selected(PhoneApp::Digamma), if app == PhoneApp::Digamma { 7 } else { 0 });
            assert!(!pad_locked());
        }
        screen::open_app(PhoneApp::None);
        std::fs::remove_file(prefs).unwrap();
        icon_style::refresh(PhoneApp::Digamma);
    }

    #[test]
    fn returning_to_the_phone_picks_up_the_saved_icon() {
        unsafe extern "C" fn back(_: i32, _: *mut *const u8) -> i32 { -1 }
        let root = player_root().unwrap();
        assert!(root.starts_with(Path::new(env!("CARGO_MANIFEST_DIR")).join("build")));
        let prefs = root.join("Digamma/preferences.bin");
        assert!(!prefs.exists());
        let mut players = Players { games: Some(back), ..Players::default() };
        screen::open_app(PhoneApp::Digamma);
        let owner = screen::session();
        std::fs::write(&prefs, [0, 0, 0, 0, 0, 0, 6, 0, 0, 10]).unwrap();
        players.tick(Instant::now(), Some(owner));
        assert_eq!(screen::active_app(), PhoneApp::None);
        assert_eq!(icon_style::selected(PhoneApp::Digamma), 6);
        std::fs::write(&prefs, [0, 0, 0, 0, 0, 0, 3, 0, 0, 10]).unwrap();
        players.tick(Instant::now(), None);
        assert_eq!(icon_style::selected(PhoneApp::Digamma), 3);
        std::fs::remove_file(prefs).unwrap();
        assert_eq!(icon_style::refresh(PhoneApp::Digamma), 0);
    }

    #[test]
    fn media_style_changes_are_locked_and_independent() {
        unsafe extern "C" fn changed(_: i32, _: *mut *const u8) -> i32 { FRAME_LOCKED_STYLE_CHANGED }
        let root = player_root().unwrap();
        assert!(root.starts_with(Path::new(env!("CARGO_MANIFEST_DIR")).join("build")));
        let music = PhoneApp::Plexify;
        let video = PhoneApp::PlexVideo;
        let game_style = icon_style::selected(PhoneApp::Digamma);
        let mp = root.join("Plexify/settings.txt");
        let vp = root.join("PlexVideo/prefs.bin");
        for path in [&mp, &vp] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            assert!(!path.exists());
        }
        assert_eq!(icon_style::refresh(music), 7);
        assert_eq!(icon_style::refresh(video), 7);
        std::fs::write(&mp, "Plexify-PC 1\n2 1 50 0 0\n").unwrap();
        std::fs::write(&vp, [1, 50, 6]).unwrap();
        for app in [music, video] {
            screen::open_app(app);
            assert!(update(changed, Some(screen::session())));
            assert!(pad_locked());
            assert_eq!(icon_style::selected(music), 2);
            assert_eq!(icon_style::selected(video), if app == music { 7 } else { 6 });
            assert_eq!(icon_style::selected(PhoneApp::Digamma), game_style);
        }
        PAD_LOCKED.store(false, Ordering::Release);
        screen::open_app(PhoneApp::None);
        for prefs in [mp, vp] { std::fs::remove_file(prefs).unwrap(); }
        for app in [music, video] { icon_style::refresh(app); }
    }

    #[test]
    fn pinned_home_icons_survive_menu_changes_and_reset_on_request() {
        let root = player_root().unwrap();
        assert!(root.starts_with(Path::new(env!("CARGO_MANIFEST_DIR")).join("build")));
        for app in icon_style::THEMED_APPS {
            let folder = player_path(app).unwrap().parent().unwrap().to_owned();
            std::fs::create_dir_all(&folder).unwrap();
            let path = folder.join(match app {
                PhoneApp::Digamma => "preferences.bin",
                PhoneApp::Plexify => "settings.txt",
                PhoneApp::PlexVideo => "prefs.bin",
                PhoneApp::GameShark | PhoneApp::None => unreachable!(),
            });
            let sidecar = folder.join("icon.bin");
            assert!(!path.exists() && !sidecar.exists());
            let mut players = Players {
                games: Some(idle_player), music: Some(idle_player), video: Some(idle_player),
                ..Players::default()
            };
            for (menu, choice, expected) in [(5u8, 3, 2), (6, 3, 2), (6, 0, 6)] {
                match app {
                    PhoneApp::Digamma => {
                        std::fs::write(&path, [0,0,0,0,0,0,menu,0,0,5]).unwrap();
                        std::fs::write(&sidecar, [choice]).unwrap();
                    }
                    PhoneApp::Plexify => std::fs::write(&path, format!("Plexify-PC 1\n{menu} 1 50 0 0 {choice}\n")).unwrap(),
                    PhoneApp::PlexVideo => std::fs::write(&path, [1,50,menu,choice]).unwrap(),
                    PhoneApp::GameShark | PhoneApp::None => unreachable!(),
                }
                screen::open_app(app);
                players.tick(Instant::now(), Some(screen::session()));
                assert_eq!(icon_style::selected(app), expected);
                assert!(screen::frame_matches(&[]));
                screen::open_app(PhoneApp::None);
                players.tick(Instant::now(), None);
            }
            if app == PhoneApp::Digamma { std::fs::remove_file(sidecar).unwrap(); }
            std::fs::remove_file(path).unwrap();
            icon_style::refresh(app);
        }
    }

    #[test]
    fn back_and_idle_events_preserve_controller_ownership() {
        unsafe extern "C" fn locked(_: i32, _: *mut *const u8) -> i32 { FRAME_PAD_LOCKED }
        unsafe extern "C" fn idle(_: i32, _: *mut *const u8) -> i32 { 0 }
        unsafe extern "C" fn unlocked(_: i32, _: *mut *const u8) -> i32 { 1 }
        for app in [PhoneApp::Digamma, PhoneApp::Plexify, PhoneApp::PlexVideo, PhoneApp::GameShark] {
            screen::open_app(app);
            let owner = Some(screen::session());
            for hash in [0xde4d21cb, joaat_case(b"TEMP_EXIT_SCREEN"), joaat_lower(b"TEMP_EXIT_SCREEN")] {
                handle_app_event(hash);
                assert_eq!(screen::active_app(), app);
            }
            assert!(update(locked,owner) && update(idle,owner));
            for hash in [joaat_case(b"EXIT"), joaat_lower(b"EXIT"), 0xde4d21cb] {
                handle_app_event(hash);
                assert_eq!(screen::active_app(), app);
            }
            assert!(update(unlocked,owner) && !pad_locked());
            handle_app_event(joaat_lower(b"EXIT"));
            assert!(!screen::is_youtube_open());
        }
    }

    #[test]
    fn installed_players_supply_native_phone_frames() {
        let mut p = Players::default();
        let mut sequence = vec![];
        let mut functions = std::collections::HashSet::new();
        let mut frames: Vec<Vec<u8>> = vec![];
        for app in [PhoneApp::Plexify, PhoneApp::Digamma, PhoneApp::PlexVideo, PhoneApp::GameShark] {
            if !player_path(app).unwrap().is_file() { continue; }
            let update_fn = load_player(app).unwrap_or_else(|| panic!("failed to load {app:?}"));
            assert!(functions.insert(update_fn as usize));
            let mut frame = std::ptr::null();
            let expected = if app == PhoneApp::Digamma { 1 } else { FRAME_PAD_LOCKED };
            assert_eq!(unsafe { update_fn(1,&mut frame) }, expected, "{app:?}");
            assert!(!frame.is_null());
            let pixels = unsafe { std::slice::from_raw_parts(frame,(WIDTH*HEIGHT*4) as usize) };
            assert!(pixels.chunks_exact(4).any(|px| px[..3] != [0,0,0]));
            if app == PhoneApp::Digamma {
                assert!(pixels.chunks_exact(4).filter(|px| px[..3] == [237,116,0]).count() > 10000);
            }
            assert!(frames.iter().all(|other| pixels != other.as_slice()));
            frames.push(pixels.to_vec());
            update(update_fn, None);
            sequence.push(app);
        }
        sequence.push(sequence[0]);
        for app in sequence {
            screen::open_app(app);
            let owner = screen::session();
            p.tick(Instant::now(), Some(owner));
            assert_eq!(p.active.map(|(s,_)| s), Some(owner));
            assert_eq!(screen::active_app(), app);
            assert_eq!(pad_locked(), app != PhoneApp::Digamma);
            assert!(!screen::frame_matches(&[]));
            screen::open_app(PhoneApp::None);
            p.tick(Instant::now(),None);
            assert!(!pad_locked());
        }
    }
}
