//! Sole owner of the native frame producers. SPDX-License-Identifier: GPL-3.0-only
use super::intro_style;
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
const FRAME_LOCKED_STYLE_CHANGED: i32 = 4; // Spotify and Plex v2
static PAD_LOCKED: AtomicBool = AtomicBool::new(false);
const MUSIC_INTERVAL: Duration = Duration::from_millis(100);
const INTRO_TIME: Duration = Duration::from_secs(1);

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
        intro_style::refresh(owner.app());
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

// The first page belongs to the player worker, like the library and game.
// Keep the completed session across window focus changes, even when the
// native player is suspended. Only a new phone launch gets a new first page.
#[derive(Default)]
enum LaunchPage {
    #[default]
    Closed,
    Intro(Session, Instant),
    Player(Session),
}

impl LaunchPage {
    fn ready(&mut self, owner: Session, now: Instant,
             load_intro: impl FnOnce() -> windows::core::Result<Vec<u8>>) -> bool {
        match *self {
            Self::Player(session) if session == owner => true,
            Self::Intro(session, until) if session == owner => {
                if now < until { return false; }
                *self = Self::Player(owner);
                true
            }
            _ => match load_intro() {
                Ok(pixels) => {
                    screen::submit_frame(owner, WIDTH, HEIGHT, &pixels);
                    // Give the artwork a full second after decoding.
                    *self = Self::Intro(owner, now.max(Instant::now()) + INTRO_TIME);
                    false
                }
                Err(error) => {
                    diag_log(&format!("Skipping {:?} intro: {error}", owner.app()));
                    *self = Self::Player(owner);
                    true
                }
            }
        }
    }
}

#[derive(Default)]
struct Players {
    page: LaunchPage,
    games: Option<Update>,
    music: Option<Update>,
    video: Option<Update>,
    active: Option<(Session, Update)>,
    next_music: Option<Instant>,
}

impl Players {
    fn tick(&mut self, now: Instant, visible: Option<Session>) {
        if let Some((previous, player)) = self.active && Some(previous) != visible {
            // Unlock and let the outgoing app release SDL before giving the
            // next player any input. Games and video suspend exactly once.
            update(player, None);
            // Also cover direct phone closure, older players and loss of focus.
            intro_style::refresh(previous.app());
            PAD_LOCKED.store(false, Ordering::Release);
            self.active = None;
            if previous.app() == PhoneApp::Plexify {
                self.next_music = Some(now + MUSIC_INTERVAL);
            }
        }
        // The initial page is a normal frame. Keep servicing the hidden
        // music player through all intros, including reopening Spotify.
        let ready = visible.filter(|&owner| {
            let app = owner.app();
            app != PhoneApp::None && owner == screen::session() &&
                self.page.ready(owner, now, || intro_style::frame(app, intro_style::refresh(app)))
        });
        if ready.map(Session::app) != Some(PhoneApp::Plexify)
            && let Some(music) = self.music
            && self.next_music.is_none_or(|next| now >= next)
        {
            update(music, None);
            self.next_music = Some(now + MUSIC_INTERVAL);
        }
        let Some(owner) = ready else { return; };
        if owner != screen::session() { return; }
        let app = owner.app();
        let slot = match app {
            PhoneApp::Digamma => &mut self.games,
            PhoneApp::Plexify => &mut self.music,
            PhoneApp::PlexVideo => &mut self.video,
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
            intro_style::refresh(app);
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
    fn intro_deadline(players: &Players) -> Instant {
        let LaunchPage::Intro(_, deadline) = &players.page else { panic!("expected intro") };
        *deadline
    }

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
        let start = Instant::now();
        screen::open_app(PhoneApp::Plexify);
        p.tick(start, Some(screen::session()));
        assert!(p.active.is_none());
        let now = intro_deadline(&p);
        p.tick(now, Some(screen::session()));
        assert!(pad_locked());
        screen::open_app(PhoneApp::None);
        p.tick(now, None);
        assert!(!pad_locked());
        p.tick(now + MUSIC_INTERVAL / 2, None);
        p.tick(now + MUSIC_INTERVAL, None);
        assert_eq!(&*CALLS.lock().unwrap(), &["background","music","background","background"]);
        CALLS.lock().unwrap().clear();
        screen::open_app(PhoneApp::Digamma);
        p.tick(now + MUSIC_INTERVAL, Some(screen::session()));
        p.tick(now + MUSIC_INTERVAL * 2, Some(screen::session()));
        assert!(screen::frame_matches(&intro_style::frame(PhoneApp::Digamma, intro_style::current(PhoneApp::Digamma).menu).unwrap()));
        assert!(!pad_locked());
        let live = intro_deadline(&p);
        // The fixture clock is synthetic. Schedule the next audio poll explicitly.
        p.next_music = Some(live);
        p.tick(live, Some(screen::session()));
        assert_eq!(screen::active_app(),PhoneApp::Digamma);
        assert!(pad_locked());
        screen::open_app(PhoneApp::Plexify);
        p.tick(live, Some(screen::session()));
        assert!(!pad_locked());
        p.tick(live + MUSIC_INTERVAL, Some(screen::session()));
        assert!(p.active.is_none());
        p.tick(intro_deadline(&p), Some(screen::session()));
        screen::open_app(PhoneApp::None);
        p.tick(live, None);
        assert_eq!(&*CALLS.lock().unwrap(), &["background","background","game","suspend",
            "background","music","background"]);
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
        p.tick(Instant::now(), Some(owner));
        let now = intro_deadline(&p);
        assert!(p.active.is_none());
        assert_eq!(&*EVENTS.lock().unwrap(), &["tick"]);
        p.tick(now, Some(owner));
        assert!(pad_locked());
        p.tick(now, None); // Focus loss.
        assert!(!pad_locked());
        p.tick(now + MUSIC_INTERVAL, None);
        p.tick(now + MUSIC_INTERVAL, Some(owner));
        assert!(pad_locked());
        screen::open_app(PhoneApp::Plexify);
        p.tick(now + MUSIC_INTERVAL, Some(screen::session()));
        assert_eq!(&*EVENTS.lock().unwrap(), &["tick","tick","show","pause","tick","show","pause"]);
        let reopened = intro_deadline(&p);
        p.tick(reopened, Some(screen::session()));
        screen::open_app(PhoneApp::PlexVideo);
        p.tick(reopened, Some(screen::session()));
        p.next_music = Some(intro_deadline(&p));
        p.tick(intro_deadline(&p), Some(screen::session()));
        screen::open_app(PhoneApp::None);
        p.tick(reopened, None);
        p.tick(reopened, None);
        assert_eq!(&EVENTS.lock().unwrap()[7..], &["music","tick","tick","show","pause"]);
        assert!(!pad_locked());
    }

    #[test]
    fn first_page_is_replaced_once_per_launch_even_if_focus_is_lost() {
        use std::io::Write;
        unsafe extern "C" fn idle(_: i32, _: *mut *const u8) -> i32 { 0 }
        // build.py creates a fresh test-only player tree below paired/build.
        let root = player_root().expect("temporary test root");
        assert!(root.starts_with(Path::new(env!("CARGO_MANIFEST_DIR")).join("build")));
        let prefs = root.join("Digamma").join("preferences.bin");
        let iphone = intro_style::frame(PhoneApp::Digamma, 0).unwrap();
        let vice_pink = intro_style::frame(PhoneApp::Digamma, 5).unwrap();
        let mut players = Players { games: Some(idle), ..Players::default() };
        let now = Instant::now();
        screen::open_app(PhoneApp::None);
        screen::open_app(PhoneApp::Digamma);
        let owner = screen::session();
        players.tick(now, Some(owner));
        let until = intro_deadline(&players);
        assert!(until >= now + Duration::from_secs(1));
        assert!(screen::frame_matches(&iphone));
        assert!(players.active.is_none());
        // A changed preference applies only to the next launch.
        std::fs::File::create_new(&prefs).unwrap()
            .write_all(&[0, 0, 0, 0, 0, 0, 5, 0, 0, 20]).unwrap();
        players.tick(now, None);
        players.tick(until - Duration::from_millis(1), Some(owner));
        assert!(players.active.is_none());
        players.tick(until, Some(owner));
        assert!(players.active.is_some());
        // If the first player tick produces nothing, the preceding frame
        // stays intact. There is no blank frame at the one-second boundary.
        assert!(screen::frame_matches(&iphone));
        let menu = [42, 17, 3, 255];
        screen::submit_frame(owner, 1, 1, &menu);
        for i in 0..200 {
            screen::open_app(PhoneApp::Digamma);
            if i % 7 == 0 { players.tick(now, None); }
            players.tick(now + Duration::from_millis(i * 100), Some(owner));
            assert!(screen::frame_matches(&menu));
            assert!(players.active.is_some());
        }
        screen::open_app(PhoneApp::None);
        screen::open_app(PhoneApp::Digamma);
        let next = screen::session();
        assert_ne!(next, owner);
        players.tick(now, Some(next));
        assert!(screen::frame_matches(&vice_pink));
        std::fs::remove_file(prefs).unwrap();
        assert!(players.active.is_none());
        screen::open_app(PhoneApp::None);
        players.tick(intro_deadline(&players), Some(next));
        assert!(screen::frame_matches(&[]));
        assert!(players.active.is_none());
    }

    #[test]
    fn only_digamma_can_signal_a_new_emulator_icon() {
        unsafe extern "C" fn changed(_: i32, _: *mut *const u8) -> i32 { FRAME_MENU_STYLE_CHANGED }
        let root = player_root().unwrap();
        assert!(root.starts_with(Path::new(env!("CARGO_MANIFEST_DIR")).join("build")));
        let prefs = root.join("Digamma/preferences.bin");
        assert!(!prefs.exists());
        assert_eq!(intro_style::refresh(PhoneApp::Digamma), 0);
        std::fs::write(&prefs, [4, 0, 0, 0, 0, 0, 7, 0, 0, 10]).unwrap();
        for app in [PhoneApp::PlexVideo, PhoneApp::Plexify, PhoneApp::Digamma] {
            screen::open_app(app);
            assert!(update(changed, Some(screen::session())));
            assert_eq!(intro_style::selected(PhoneApp::Digamma), if app == PhoneApp::Digamma { 7 } else { 0 });
            assert!(!pad_locked());
        }
        screen::open_app(PhoneApp::None);
        std::fs::remove_file(prefs).unwrap();
        intro_style::refresh(PhoneApp::Digamma);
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
        players.page = LaunchPage::Player(owner);
        std::fs::write(&prefs, [0, 0, 0, 0, 0, 0, 6, 0, 0, 10]).unwrap();
        players.tick(Instant::now(), Some(owner));
        assert_eq!(screen::active_app(), PhoneApp::None);
        assert_eq!(intro_style::selected(PhoneApp::Digamma), 6);
        std::fs::write(&prefs, [0, 0, 0, 0, 0, 0, 3, 0, 0, 10]).unwrap();
        players.tick(Instant::now(), None);
        assert_eq!(intro_style::selected(PhoneApp::Digamma), 3);
        std::fs::remove_file(prefs).unwrap();
        assert_eq!(intro_style::refresh(PhoneApp::Digamma), 0);
    }

    #[test]
    fn media_style_changes_are_locked_and_independent() {
        unsafe extern "C" fn changed(_: i32, _: *mut *const u8) -> i32 { FRAME_LOCKED_STYLE_CHANGED }
        let root = player_root().unwrap();
        assert!(root.starts_with(Path::new(env!("CARGO_MANIFEST_DIR")).join("build")));
        let music = PhoneApp::Plexify;
        let video = PhoneApp::PlexVideo;
        let game_style = intro_style::selected(PhoneApp::Digamma);
        let mp = root.join("Plexify/settings.txt");
        let vp = root.join("PlexVideo/prefs.bin");
        for path in [&mp, &vp] {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            assert!(!path.exists());
        }
        assert_eq!(intro_style::refresh(music), 7);
        assert_eq!(intro_style::refresh(video), 7);
        std::fs::write(&mp, "Plexify-PC 1\n2 1 50 0 0\n").unwrap();
        std::fs::write(&vp, [1, 50, 6]).unwrap();
        for app in [music, video] {
            screen::open_app(app);
            assert!(update(changed, Some(screen::session())));
            assert!(pad_locked());
            assert_eq!(intro_style::selected(music), 2);
            assert_eq!(intro_style::selected(video), if app == music { 7 } else { 6 });
            assert_eq!(intro_style::selected(PhoneApp::Digamma), game_style);
        }
        PAD_LOCKED.store(false, Ordering::Release);
        screen::open_app(PhoneApp::None);
        for prefs in [mp, vp] { std::fs::remove_file(prefs).unwrap(); }
        for app in [music, video] { intro_style::refresh(app); }
    }

    #[test]
    fn pinned_home_icons_survive_menu_changes_and_reset_on_request() {
        let root = player_root().unwrap();
        assert!(root.starts_with(Path::new(env!("CARGO_MANIFEST_DIR")).join("build")));
        for app in intro_style::APPS {
            let folder = player_path(app).unwrap().parent().unwrap().to_owned();
            std::fs::create_dir_all(&folder).unwrap();
            let path = folder.join(match app {
                PhoneApp::Digamma => "preferences.bin",
                PhoneApp::Plexify => "settings.txt",
                PhoneApp::PlexVideo => "prefs.bin",
                PhoneApp::None => unreachable!(),
            });
            let sidecar = folder.join("icon.bin");
            assert!(!path.exists() && !sidecar.exists());
            let mut players = Players::default();
            for (menu, choice, expected) in [(5u8, 3, 2), (6, 3, 2), (6, 0, 6)] {
                match app {
                    PhoneApp::Digamma => {
                        std::fs::write(&path, [0,0,0,0,0,0,menu,0,0,5]).unwrap();
                        std::fs::write(&sidecar, [choice]).unwrap();
                    }
                    PhoneApp::Plexify => std::fs::write(&path, format!("Plexify-PC 1\n{menu} 1 50 0 0 {choice}\n")).unwrap(),
                    PhoneApp::PlexVideo => std::fs::write(&path, [1,50,menu,choice]).unwrap(),
                    PhoneApp::None => unreachable!(),
                }
                screen::open_app(app);
                players.tick(Instant::now(), Some(screen::session()));
                assert_eq!(intro_style::selected(app), expected);
                assert!(screen::frame_matches(&intro_style::frame(app, menu as usize).unwrap()));
                screen::open_app(PhoneApp::None);
            }
            if app == PhoneApp::Digamma { std::fs::remove_file(sidecar).unwrap(); }
            std::fs::remove_file(path).unwrap();
            intro_style::refresh(app);
        }
    }

    #[test]
    fn cancelled_media_intros_never_start_or_overwrite_the_next_app() {
        unsafe extern "C" fn idle(_: i32, _: *mut *const u8) -> i32 { 0 }
        let mut p = Players { music: Some(idle), video: Some(idle), ..Players::default() };
        screen::open_app(PhoneApp::None);
        for app in [PhoneApp::Plexify, PhoneApp::PlexVideo, PhoneApp::Plexify] {
            screen::open_app(app);
            let owner = screen::session();
            let now = Instant::now();
            p.tick(now, Some(owner));
            let deadline = intro_deadline(&p);
            assert!(deadline >= now + INTRO_TIME);
            let art = intro_style::frame(app, intro_style::selected(app)).unwrap();
            assert!(screen::frame_matches(&art));
            p.tick(now, None);
            p.tick(deadline - Duration::from_millis(1), Some(owner));
            assert!(p.active.is_none());
            assert_eq!(intro_deadline(&p), deadline);
            assert!(screen::frame_matches(&art));
        }
        let stale = screen::session();
        screen::open_app(PhoneApp::None);
        p.tick(intro_deadline(&p), Some(stale));
        assert!(p.active.is_none() && screen::frame_matches(&[]));
    }

    #[test]
    fn failed_intro_goes_directly_to_player_without_retrying() {
        let mut page = LaunchPage::default();
        screen::open_app(PhoneApp::None);
        screen::open_app(PhoneApp::Digamma);
        let owner = screen::session();
        let now = Instant::now();
        assert!(page.ready(owner, now, || Err(windows::core::Error::from_hresult(
            windows::Win32::Foundation::E_FAIL
        ))));
        assert!(page.ready(owner, now, || panic!("retried a failed intro")));
        assert!(screen::frame_matches(&[]));
        screen::open_app(PhoneApp::None);
    }

    #[test]
    fn back_and_idle_events_preserve_controller_ownership() {
        unsafe extern "C" fn locked(_: i32, _: *mut *const u8) -> i32 { FRAME_PAD_LOCKED }
        unsafe extern "C" fn idle(_: i32, _: *mut *const u8) -> i32 { 0 }
        unsafe extern "C" fn unlocked(_: i32, _: *mut *const u8) -> i32 { 1 }
        for app in [PhoneApp::Digamma, PhoneApp::Plexify, PhoneApp::PlexVideo] {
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
        for app in [PhoneApp::Plexify, PhoneApp::Digamma, PhoneApp::PlexVideo] {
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
            let opened = Instant::now();
            p.tick(opened,Some(screen::session()));
            let art = intro_style::frame(app, intro_style::current(app).menu).unwrap();
            assert!(screen::frame_matches(&art));
            assert!(p.active.is_none());
            p.tick(intro_deadline(&p), Some(screen::session()));
            assert!(!screen::frame_matches(&art));
            assert!(!screen::frame_matches(&[]));
            assert_eq!(screen::active_app(), app);
            assert_eq!(pad_locked(), app != PhoneApp::Digamma);
            assert!(!screen::frame_matches(&[]));
            screen::open_app(PhoneApp::None);
            p.tick(Instant::now(),None);
            assert!(!pad_locked());
        }
    }
}
