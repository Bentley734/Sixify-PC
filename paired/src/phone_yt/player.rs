//! Sole owner of both native frame producers. SPDX-License-Identifier: GPL-3.0-only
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

const WIDTH: u32 = 864;
const HEIGHT: u32 = 1536;
type Update = unsafe extern "C" fn(i32, *mut *const u8) -> i32;
const FRAME_PAD_LOCKED: i32 = 2;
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
        PhoneApp::None => return None,
    };
    Some(player_root()?.join(folder).join("Player.dll"))
}

fn load_player(app: PhoneApp) -> Option<Update> {
    let export = match app {
        PhoneApp::Digamma => c"digamma_update",
        PhoneApp::Plexify => c"plexify_update",
        PhoneApp::None => return None,
    };
    let path = player_path(app)?;
    if !path.is_absolute() { return None; }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: absolute per-app path. Both DLLs share a basename, so never
    // query a module by basename or search the game's working directory.
    let dll = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(),
        LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if dll.is_null() { return None; }
    // SAFETY: both players expose the same C frame ABI. Keep each loaded.
    let Some(func) = (unsafe { GetProcAddress(dll, export.as_ptr().cast()) }) else {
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
    if screen::session() != owner { return true; }
    if result != 0 {
        PAD_LOCKED.store(result == FRAME_PAD_LOCKED, Ordering::Release);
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
    active: Option<(Session, Update)>,
    next_music: Option<Instant>,
}

impl Players {
    fn tick(&mut self, now: Instant, visible: Option<Session>) {
        if let Some((previous, player)) = self.active && Some(previous) != visible {
            // Unlock and let the outgoing app release SDL before giving the
            // other player any input. Digamma is suspended exactly once.
            update(player, None);
            PAD_LOCKED.store(false, Ordering::Release);
            self.active = None;
            if previous.app() == PhoneApp::Plexify {
                self.next_music = Some(now + MUSIC_INTERVAL);
            }
        }
        if visible.map(Session::app) != Some(PhoneApp::Plexify)
            && let Some(music) = self.music
            && self.next_music.is_none_or(|next| now >= next)
        {
            update(music, None);
            self.next_music = Some(now + MUSIC_INTERVAL);
        }
        let Some(owner) = visible else { return; };
        let app = owner.app();
        let slot = match app {
            PhoneApp::Digamma => &mut self.games,
            PhoneApp::Plexify => &mut self.music,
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
        if !update(player, Some(owner)) { screen::dismiss(owner); }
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
        // Hold emulation and menu input behind Digamma's launch artwork.
        players.tick(now, (open && !screen::splash_active()).then_some(owner));
        // Both players poll their own keyboard and XInput state.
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
        p.tick(now,Some(screen::session()));
        assert!(pad_locked());
        screen::open_app(PhoneApp::None);
        p.tick(now,None);
        assert!(!pad_locked());
        p.tick(now + MUSIC_INTERVAL / 2,None);
        p.tick(now + MUSIC_INTERVAL,None);
        assert_eq!(&*CALLS.lock().unwrap(), &["music","background","background"]);
        screen::open_app(PhoneApp::Digamma);
        p.tick(now + MUSIC_INTERVAL,Some(screen::session()));
        p.tick(now + MUSIC_INTERVAL * 2,Some(screen::session()));
        assert_eq!(screen::active_app(),PhoneApp::Digamma);
        assert!(pad_locked());
        screen::open_app(PhoneApp::Plexify);
        p.tick(now + MUSIC_INTERVAL * 2,Some(screen::session()));
        screen::open_app(PhoneApp::None);
        p.tick(now + MUSIC_INTERVAL * 2,None);
        assert_eq!(&*CALLS.lock().unwrap(), &["music","background","background","game",
            "background","game","suspend","music","background"]);
        assert!(!pad_locked());
    }

    #[test]
    fn back_and_idle_events_preserve_controller_ownership() {
        unsafe extern "C" fn locked(_: i32, _: *mut *const u8) -> i32 { FRAME_PAD_LOCKED }
        unsafe extern "C" fn idle(_: i32, _: *mut *const u8) -> i32 { 0 }
        unsafe extern "C" fn unlocked(_: i32, _: *mut *const u8) -> i32 { 1 }
        for app in [PhoneApp::Digamma, PhoneApp::Plexify] {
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
    fn both_real_players_supply_native_phone_frames() {
        let games = load_player(PhoneApp::Digamma).unwrap();
        let songs = load_player(PhoneApp::Plexify).unwrap();
        assert_ne!(games as usize, songs as usize);
        let mut frame = std::ptr::null();
        assert_eq!(unsafe { games(1,&mut frame) },1);
        assert!(!frame.is_null());
        let first = unsafe { std::slice::from_raw_parts(frame,(WIDTH*HEIGHT*4) as usize) }.to_vec();
        assert!(first.chunks_exact(4).filter(|px| px[..3] == [237,116,0]).count() > 10000);
        update(games,None);
        frame = std::ptr::null();
        assert_eq!(unsafe { songs(1,&mut frame) },FRAME_PAD_LOCKED);
        assert!(!frame.is_null());
        let second = unsafe { std::slice::from_raw_parts(frame,(WIDTH*HEIGHT*4) as usize) };
        assert!(first.as_slice() != second);
        assert!(second.chunks_exact(4).any(|px| px[..3]!=[0,0,0]));
        update(songs,None);
        let mut p = Players { games: Some(games), music: Some(songs), ..Players::default() };
        for app in [PhoneApp::Plexify,PhoneApp::Digamma,PhoneApp::Plexify] {
            screen::open_app(app);
            p.tick(Instant::now(),Some(screen::session()));
            assert_eq!(screen::active_app(), app);
            assert_eq!(pad_locked(), app==PhoneApp::Plexify);
            screen::open_app(PhoneApp::None);
            p.tick(Instant::now(),None);
            assert!(!pad_locked());
        }
    }
}
