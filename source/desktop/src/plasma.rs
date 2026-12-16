//! Session bus interface shared by the Plasma applet and the management shell.

use crate::{
    contract::{Request, Snapshot},
    managed_request, request_runtime,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use zbus::object_server::SignalEmitter;
use zbus::{Connection, fdo};

pub(crate) const SERVICE: &str = "io.kooraseru.DesktopCompanion";
pub(crate) const PATH: &str = "/io/kooraseru/DesktopCompanion";
pub(crate) const APPLET: &str = "io.kooraseru.DesktopCompanion.Plasma";

pub(crate) struct Plasma(pub(crate) AppHandle);

#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Companion {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub follow_cursor: bool,
}

pub(crate) fn companions(snapshot: &Snapshot) -> Vec<Companion> {
    snapshot
        .companions
        .iter()
        .map(|character| Companion {
            id: character.id.clone(),
            name: character.identity.name.clone(),
            enabled: character.enabled,
            follow_cursor: character.settings.shared.follow_cursor,
        })
        .collect()
}

fn roster(snapshot: Snapshot) -> fdo::Result<String> {
    serde_json::to_string(&companions(&snapshot))
        .map_err(|error| fdo::Error::Failed(error.to_string()))
}

#[zbus::interface(name = "io.kooraseru.DesktopCompanion.Management1")]
impl Plasma {
    async fn list_companions(&self) -> fdo::Result<String> {
        roster(
            managed_request(|| request_runtime(Request::Snapshot))
                .await
                .map_err(fdo::Error::Failed)?,
        )
    }

    async fn set_enabled(&self, id: String, enabled: bool) -> fdo::Result<String> {
        self.update(Request::Update {
            id,
            enabled: Some(enabled),
            settings: None,
            overrides: None,
        })
        .await
    }

    async fn set_follow_cursor(&self, id: String, follow: bool) -> fdo::Result<String> {
        self.update(Request::SetFollowCursor { id, follow }).await
    }

    async fn reset_position(&self, id: String) -> fdo::Result<String> {
        self.update(Request::ResetPosition { id }).await
    }

    async fn open_editor(&self, destination: String, id: String) -> fdo::Result<()> {
        let route = match destination.as_str() {
            "home" => None,
            "setup" => Some(String::from("setup")),
            "character" => {
                let snapshot = managed_request(|| request_runtime(Request::Snapshot))
                    .await
                    .map_err(fdo::Error::Failed)?;
                if !snapshot
                    .companions
                    .iter()
                    .any(|character| character.id == id)
                {
                    return Err(fdo::Error::Failed("Companion no longer exists".into()));
                }
                Some(format!("character:{id}"))
            }
            _ => return Err(fdo::Error::InvalidArgs("Unknown editor destination".into())),
        };
        let app = self.0.clone();
        let (done, result) = tokio::sync::oneshot::channel();
        self.0
            .run_on_main_thread(move || {
                let opened = match route {
                    Some(route) => crate::open_destination(&app, route),
                    None => crate::open_management(&app),
                };
                let _ = done.send(opened);
            })
            .map_err(|error| fdo::Error::Failed(error.to_string()))?;
        result
            .await
            .map_err(|error| fdo::Error::Failed(error.to_string()))?
            .map_err(|error| fdo::Error::Failed(error.to_string()))
    }

    fn quit(&self) {
        crate::quit(&self.0);
    }

    #[zbus(signal)]
    pub(crate) async fn roster_changed(signal: &SignalEmitter<'_>) -> zbus::Result<()>;
}

impl Plasma {
    async fn update(&self, request: Request) -> fdo::Result<String> {
        roster(
            apply_tray_change(&self.0, request)
                .await
                .map_err(fdo::Error::Failed)?,
        )
    }
}

pub(crate) async fn publish_change(app: &AppHandle) {
    if let Some(connection) = app.try_state::<Connection>()
        && let Ok(signal) = SignalEmitter::new(&*connection, PATH)
    {
        let _ = Plasma::roster_changed(&signal).await;
    }
}

pub(crate) async fn apply_tray_change(
    app: &AppHandle,
    request: Request,
) -> Result<Snapshot, String> {
    let snapshot = managed_request(move || request_runtime(request)).await?;
    publish_change(app).await;
    let _ = app.emit_to(crate::MANAGEMENT_WINDOW, "management-refresh", ());
    Ok(snapshot)
}
