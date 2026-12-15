//! Digamma for the VODKA phone. Adapted from larp-phone-mod (GPL-3.0).
mod detour;
mod hooks;
mod player;

/// # Safety
/// `base` must be the mapped title image of the supported build, before it runs.
pub unsafe fn install(base: usize, size: usize) {
    use crate::phone_screen;
    // SAFETY: as the caller's.
    if let Err(e) = unsafe { hooks::prologues_intact(base, size) } {
        phone_screen::diag_log(&format!("not installed: {e:#}"));
        return;
    }
    // SAFETY: every prologue checked; the title has not started.
    match unsafe { hooks::install(base) } {
        Ok(()) => {
            phone_screen::set_feature_enabled(true);
            player::start_background_thread();
            phone_screen::diag_log("Shared Digamma and Spotiϝy phone renderer ready");
        }
        Err(e) => phone_screen::diag_log(&format!("hooks::install FAILED: {e:#}")),
    }
}
