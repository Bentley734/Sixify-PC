//! Shared VODKA phone renderer. Adapted from larp-phone-mod (GPL-3.0).
mod detour;
mod hooks;
mod intro_style;
mod player;

#[cfg(test)]
pub(crate) fn preview_intro(style: usize) -> Vec<u8> {
    intro_style::frame(crate::phone_screen::PhoneApp::Digamma, style).unwrap()
}

/// # Safety
/// `base` must be the mapped title image of the supported build, before it runs.
pub unsafe fn install(base: usize, size: usize) {
    use crate::phone_screen;
    // SAFETY: as the caller's.
    if let Err(e) = unsafe { hooks::prologues_intact(base, size) } {
        phone_screen::diag_log(&format!("not installed: {e:#}"));
        return;
    }
    // Read only the installed apps' theme choices before the first binding.
    for app in intro_style::APPS {
        if player::player_path(app).is_some_and(|path| path.is_file()) {
            intro_style::refresh(app);
        }
    }
    // SAFETY: every prologue checked; the title has not started.
    match unsafe { hooks::install(base) } {
        Ok(()) => {
            phone_screen::set_feature_enabled(true);
            player::start_background_thread();
            phone_screen::diag_log("Shared Digamma, Sixify and Netsix phone renderer ready");
        }
        Err(e) => phone_screen::diag_log(&format!("hooks::install FAILED: {e:#}")),
    }
}
