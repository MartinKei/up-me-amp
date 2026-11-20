//! up-me-amp desktop shell. The window is native and static: it shows without any
//! data. The app stays resident: closing the window hides it, and the hotkey, the
//! Dock icon, and the menu bar item show it again.

mod actions;
pub mod commands;
use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSApplication, NSWindow, NSWindowAnimationBehavior};
use std::cell::OnceCell;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{
    Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent,
    image::Image,
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
    window::Color,
};

/// Test seam (`--features test-seam` only): `UMA_SHELL_NO_ACTIVATE=1` keeps the app
/// from taking the focus, at launch and on show. Without the feature it is always false.
static NO_ACTIVATE: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// The main NSWindow. Only the main thread sets and reads it.
    static MAIN_WINDOW: OnceCell<Retained<NSWindow>> = const { OnceCell::new() };
}

/// Shows the existing window synchronously on the main thread.
/// Tauri `show()` and `set_focus()` each queue a message through the event loop;
/// the direct AppKit calls avoid these hops.
fn show(mtm: MainThreadMarker) {
    MAIN_WINDOW.with(|cell| {
        if let Some(window) = cell.get() {
            window.orderFrontRegardless();
            window.makeKeyWindow();
            if !NO_ACTIVATE.load(Ordering::Relaxed) {
                NSApplication::sharedApplication(mtm).activate();
            }
        }
    });
}

fn hide(_mtm: MainThreadMarker) {
    MAIN_WINDOW.with(|cell| {
        if let Some(window) = cell.get() {
            window.orderOut(None);
        }
    });
}

/// Runs `show` now when on the main thread, else queues it once.
fn show_from_any_thread(app: &tauri::AppHandle) {
    match MainThreadMarker::new() {
        Some(mtm) => show(mtm),
        None => {
            let _ = app.run_on_main_thread(|| {
                if let Some(mtm) = MainThreadMarker::new() {
                    show(mtm);
                }
            });
        }
    }
}

/// Test seam triggers: in test mode, SIGUSR1 runs the native `show` on the main thread, and
/// SIGUSR2 tells the page to refresh from the cache (the `sync-finished` event, as after
/// the app's own sync). Each handler only writes one byte to a pipe (async-signal-safe).
#[cfg(feature = "test-seam")]
static SHOW_PIPE_WRITE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
#[cfg(feature = "test-seam")]
extern "C" fn on_test_signal(signal: libc::c_int) {
    let fd = SHOW_PIPE_WRITE.load(Ordering::Relaxed);
    let byte: u8 = if signal == libc::SIGUSR2 { 2 } else { 1 };
    if fd >= 0 {
        unsafe { libc::write(fd, [byte].as_ptr().cast(), 1) };
    }
}
#[cfg(feature = "test-seam")]
fn install_test_show_signal(app: tauri::AppHandle) {
    let mut fds = [0; 2];
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return;
    }
    SHOW_PIPE_WRITE.store(fds[1], Ordering::Relaxed);
    let handler: extern "C" fn(libc::c_int) = on_test_signal;
    unsafe { libc::signal(libc::SIGUSR1, handler as libc::sighandler_t) };
    unsafe { libc::signal(libc::SIGUSR2, handler as libc::sighandler_t) };
    std::thread::spawn(move || {
        let mut byte = 0u8;
        while unsafe { libc::read(fds[0], (&mut byte as *mut u8).cast(), 1) } == 1 {
            if byte == 2 {
                use tauri::Emitter;
                let _ = app.emit(
                    "sync-finished",
                    serde_json::json!({ "ok": true, "message": "test refresh" }),
                );
                continue;
            }
            let _ = app.run_on_main_thread(|| {
                if let Some(mtm) = MainThreadMarker::new() {
                    show(mtm);
                }
            });
        }
    });
}

pub fn run() {
    let config = commands::Config::from_env().expect("cannot read the up-me-amp configuration");
    let background = std::env::args_os().any(|arg| arg == "--background");
    let no_activate =
        cfg!(feature = "test-seam") && std::env::var_os("UMA_SHELL_NO_ACTIVATE").is_some();
    NO_ACTIVATE.store(no_activate, Ordering::Relaxed);
    let app = commands::register(tauri::Builder::default(), config)
        .activate_ignoring_other_apps(!no_activate)
        .setup(move |app| {
            let mtm = MainThreadMarker::new().expect("setup runs on the main thread");
            let window =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                    .title("up-me-amp")
                    .inner_size(720.0, 480.0)
                    .background_color(Color(31, 34, 39, 255))
                    .visible(!background)
                    .build()?;
            let ns_window = window.ns_window()?.cast::<NSWindow>();
            // SAFETY: Tauri returns a valid NSWindow pointer for a built window.
            let ns_window = unsafe { Retained::retain(ns_window) }.expect("NSWindow pointer");
            // No open and close animation: the window must appear at once.
            ns_window.setAnimationBehavior(NSWindowAnimationBehavior::None);
            MAIN_WINDOW.with(|cell| {
                let _ = cell.set(ns_window);
            });
            if !background {
                show(mtm);
            }

            let menu = Menu::with_items(
                app,
                &[
                    &MenuItem::with_id(app, "show", "Show up-me-amp", true, None::<&str>)?,
                    &MenuItem::with_id(app, "quit", "Quit up-me-amp", true, None::<&str>)?,
                ],
            )?;
            let tray = TrayIconBuilder::with_id("menu")
                .icon(Image::from_bytes(include_bytes!("../icons/icon.png"))?)
                .icon_as_template(true)
                .tooltip("up-me-amp")
                .menu(&menu)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "show" => show_from_any_thread(app),
                    "quit" => app.exit(0),
                    _ => (),
                })
                .build(app)?;
            app.manage(tray);

            let manager = GlobalHotKeyManager::new()?;
            let hotkey = HotKey::new(Some(Modifiers::SUPER | Modifiers::ALT), Code::KeyU);
            // Another app can own the hotkey. The menu bar item and the Dock still work.
            if let Err(e) = manager.register(hotkey) {
                eprintln!("up-me-amp: cannot register the Cmd+Option+U hotkey: {e}");
            }
            let handle = app.handle().clone();
            let hotkey_id = hotkey.id();
            // The macOS Carbon handler calls this on the main thread, inside the event dispatch.
            GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
                if event.id == hotkey_id && event.state == HotKeyState::Pressed {
                    show_from_any_thread(&handle);
                }
            }));
            app.manage(manager);
            #[cfg(feature = "test-seam")]
            if NO_ACTIVATE.load(Ordering::Relaxed) {
                install_test_show_signal(app.handle().clone());
                eprintln!("up-me-amp: test mode ready");
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                match MainThreadMarker::new() {
                    Some(mtm) => hide(mtm),
                    None => {
                        let _ = window.hide();
                    }
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("cannot start up-me-amp");
    app.run(|app, event| {
        if let RunEvent::Reopen { .. } = event {
            show_from_any_thread(app);
        }
    });
}
