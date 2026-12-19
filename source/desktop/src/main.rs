#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
#[path = "../../../hosts/linux/runtime/appearance.rs"]
mod appearance;
#[path = "../../api/management/mod.rs"]
mod contract;

use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    sync::Mutex,
};

use contract::{REQUEST_ARGUMENT, Request, Snapshot};
#[cfg(target_os = "linux")]
use contract::WanderArea;
use tauri::{AppHandle, Manager, RunEvent, WebviewWindowBuilder, WindowEvent};
#[cfg(not(target_os = "linux"))]
use tauri::{
    image::Image,
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
};

const MANAGEMENT_WINDOW: &str = "management";

struct Lifecycle {
    selecting: bool,
    screenshot_paused: bool,
    quitting: bool,
}

static LIFECYCLE: Mutex<Lifecycle> = Mutex::new(Lifecycle {
    selecting: false,
    screenshot_paused: false,
    quitting: false,
});

#[cfg(target_os = "linux")]
static PAUSE_PROCESSES: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn request_runtime(request: Request) -> Result<Snapshot, String> {
    let path = if let Some(configured) = std::env::var_os("DESKTOP_COMPANION_RUNTIME") {
        PathBuf::from(configured)
    } else {
        std::env::current_exe()
            .map_err(|error| error.to_string())?
            .with_file_name(format!("desktop-companion{}", std::env::consts::EXE_SUFFIX))
    };
    if !path.is_absolute() {
        return Err("The companion runtime path must be absolute".into());
    }

    let payload = serde_json::to_vec(&request).map_err(|error| error.to_string())?;
    let mut command = Command::new(path);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        // Finish an in-flight request before the terminal shutdown acquires the lifecycle lock.
        command
            .env("DESKTOP_COMPANION_MANAGE_RENDERER", "1")
            .env(
                "DESKTOP_COMPANION_OWNER_PID",
                std::process::id().to_string(),
            )
            .process_group(0);
    }
    let mut runtime = command
        .arg(REQUEST_ARGUMENT)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not start the companion runtime: {error}"))?;
    let written = runtime
        .stdin
        .take()
        .expect("piped runtime stdin")
        .write_all(&payload);
    let output = runtime
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr);
        return Err(if message.trim().is_empty() {
            format!("Companion runtime exited with {}", output.status)
        } else {
            message.trim().into()
        });
    }
    written.map_err(|error| error.to_string())?;
    let snapshot: Snapshot = serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("Invalid companion runtime response: {error}"))?;
    #[cfg(target_os = "linux")]
    if let Ok(mut processes) = PAUSE_PROCESSES.lock() {
        *processes = snapshot.pause_processes.clone();
    }
    #[cfg(target_os = "linux")]
    linux_integration::remember_companions(&snapshot);
    Ok(snapshot)
}

#[tauri::command]
async fn management_request(app: AppHandle, request: Request) -> Result<Snapshot, String> {
    let changed = !matches!(request, Request::Snapshot);
    let snapshot = managed_request(move || request_runtime(request)).await?;
    #[cfg(target_os = "linux")]
    if changed {
        plasma::publish_change(&app).await;
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (app, changed);
    Ok(snapshot)
}

async fn managed_request<T: Send + 'static>(
    request: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let lifecycle = LIFECYCLE.lock().map_err(|error| error.to_string())?;
        if lifecycle.quitting || lifecycle.selecting || lifecycle.screenshot_paused {
            return Err("The desktop interface is busy".into());
        }
        request()
    })
    .await
    .map_err(|error| error.to_string())?
}

#[derive(Default)]
struct EditorDestination(Mutex<Option<String>>);

#[tauri::command]
fn management_destination(destination: tauri::State<'_, EditorDestination>) -> Option<String> {
    destination.0.lock().ok()?.take()
}

#[cfg(target_os = "linux")]
fn open_destination(app: &AppHandle, destination: String) -> tauri::Result<()> {
    use tauri::Emitter;

    if let Ok(mut pending) = app.state::<EditorDestination>().0.lock() {
        *pending = Some(destination);
    }
    open_management(app)?;
    app.emit_to(MANAGEMENT_WINDOW, "management-destination", ())
}

#[tauri::command]
fn management_palette() -> serde_json::Value {
    #[cfg(target_os = "linux")]
    return serde_json::json!(appearance::read());
    #[cfg(not(target_os = "linux"))]
    serde_json::Value::Null
}

fn open_management(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(MANAGEMENT_WINDOW) {
        window.show()?;
        window.unminimize()?;
        return window.set_focus();
    }

    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == MANAGEMENT_WINDOW)
        .expect("management window in Tauri configuration");
    WebviewWindowBuilder::from_config(app, config)?.build()?;
    Ok(())
}

fn open_or_report(app: &AppHandle) {
    if let Err(error) = open_management(app) {
        eprintln!("Opening the Desktop Companion window failed: {error}");
    }
}

fn quit(app: &AppHandle) {
    quit_with_code(app, 0);
}

fn quit_with_code(app: &AppHandle, exit_code: i32) {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let Ok(mut lifecycle) = LIFECYCLE.lock() else {
            eprintln!("Companion shutdown could not acquire the lifecycle lock");
            return;
        };
        if lifecycle.quitting {
            return;
        }
        lifecycle.quitting = true;
        #[cfg(target_os = "linux")]
        if let Err(error) = request_runtime(Request::Shutdown) {
            eprintln!("Stopping the companion renderer failed: {error}");
            lifecycle.quitting = false;
            return;
        }
        drop(lifecycle);
        app.exit(exit_code);
    });
}

fn hide_management(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MANAGEMENT_WINDOW) {
        let _ = window.hide();
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn pause_processes() -> Vec<String> {
    PAUSE_PROCESSES
        .lock()
        .map(|list| list.clone())
        .unwrap_or_default()
}

#[cfg(target_os = "linux")]
pub(crate) fn set_screenshot_paused(paused: bool) {
    let Ok(mut lifecycle) = LIFECYCLE.lock() else {
        return;
    };
    if lifecycle.quitting || lifecycle.screenshot_paused == paused {
        return;
    }
    if paused {
        if !lifecycle.selecting
            && let Err(error) = request_runtime(Request::SetPaused { paused: true })
        {
            eprintln!("Pausing companion renderers for screenshot failed: {error}");
            return;
        }
        lifecycle.screenshot_paused = true;
    } else {
        lifecycle.screenshot_paused = false;
        if !lifecycle.selecting
            && let Err(error) = request_runtime(Request::SetPaused { paused: false })
        {
            eprintln!("Restoring companion renderers after screenshot failed: {error}");
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn install_tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Desktop Companion", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let hide = MenuItem::with_id(app, "hide", "Hide Window", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &hide, &quit_item])?;
    TrayIconBuilder::new()
        .icon(Image::from_bytes(include_bytes!("../icons/icon.png"))?)
        .tooltip("Desktop Companion")
        .menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => open_or_report(app),
            "hide" => hide_management(app),
            "quit" => quit(app),
            _ => {}
        })
        .build(app)?;
    Ok(())
}

#[cfg(target_os = "linux")]
mod linux_integration;

#[cfg(target_os = "linux")]
mod plasma;

#[tauri::command]
async fn pick_wander_area(
    window: tauri::WebviewWindow,
) -> Result<Option<contract::WanderArea>, String> {
    #[cfg(target_os = "linux")]
    {
        window.hide().map_err(|error| error.to_string())?;
        let selection = select_wander_area().await;
        window.show().map_err(|error| error.to_string())?;
        let _ = window.set_focus();
        selection
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = window;
        Err("Desktop area selection is currently available on Linux".into())
    }
}

#[cfg(target_os = "linux")]
async fn select_wander_area() -> Result<Option<contract::WanderArea>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        {
            let mut lifecycle = LIFECYCLE.lock().map_err(|error| error.to_string())?;
            if lifecycle.quitting || lifecycle.selecting {
                return Err("The desktop interface is busy".into());
            }
            request_runtime(Request::SetPaused { paused: true })?;
            lifecycle.selecting = true;
        }
        let selection = area_picker::pick();
        let mut lifecycle = LIFECYCLE.lock().map_err(|error| error.to_string())?;
        lifecycle.selecting = false;
        if !lifecycle.quitting && !lifecycle.screenshot_paused {
            request_runtime(Request::SetPaused { paused: false })?;
        }
        selection
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(target_os = "linux")]
#[path = "../../../hosts/linux/runtime/area_picker.rs"]
mod area_picker;

fn main() {
    tauri::Builder::default()
        .manage(EditorDestination::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            open_or_report(app);
        }))
        .invoke_handler(tauri::generate_handler![
            management_request,
            management_palette,
            management_destination,
            pick_wander_area
        ])
        .on_window_event(|window, event| {
            if window.label() == MANAGEMENT_WINDOW
                && let WindowEvent::CloseRequested { api, .. } = event
            {
                api.prevent_close();
                #[cfg(target_os = "linux")]
                if linux_integration::tray_available() {
                    hide_management(window.app_handle());
                } else {
                    quit(window.app_handle());
                }
                #[cfg(not(target_os = "linux"))]
                quit(window.app_handle());
            }
        })
        .setup(|app| {
            #[cfg(target_os = "linux")]
            {
                let initialized = request_runtime(Request::SetPaused { paused: false })
                    .is_ok_and(|snapshot| snapshot.language.is_some());
                linux_integration::watch_signals(app.handle().clone())?;
                linux_integration::watch_pause_processes();
                linux_integration::install_tray(app.handle().clone(), !initialized);
            }
            #[cfg(not(target_os = "linux"))]
            {
                open_management(app.handle())?;
                if let Err(error) = install_tray(app.handle()) {
                    eprintln!("Creating the Desktop Companion tray icon failed: {error}");
                }
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("building the Desktop Companion management app")
        .run(|_app, event| match event {
            RunEvent::ExitRequested {
                code: None, api, ..
            } => {
                api.prevent_exit();
                quit(_app);
            }
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => open_or_report(_app),
            _ => {}
        });
}
