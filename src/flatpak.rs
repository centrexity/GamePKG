//! Packaging-environment detection shared by the desktop app.
//!
//! The Flatpak build ships a launcher that runs the real GamePKG executable on
//! the host. In that mode Flatpak owns application updates, so the portable
//! updater must stay out of the way.

/// True when the running desktop app was started by the Flatpak launcher.
pub(crate) fn active() -> bool {
    std::env::var_os("GAMEPKG_FLATPAK").is_some()
}
