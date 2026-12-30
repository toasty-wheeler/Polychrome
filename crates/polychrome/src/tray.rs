//! Tray icon, show/hide of the main window, and "start with Windows".

use std::sync::atomic::{AtomicIsize, Ordering};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowPlacement, SetWindowPlacement, WINDOWPLACEMENT, WPF_SETMINPOSITION,
    GetWindowLongPtrW, IsIconic, IsWindowVisible, SetForegroundWindow, SetWindowLongPtrW, ShowWindow, GWL_EXSTYLE,
    SW_HIDE, SW_RESTORE, SW_SHOW, SW_SHOWMINNOACTIVE, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};

static HWND: AtomicIsize = AtomicIsize::new(0);

pub fn set_hwnd(h: isize) {
    HWND.store(h, Ordering::SeqCst);
}

/// Put the window away to the tray. It is minimized with no taskbar button
/// (a tool window) rather than hidden: eframe asks a hidden window to redraw,
/// Windows never paints hidden windows, and eframe then polls flat out (a
/// whole CPU core). A minimized window is still painted, so eframe idles.
pub fn hide_window() {
    let h = HWND.load(Ordering::SeqCst);
    if h != 0 {
        unsafe {
            // The taskbar picks up a style change only while the window is hidden.
            ShowWindow(h as _, SW_HIDE);
            let ex = GetWindowLongPtrW(h as _, GWL_EXSTYLE);
            SetWindowLongPtrW(h as _, GWL_EXSTYLE, (ex | WS_EX_TOOLWINDOW as isize) & !(WS_EX_APPWINDOW as isize));
            // A minimized window with no taskbar button is parked as a small
            // title bar on the desktop. Park it off-screen instead.
            let mut wp: WINDOWPLACEMENT = std::mem::zeroed();
            wp.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
            if GetWindowPlacement(h as _, &mut wp) != 0 {
                wp.flags |= WPF_SETMINPOSITION;
                wp.ptMinPosition = POINT { x: -32000, y: -32000 };
                wp.showCmd = SW_SHOWMINNOACTIVE as _;
                SetWindowPlacement(h as _, &wp);
            } else {
                ShowWindow(h as _, SW_SHOWMINNOACTIVE);
            }
        }
    }
}

/// Whether the window can be seen: not hidden to the tray and not minimized.
pub fn window_shown() -> bool {
    let h = HWND.load(Ordering::SeqCst);
    h == 0 || unsafe { IsWindowVisible(h as _) != 0 && IsIconic(h as _) == 0 }
}

pub fn show_window() {
    let h = HWND.load(Ordering::SeqCst);
    if h != 0 {
        unsafe {
            let ex = GetWindowLongPtrW(h as _, GWL_EXSTYLE);
            if ex & WS_EX_TOOLWINDOW as isize != 0 {
                ShowWindow(h as _, SW_HIDE);
                SetWindowLongPtrW(h as _, GWL_EXSTYLE, ex & !(WS_EX_TOOLWINDOW as isize));
            }
            ShowWindow(h as _, SW_SHOW);
            ShowWindow(h as _, SW_RESTORE);
            SetForegroundWindow(h as _);
        }
    }
}

include!("icon_art.rs");

pub fn create(ctx: eframe::egui::Context) -> Option<TrayIcon> {
    let menu = Menu::new();
    let open = MenuItem::new("Open Polychrome", true, None);
    let quit = MenuItem::new("Quit", true, None);
    menu.append(&open).ok()?;
    menu.append(&quit).ok()?;
    let (open_id, quit_id) = (open.id().clone(), quit.id().clone());
    let icon = tray_icon::Icon::from_rgba(icon_rgba(32), 32, 32).ok()?;
    let tray = TrayIconBuilder::new()
        .with_tooltip("Polychrome")
        .with_icon(icon)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .ok()?;
    let c2 = ctx.clone();
    MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
        if e.id == quit_id {
            log::info!("quit from tray");
            crate::openrgb_host::stop();
            std::process::exit(0);
        } else if e.id == open_id {
            show_window();
            c2.request_repaint();
        }
    }));
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = e
        {
            show_window();
            ctx.request_repaint();
        }
    }));
    Some(tray)
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub fn autostart_enabled() -> bool {
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .and_then(|k| k.get_value::<String, _>("Polychrome"))
        .is_ok()
}

fn startup_command(exe: &std::path::Path, agents: bool) -> String {
    let extra = if agents { " --agents" } else { "" };
    format!("\"{}\" --tray{extra}", exe.display())
}

#[test]
fn tray_startup_keeps_agent_access_opt_in() {
    let exe = std::path::Path::new(r"C:\Program Files\Polychrome.exe");
    assert_eq!(startup_command(exe, false), r#""C:\Program Files\Polychrome.exe" --tray"#);
    assert_eq!(startup_command(exe, true), r#""C:\Program Files\Polychrome.exe" --tray --agents"#);
}

pub fn set_autostart(on: bool) -> Result<(), String> {
    let (key, _) = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .create_subkey(RUN_KEY)
        .map_err(|e| e.to_string())?;
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        key.set_value("Polychrome", &startup_command(&exe, std::env::args().any(|a| a == "--agents")))
            .map_err(|e| e.to_string())
    } else {
        match key.delete_value("Polychrome") {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}
