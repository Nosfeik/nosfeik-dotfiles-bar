//! Backend services. Window state and transient-window timers belong to views.

pub mod apps;
pub mod brightness;
pub mod clipboard;
pub mod display;
pub mod gestures;
pub mod i3;
pub mod keyboard;
pub mod media;
pub mod notifications;
pub mod pulse;
pub mod pulse_ffi;
pub mod rog;
pub mod sys;
pub mod tray;
pub mod util;
pub mod wallpaper;
pub mod weather;
pub mod workspace;

/// Start each long-lived service; wallpaper scanning is requested on demand.
pub fn start_all() {
    tray::start();
    rog::start();
    sys::start();
    i3::start();
    gestures::start();
    pulse::start();
    notifications::start();
    media::start();
    apps::start();
    clipboard::start();
    display::start();
    keyboard::start();
    weather::start();
}
