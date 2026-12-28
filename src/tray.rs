use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use slint::{CloseRequestResponse, ComponentHandle};

use crate::app::{AppWindow, Fans, Tray, check_now};
use crate::instance;
use crate::settings::{self, Flag};

static VISIBLE: AtomicBool = AtomicBool::new(true);

pub fn is_visible() -> bool {
    VISIBLE.load(Ordering::Relaxed)
}

pub fn connect(window: &AppWindow) -> Result<Tray, slint::PlatformError> {
    let tray = Tray::new()?;
    let weak = window.as_weak();
    tray.on_open(move || {
        if let Some(window) = weak.upgrade() {
            show(&window);
        }
    });
    let weak = window.as_weak();
    tray.on_reset(move || {
        if let Some(window) = weak.upgrade() {
            window.global::<Fans>().invoke_reset();
        }
    });
    tray.on_quit(|| {
        let _ = slint::quit_event_loop();
    });
    window.window().on_close_requested(|| {
        if !settings::is_on(Flag::NoTray) && desktop_has_tray() {
            VISIBLE.store(false, Ordering::Relaxed);
        } else {
            let _ = slint::quit_event_loop();
        }
        CloseRequestResponse::HideWindow
    });
    set_enabled(&tray, !settings::is_on(Flag::NoTray));
    window.set_tray_on(!settings::is_on(Flag::NoTray));
    let weak = tray.as_weak();
    window.on_set_tray(move |on| {
        settings::set(Flag::NoTray, !on);
        if let Some(tray) = weak.upgrade() {
            set_enabled(&tray, on);
        }
    });
    let weak = window.as_weak();
    instance::listen(move || {
        let _ = weak.upgrade_in_event_loop(|window| show(&window));
    });
    Ok(tray)
}

fn set_enabled(tray: &Tray, on: bool) {
    let result = if on { tray.show() } else { tray.hide() };
    if let Err(error) = result {
        eprintln!("tray: {error}");
    }
}

fn show(window: &AppWindow) {
    VISIBLE.store(true, Ordering::Relaxed);
    check_now();
    let _ = window.show();
    window.window().set_minimized(false);
}

fn desktop_has_tray() -> bool {
    Command::new("busctl")
        .args(["--user", "status", "org.kde.StatusNotifierWatcher"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}
