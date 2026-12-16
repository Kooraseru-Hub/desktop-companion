//! Linux management-shell integration for session tray and terminal shutdown.

use crate::{
    contract::{Request, Snapshot},
    plasma::{self, Companion},
};
use ksni::{
    Icon, MenuItem, Tray, TrayMethods,
    menu::{CheckmarkItem, StandardItem, SubMenu},
};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Manager, image::Image};
use tokio::signal::unix::{SignalKind, signal};

pub(crate) fn watch_signals(app: AppHandle) -> std::io::Result<()> {
    // Registration happens before the window opens so Ctrl+C, terminal close, or SIGTERM
    // all use the same cleanup path as the window's close button, even during startup.
    let (mut interrupt, mut terminate, mut hangup) = tauri::async_runtime::block_on(async {
        Ok::<_, std::io::Error>((
            signal(SignalKind::interrupt())?,
            signal(SignalKind::terminate())?,
            signal(SignalKind::hangup())?,
        ))
    })?;
    tauri::async_runtime::spawn(async move {
        loop {
            let code = tokio::select! {
                Some(()) = interrupt.recv() => 130,
                Some(()) = terminate.recv() => 143,
                Some(()) = hangup.recv() => 129,
                else => break,
            };
            super::quit_with_code(&app, code);
        }
    });
    Ok(())
}

fn any_process_active(targets: &[String]) -> bool {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str() else {
            continue;
        };
        if !pid.bytes().all(|byte| byte.is_ascii_digit()) {
            continue;
        }
        let path = entry.path();
        if let Ok(comm) = std::fs::read_to_string(path.join("comm")) {
            let comm = comm.trim();
            if targets
                .iter()
                .any(|target| target.eq_ignore_ascii_case(comm))
            {
                return true;
            }
        }
        if let Ok(cmdline) = std::fs::read(path.join("cmdline"))
            && let Some(first) = cmdline.split(|&byte| byte == 0).next()
            && !first.is_empty()
            && let Some(base) = std::path::Path::new(&String::from_utf8_lossy(first).into_owned())
                .file_name()
                .and_then(|value| value.to_str())
            && targets
                .iter()
                .any(|target| target.eq_ignore_ascii_case(base))
        {
            return true;
        }
    }
    false
}

pub(crate) fn watch_pause_processes() {
    std::thread::Builder::new()
        .name("pause-process-watcher".into())
        .spawn(|| {
            loop {
                let targets = super::pause_processes();
                let active = !targets.is_empty() && any_process_active(&targets);
                super::set_screenshot_paused(active);
                std::thread::sleep(std::time::Duration::from_millis(if targets.is_empty() {
                    500
                } else {
                    200
                }));
            }
        })
        .ok();
}

static COMPANIONS: Mutex<Vec<Companion>> = Mutex::new(Vec::new());

pub(crate) fn remember_companions(snapshot: &Snapshot) {
    if let Ok(mut cached) = COMPANIONS.lock() {
        *cached = plasma::companions(snapshot);
    }
}

fn cached_companions() -> Vec<Companion> {
    COMPANIONS
        .lock()
        .map(|cached| cached.clone())
        .unwrap_or_default()
}

fn toggle(
    label: &str,
    checked: bool,
    request: impl Fn() -> Request + Send + 'static,
) -> MenuItem<ManagementTray> {
    CheckmarkItem {
        label: label.into(),
        checked,
        activate: Box::new(move |tray: &mut ManagementTray| {
            submit_tray_request(&tray.app, request());
        }),
        ..Default::default()
    }
    .into()
}

fn submit_tray_request(app: &AppHandle, request: Request) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = plasma::apply_tray_change(&app, request).await {
            eprintln!("Changing Desktop Companion from the tray failed: {error}");
        }
    });
}

struct ManagementTray {
    app: AppHandle,
    icon: Icon,
    companions: Vec<Companion>,
}

impl Tray for ManagementTray {
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        self.app.config().identifier.clone()
    }

    fn title(&self) -> String {
        "Desktop Companion".into()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        vec![self.icon.clone()]
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut menu: Vec<_> = self
            .companions
            .iter()
            .map(|character| {
                let enabled_id = character.id.clone();
                let cursor_id = character.id.clone();
                let reset_id = character.id.clone();
                let enabled = character.enabled;
                let follow_cursor = character.follow_cursor;
                SubMenu {
                    label: character.name.replace('_', "__"),
                    submenu: vec![
                        toggle("Enabled", enabled, move || Request::Update {
                            id: enabled_id.clone(),
                            enabled: Some(!enabled),
                            settings: None,
                            overrides: None,
                        }),
                        toggle("Look toward cursor", follow_cursor, move || {
                            Request::SetFollowCursor {
                                id: cursor_id.clone(),
                                follow: !follow_cursor,
                            }
                        }),
                        StandardItem {
                            label: "Reset position".into(),
                            enabled,
                            activate: Box::new(move |tray: &mut Self| {
                                submit_tray_request(
                                    &tray.app,
                                    Request::ResetPosition {
                                        id: reset_id.clone(),
                                    },
                                );
                            }),
                            ..Default::default()
                        }
                        .into(),
                    ],
                    ..Default::default()
                }
                .into()
            })
            .collect();
        if !menu.is_empty() {
            menu.push(MenuItem::Separator);
        }
        menu.extend(
            [
                ("Open Desktop Companion", "home"),
                ("Add companion…", "setup"),
                ("Quit", "quit"),
            ]
            .into_iter()
            .map(|(label, destination)| {
                StandardItem {
                    label: label.into(),
                    activate: Box::new(move |tray: &mut Self| {
                        let app = tray.app.clone();
                        if let Err(error) = tray.app.run_on_main_thread(move || match destination {
                            "home" => super::open_or_report(&app),
                            "quit" => super::quit(&app),
                            _ => {
                                if let Err(error) =
                                    super::open_destination(&app, destination.into())
                                {
                                    eprintln!("Opening the companion editor failed: {error}");
                                }
                            }
                        }) {
                            eprintln!("Handling the Desktop Companion tray action failed: {error}");
                        }
                    }),
                    ..Default::default()
                }
                .into()
            }),
        );
        menu
    }
}

static TRAY_AVAILABLE: AtomicBool = AtomicBool::new(false);

pub(crate) fn tray_available() -> bool {
    TRAY_AVAILABLE.load(Ordering::Relaxed)
}

pub(crate) fn install_tray(app: AppHandle, first_run: bool) {
    tauri::async_runtime::spawn(async move {
        if let Err(error) = watch_tray(&app, first_run).await {
            TRAY_AVAILABLE.store(false, Ordering::Relaxed);
            eprintln!("Connecting to the desktop tray failed: {error}");
            show_editor(&app);
        }
    });
}

fn show_editor(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || super::open_or_report(&handle));
}

async fn watch_tray(app: &AppHandle, mut first_run: bool) -> zbus::Result<()> {
    use crate::plasma::{APPLET, PATH, Plasma, SERVICE};

    let connection = zbus::connection::Builder::session()?
        .serve_at(PATH, Plasma(app.clone()))?
        .name(SERVICE)?
        .build()
        .await?;
    app.manage(connection.clone());
    let bus = zbus::fdo::DBusProxy::new(&connection).await?;
    let applet = zbus::names::BusName::try_from(APPLET)?;
    let mut fallback = None;
    let mut reachable = true;
    let mut displayed = Vec::new();
    loop {
        let native = bus.name_has_owner(applet.clone()).await.unwrap_or(false);
        let mut host = false;
        if native {
            if let Some(tray) = fallback.take() {
                let tray: ksni::Handle<ManagementTray> = tray;
                tray.shutdown().await;
            }
        } else {
            if let Ok(watcher) = zbus::proxy::Builder::<zbus::Proxy<'_>>::new(&connection)
                .destination("org.kde.StatusNotifierWatcher")?
                .path("/StatusNotifierWatcher")?
                .interface("org.kde.StatusNotifierWatcher")?
                .cache_properties(zbus::proxy::CacheProperties::No)
                .build()
                .await
            {
                host = watcher
                    .get_property("IsStatusNotifierHostRegistered")
                    .await
                    .unwrap_or(false);
            }
            if host && fallback.is_none() {
                displayed = cached_companions();
                match register_tray(app.clone(), displayed.clone()).await {
                    Ok(tray) => fallback = Some(tray),
                    Err(error) => {
                        eprintln!("Creating the Desktop Companion tray icon failed: {error}")
                    }
                }
            }
        }
        if let Some(tray) = &fallback {
            let companions = cached_companions();
            if displayed != companions {
                displayed = companions.clone();
                tray.update(move |tray| tray.companions = companions).await;
            }
        }
        let available = native || (host && fallback.is_some());
        TRAY_AVAILABLE.store(available, Ordering::Relaxed);
        if (reachable && !available) || (first_run && !native) {
            show_editor(app);
        }
        first_run = false;
        reachable = available;
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
}

async fn register_tray(
    app: AppHandle,
    companions: Vec<Companion>,
) -> Result<ksni::Handle<ManagementTray>, Box<dyn std::error::Error>> {
    let image = Image::from_bytes(include_bytes!("../icons/icon.png"))?;
    let mut pixels = image.rgba().to_vec();
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.rotate_right(1); // StatusNotifierItem uses network-order ARGB.
    }
    let tray = ManagementTray {
        app,
        companions,
        icon: Icon {
            width: image.width() as i32,
            height: image.height() as i32,
            data: pixels,
        },
    };
    Ok(tray.assume_sni_available(true).spawn().await?)
}
