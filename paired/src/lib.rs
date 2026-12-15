//! VODKA mod for Digamma. Adapted from larp-phone-mod under GPL-3.0.
#![cfg(windows)]
// A build of one of the two mods leaves the other's parts unused.
#![cfg_attr(not(all(feature = "phone", feature = "tv")), allow(dead_code, unused_imports))]
#![allow(clippy::missing_safety_doc)]

mod d3d;
mod iat;
mod input;
mod phone_screen;
mod phone_yt;
mod tv_screen;

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Foundation::HINSTANCE;
use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::SystemServices::DLL_PROCESS_ATTACH;

/// The supported title build's image, as larp names its prepared copy.
const TITLE_IMAGE: &str = "larp-image-b99f876b74d4a77f.dll";

/// larp's folder: `larp.exe`'s, or its parent when that is `bin`.
pub(crate) fn home() -> PathBuf {
    static HOME: OnceLock<PathBuf> = OnceLock::new();
    HOME.get_or_init(|| {
        let mut buf = vec![0u16; 1024];
        // SAFETY: the process' own module, into a buffer of its length.
        let n = unsafe { GetModuleFileNameW(std::ptr::null_mut(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
        let exe = PathBuf::from(String::from_utf16_lossy(&buf[..n]));
        let dir = exe.parent().map(PathBuf::from).unwrap_or_default();
        if dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("bin")) {
            dir.parent().map(PathBuf::from).unwrap_or(dir)
        } else {
            dir
        }
    })
    .clone()
}

static MODULE: std::sync::atomic::AtomicPtr<c_void> = std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

// --- The title image's arrival (ntdll's loader notification) ---

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *const u16,
}

#[repr(C)]
struct LoadedData {
    flags: u32,
    full_name: *const UnicodeString,
    base_name: *const UnicodeString,
    base: *mut c_void,
    size: u32,
}

type Notify = unsafe extern "system" fn(reason: u32, data: *const LoadedData, context: *mut c_void);
type Register = unsafe extern "system" fn(flags: u32, notify: Notify, context: *mut c_void, cookie: *mut *mut c_void) -> i32;

static INSTALLED: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn on_dll(reason: u32, data: *const LoadedData, _context: *mut c_void) {
    const LOADED: u32 = 1;
    if reason != LOADED || data.is_null() {
        return;
    }
    // SAFETY: the loader's data for this notification.
    let (name, base, size) = unsafe {
        let d = &*data;
        if d.base_name.is_null() {
            return;
        }
        let s = &*d.base_name;
        (String::from_utf16_lossy(std::slice::from_raw_parts(s.buffer, s.length as usize / 2)), d.base as usize, d.size as usize)
    };
    if !name.eq_ignore_ascii_case(TITLE_IMAGE) || INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    phone_screen::diag_log(&format!("title image {name} mapped at {base:#x}"));
    // SAFETY: the supported build's image, mapped and not yet run (larp calls
    // its entry itself later).
    unsafe { phone_yt::install(base, size) };

}

/// The mod's name (its log is `logs\<name>.log`).
pub(crate) const MOD_NAME: &str = "digamma";

fn start() {
    phone_screen::diag_log(&format!("{MOD_NAME} loaded (home {})", home().display()));
    // SAFETY: ntdll is always loaded; the export's documented signature.
    let register = unsafe {
        let ntdll = GetModuleHandleW(wide("ntdll.dll").as_ptr());
        GetProcAddress(ntdll, c"LdrRegisterDllNotification".as_ptr().cast())
    };
    let Some(register) = register else {
        phone_screen::diag_log("no LdrRegisterDllNotification: not installed");
        return;
    };
    // SAFETY: as above.
    let register: Register = unsafe { std::mem::transmute(register) };
    let mut cookie = std::ptr::null_mut();
    // SAFETY: a static callback, kept for the process' life.
    let status = unsafe { register(0, on_dll, std::ptr::null_mut(), &mut cookie) };
    if status < 0 {
        phone_screen::diag_log(&format!("LdrRegisterDllNotification failed: {status:#x}"));
        return;
    }
    // SAFETY: patching larp.exe's own import table entries.
    unsafe {
        d3d::hook_device_creation();
        input::hook_keyboard();
        input::hook_pad();
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: HINSTANCE, reason: u32, _reserved: *mut c_void) -> i32 {
    if reason == DLL_PROCESS_ATTACH {
        MODULE.store(_module, Ordering::Release);
        start();
    }
    1
}
