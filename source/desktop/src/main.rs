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
use tauri::{
    AppHandle, Manager, RunEvent, WebviewWindowBuilder, WindowEvent,
    image::Image,
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
};

const MANAGEMENT_WINDOW: &str = "management";

struct Lifecycle {
    selecting: bool,
    quitting: bool,
}

static LIFECYCLE: Mutex<Lifecycle> = Mutex::new(Lifecycle {
    selecting: false,
    quitting: false,
});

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
    command.env("DESKTOP_COMPANION_MANAGE_RENDERER", "1");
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
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("Invalid companion runtime response: {error}"))
}

#[tauri::command]
async fn management_request(request: Request) -> Result<Snapshot, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let lifecycle = LIFECYCLE.lock().map_err(|error| error.to_string())?;
        if lifecycle.quitting || lifecycle.selecting {
            return Err("The desktop interface is busy".into());
        }
        request_runtime(request)
    })
    .await
    .map_err(|error| error.to_string())?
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
        app.exit(0);
    });
}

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
            "hide" => {
                if let Some(window) = app.get_webview_window(MANAGEMENT_WINDOW) {
                    let _ = window.hide();
                }
            }
            "quit" => quit(app),
            _ => {}
        })
        .build(app)?;
    Ok(())
}

#[tauri::command]
async fn pick_wander_area(
    window: tauri::WebviewWindow,
) -> Result<Option<contract::WanderArea>, String> {
    #[cfg(target_os = "linux")]
    {
        window.hide().map_err(|error| error.to_string())?;
        let selection = tauri::async_runtime::spawn_blocking(|| {
            {
                let mut lifecycle = LIFECYCLE.lock().map_err(|error| error.to_string())?;
                if lifecycle.quitting || lifecycle.selecting {
                    return Err("The desktop interface is busy".into());
                }
                request_runtime(Request::Shutdown)?;
                lifecycle.selecting = true;
            }
            let selection = area_picker::pick();
            let mut lifecycle = LIFECYCLE.lock().map_err(|error| error.to_string())?;
            lifecycle.selecting = false;
            if !lifecycle.quitting {
                request_runtime(Request::Snapshot)?;
            }
            selection
        })
        .await;
        window.show().map_err(|error| error.to_string())?;
        let _ = window.set_focus();
        selection.map_err(|error| error.to_string())?
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = window;
        Err("Desktop area selection is currently available on Linux".into())
    }
}

#[cfg(target_os = "linux")]
mod area_picker;

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            open_or_report(app);
        }))
        .invoke_handler(tauri::generate_handler![
            management_request,
            management_palette,
            pick_wander_area
        ])
        .on_window_event(|window, event| {
            if window.label() == MANAGEMENT_WINDOW
                && let WindowEvent::CloseRequested { api, .. } = event
            {
                api.prevent_close();
                quit(window.app_handle());
            }
        })
        .setup(|app| {
            open_management(app.handle())?;
            if let Err(error) = install_tray(app.handle()) {
                eprintln!("Creating the Desktop Companion tray icon failed: {error}");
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
