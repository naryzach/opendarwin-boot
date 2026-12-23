//! What keeps Studio's work safe: no sleep during long tasks, no closing by accident, and one window.

use odb_host::{InstanceLock, KeepAwake};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Emitter, Manager, Wry};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the long tasks running now are called on screen.
static TASKS: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// Held during a task whose work would be lost if Studio closed or the computer went to sleep.
pub struct LongTask {
    label: &'static str,
    _awake: KeepAwake,
}

impl LongTask {
    pub fn begin(label: &'static str) -> Self {
        lock(&TASKS).push(label);
        Self { label, _awake: KeepAwake::start(label) }
    }
}

impl Drop for LongTask {
    fn drop(&mut self) {
        let mut tasks = lock(&TASKS);
        if let Some(i) = tasks.iter().position(|label| *label == self.label) {
            tasks.remove(i);
        }
    }
}

pub fn running_tasks() -> Vec<&'static str> {
    lock(&TASKS).clone()
}

/// When the interface was asked to confirm closing. Cleared once it says the question is on screen.
static ASKED: Mutex<Option<Instant>> = Mutex::new(None);

/// Nothing closes during a drive write, which would leave a drive that doesn't boot. For other tasks,
/// the interface asks first.
pub fn on_close_requested(window: &tauri::Window, api: &tauri::CloseRequestApi) {
    if crate::WRITING_TO_DRIVE.load(Ordering::SeqCst) {
        api.prevent_close();
        let _ = window.emit("close-blocked", ());
        return;
    }
    let tasks = running_tasks();
    if tasks.is_empty() {
        return;
    }
    let mut asked = lock(&ASKED);
    // An interface that has stopped working can't ask, and mustn't keep the window open forever
    if asked.is_some_and(|since| since.elapsed() > Duration::from_secs(3)) {
        return;
    }
    api.prevent_close();
    asked.get_or_insert_with(Instant::now);
    let _ = window.emit("close-asked", tasks);
}

#[tauri::command]
pub fn cmd_close_question_shown() {
    *lock(&ASKED) = None;
}

#[tauri::command]
pub fn cmd_close_anyway(app: AppHandle) -> Result<(), String> {
    if crate::WRITING_TO_DRIVE.load(Ordering::SeqCst) {
        return Err("A drive is now being written to. Studio can close once that finishes.".to_string());
    }
    app.exit(0);
    Ok(())
}

/// The standard menu, except that Quit goes through the same check as closing the window. The
/// system's own Quit ends the app at once, even in the middle of a drive write.
#[cfg(target_os = "macos")]
pub fn menu(app: &AppHandle) -> tauri::Result<tauri::menu::Menu<Wry>> {
    let menu = tauri::menu::Menu::default(app)?;
    if let Some(app_menu) = menu.items()?.first().and_then(|item| item.as_submenu()) {
        if let Some(quit) = app_menu.items()?.len().checked_sub(1) {
            app_menu.remove_at(quit)?;
        }
        let quit = tauri::menu::MenuItemBuilder::with_id("quit", "Quit OpenDarwinBoot")
            .accelerator("CmdOrCtrl+Q")
            .build(app)?;
        app_menu.append(&quit)?;
    }
    Ok(menu)
}

#[cfg(target_os = "macos")]
pub fn on_menu_event(app: &AppHandle, event: tauri::menu::MenuEvent) {
    if event.id().as_ref() == "quit" {
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.close();
        }
    }
}

/// Tells a new copy that the one that started it is about to close.
pub const WAIT_FLAG: &str = "--wait-for-exit";

/// Lets only one Studio run at a time, because two would change the same files and drives. A second
/// one brings the first to the front and ends before its own window opens.
pub fn one_window() -> TauriPlugin<Wry> {
    tauri::plugin::Builder::new("one-window")
        .setup(|app, _api| {
            claim(app);
            Ok(())
        })
        .build()
}

fn claim(app: &AppHandle) {
    let workspace = crate::default_workspace_root(app);
    // A second copy creates this file to ask for the window, and the first removes it as the answer.
    // Unlike window messages, this works when only one of them runs as administrator.
    let request = workspace.join("studio.show");
    let replacing = std::env::args().any(|arg| arg == WAIT_FLAG);
    let wait = Duration::from_secs(if replacing { 15 } else { 0 });
    match InstanceLock::acquire(&workspace.join("studio.lock"), wait) {
        Ok(Some(lock)) => {
            // The system releases it when Studio ends
            std::mem::forget(lock);
            let _ = std::fs::remove_file(&request);
            let app = app.clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_millis(400));
                if request.exists() && std::fs::remove_file(&request).is_ok() {
                    if let Some(window) = app.get_webview_window("main") {
                        let _ = window.unminimize();
                        let _ = window.set_focus();
                    }
                }
            });
        }
        Ok(None) => show_first_window(&request),
        // Without a lock, two windows are possible, but that beats not starting at all
        Err(_) => {}
    }
}

fn show_first_window(request: &Path) -> ! {
    message::let_others_take_focus();
    let _ = std::fs::write(request, b"");
    let asked = Instant::now();
    while request.exists() {
        if asked.elapsed() > Duration::from_secs(5) {
            let _ = std::fs::remove_file(request);
            message::show("Studio is already open but isn't responding. Close it, then start it again.");
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    std::process::exit(0)
}

#[cfg(target_os = "windows")]
mod message {
    use std::ffi::c_void;

    const MB_ICONWARNING: u32 = 0x30;
    const ASFW_ANY: u32 = u32::MAX;

    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(owner: *mut c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
        fn AllowSetForegroundWindow(process: u32) -> i32;
    }

    /// Windows only lets the program that the user just started decide which window comes to the front.
    pub fn let_others_take_focus() {
        // SAFETY: only takes a number
        unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    }

    pub fn show(text: &str) {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (text, caption) = (wide(text), wide("OpenDarwinBoot Studio"));
        // SAFETY: both strings end in a zero and outlive the call
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), caption.as_ptr(), MB_ICONWARNING) };
    }
}

#[cfg(not(target_os = "windows"))]
mod message {
    pub fn let_others_take_focus() {}

    pub fn show(text: &str) {
        eprintln!("{text}");
    }
}
