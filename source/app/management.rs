//! App-wide setup and provider-backed character configuration, independent of native windows.

use super::{content::providers, preferences::Store};
use crate::management::{
    BUNDLED_IDLE, BUNDLED_WALK, Character, CharacterSettings, DanceCommand, DancePlayback,
    DragHitArea, Language, Overrides, Playlist, Request, SharedSettings, Snapshot,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{io::Read, path::Path};

const STATE: &str = "management.configuration";
pub(crate) const RENDERER_STATUS: &str = "management.renderer_status";
pub(crate) const FOOT_PLANT_STATUS: &str = "management.foot_plant_status";
pub(crate) const OVERLAY_PAUSED: &str = "management.overlay_paused";
pub(crate) const DANCE_PLAYBACK: &str = "management.dance_playback";

fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn handle_dance_control(store: &Store, request: &Request) -> Result<Option<DancePlayback>> {
    let mut current = store.get::<DancePlayback>(DANCE_PLAYBACK)?;
    let Request::DanceControl {
        character_id,
        command,
    } = request
    else {
        return Ok(current);
    };

    let now = now_unix_ms();
    match command {
        DanceCommand::Play { clip } => {
            let clip_path = Path::new(clip);
            let duration_seconds = super::content::motions::duration_seconds(clip_path)
                .unwrap_or_else(|| {
                    providers::motion_asset(clip_path, store)
                        .map_or(10.0, |c| c.duration)
                }) as f64;
            let has_audio = super::content::motions::audio_path(clip_path).is_some();
            let volume = current.as_ref().map_or(0.8, |c| c.volume);
            current = Some(DancePlayback {
                character_id: character_id.clone(),
                clip: clip.clone(),
                playing: true,
                position_seconds: 0.0,
                duration_seconds,
                volume,
                has_audio,
                updated_unix_ms: now,
            });
        }
        DanceCommand::Pause => {
            if let Some(state) = &mut current
                && state.playing
            {
                let elapsed = (now.saturating_sub(state.updated_unix_ms)) as f64 / 1000.0;
                state.position_seconds = (state.position_seconds + elapsed).min(state.duration_seconds);
                state.playing = false;
                state.updated_unix_ms = now;
            }
        }
        DanceCommand::Resume => {
            if let Some(state) = &mut current
                && !state.playing
            {
                state.playing = true;
                state.updated_unix_ms = now;
            }
        }
        DanceCommand::Stop => {
            current = None;
        }
        DanceCommand::Seek { seconds } => {
            if let Some(state) = &mut current {
                state.position_seconds = seconds.clamp(0.0, state.duration_seconds);
                state.updated_unix_ms = now;
            }
        }
        DanceCommand::SetVolume { volume } => {
            if let Some(state) = &mut current {
                state.volume = volume.clamp(0.0, 1.0);
            }
        }
        DanceCommand::PairAudio { clip, audio_path } => {
            super::content::motions::set_audio(
                Path::new(clip),
                audio_path.as_deref().map(Path::new),
            )?;
            if let Some(state) = &mut current
                && state.clip == *clip
            {
                state.has_audio = audio_path.is_some();
                state.updated_unix_ms = now;
            }
        }
    }
    store.set(DANCE_PLAYBACK, &current)?;
    Ok(current)
}

#[cfg(target_os = "linux")]
pub(crate) fn active_character(
    store: &Store,
    id: &str,
) -> Result<(Option<Character>, DragHitArea)> {
    let state = configuration(store)?;
    let active = state
        .companions
        .into_iter()
        .find(|character| character.enabled && character.id == id);
    Ok((active, state.drag_hit_area))
}

#[cfg(target_os = "linux")]
pub(crate) fn enabled_slot(store: &Store, id: &str) -> Result<Option<f32>> {
    let state = configuration(store)?;
    let enabled: Vec<_> = state
        .companions
        .iter()
        .filter(|character| character.enabled)
        .collect();
    if enabled.len() < 2 {
        return Ok(None);
    }
    Ok(enabled
        .iter()
        .position(|character| character.id == id)
        .map(|index| (index + 1) as f32 / (enabled.len() + 1) as f32))
}

pub(crate) fn character_key(key: &str, id: &str) -> String {
    format!("{key}.{id}")
}

fn renderer_status(store: &Store, characters: &[Character]) -> Result<Option<String>> {
    let mut first = None;
    for character in characters.iter().filter(|character| character.enabled) {
        if let Some(status) = store.get::<String>(&character_key(RENDERER_STATUS, &character.id))? {
            if status.starts_with("Could not") || status.contains(" · Skipped animation") {
                return Ok(Some(status));
            }
            first.get_or_insert(status);
        }
    }
    Ok(first)
}

fn foot_plant_statuses(
    store: &Store,
    characters: &[Character],
) -> Result<Vec<crate::management::FootPlantStatus>> {
    let mut statuses = Vec::new();
    for character in characters.iter().filter(|character| character.enabled) {
        if let Some(status) = store.get(&character_key(FOOT_PLANT_STATUS, &character.id))? {
            statuses.push(status);
        }
    }
    Ok(statuses)
}

#[derive(Default, Deserialize, Serialize)]
struct Configuration {
    language: Option<Language>,
    #[serde(default)]
    drag_hit_area: DragHitArea,
    next_id: u64,
    companions: Vec<Character>,
    #[serde(default)]
    defaults: SharedSettings,
    #[serde(default)]
    pause_processes: Vec<String>,
    #[serde(default)]
    shared_foot_ik: bool,
}

fn default_settings() -> CharacterSettings {
    CharacterSettings {
        shared: SharedSettings::default(),
        size: 100,
        idle_clip: None,
        walk_clip: None,
        reaction_clip: None,
        gesture_clip: None,
        dance_clip: None,
        wander_area: None,
        roaming_width: 1920,
        roaming_height: 1080,
        debug_ik: false,
        debug_skeleton: false,
        debug_gaze: false,
    }
}

impl Configuration {
    fn motion_names(&self) -> std::collections::BTreeMap<String, String> {
        std::iter::once(&self.defaults)
            .chain(
                self.companions
                    .iter()
                    .map(|character| &character.settings.shared),
            )
            .flat_map(|settings| {
                [
                    &settings.idle_playlist,
                    &settings.walk_playlist,
                    &settings.reaction_playlist,
                    &settings.gesture_playlist,
                    &settings.dance_playlist,
                ]
            })
            .flat_map(|playlist| &playlist.clips)
            .filter_map(|path| {
                super::content::motions::display_name(Path::new(path))
                    .map(|name| (path.clone(), name))
            })
            .collect()
    }

    fn resolve(&mut self) {
        let migrate_foot_ik = !self.shared_foot_ik;
        self.shared_foot_ik = true;
        restore_bundled(&mut self.defaults.idle_playlist, BUNDLED_IDLE);
        restore_bundled(&mut self.defaults.walk_playlist, BUNDLED_WALK);
        for character in &mut self.companions {
            let settings = &mut character.settings;
            let legacy_playlist = |path: Option<String>| {
                path.map(|path| Playlist {
                    clips: vec![path],
                    ..Playlist::default()
                })
            };
            let overrides = character.overrides.get_or_insert_with(|| Overrides {
                behavior_profile: Some(settings.shared.behavior_profile),
                behavior: Some(settings.shared.behavior),
                roaming_speed: Some(settings.shared.roaming_speed),
                follow_cursor: Some(settings.shared.follow_cursor),
                look_transition: Some(settings.shared.look_transition),
                lighting_technology: None,
                wander_mode: None,
                foot_ik: None,
                drag_gravity: None,
                dance_lock_x: None,
                dance_lock_y: None,
                dance_lock_z: None,
                hover_behavior: None,
                idle_playlist: legacy_playlist(settings.idle_clip.take()),
                walk_playlist: legacy_playlist(settings.walk_clip.take()),
                reaction_playlist: legacy_playlist(settings.reaction_clip.take()),
                gesture_playlist: legacy_playlist(settings.gesture_clip.take()),
                dance_playlist: legacy_playlist(settings.dance_clip.take()),
            });
            // The previous per-character default was off. Carry forward opt-ins.
            if migrate_foot_ik && settings.shared.foot_ik && overrides.foot_ik.is_none() {
                overrides.foot_ik = Some(true);
            }
            if let Some(idle) = &mut overrides.idle_playlist {
                restore_bundled(idle, BUNDLED_IDLE);
            }
            if let Some(walk) = &mut overrides.walk_playlist {
                restore_bundled(walk, BUNDLED_WALK);
            }
            settings.shared = overrides.resolve(&self.defaults);
        }
    }
}

fn restore_bundled(playlist: &mut Playlist, id: &str) {
    if playlist.clips.is_empty() {
        *playlist = Playlist::bundled(id);
    }
}

fn configuration(store: &Store) -> Result<Configuration> {
    let mut state = store.get::<Configuration>(STATE)?.unwrap_or_default();
    state.resolve();
    Ok(state)
}

fn validate_shared(next: &SharedSettings, previous: &SharedSettings, store: &Store) -> Result<()> {
    ensure!(
        (1..=2000).contains(&next.roaming_speed)
            && (0.2..=3.0).contains(&next.look_transition)
            && next.drag_gravity.is_finite()
            && (0.0..=3.0).contains(&next.drag_gravity),
        "Behavior settings are outside the supported range"
    );
    ensure!(
        !next.idle_playlist.clips.is_empty() && !next.walk_playlist.clips.is_empty(),
        "Idle and Movement each need at least one animation"
    );
    for (new, old, bundled) in [
        (
            &next.idle_playlist,
            &previous.idle_playlist,
            Some(BUNDLED_IDLE),
        ),
        (
            &next.walk_playlist,
            &previous.walk_playlist,
            Some(BUNDLED_WALK),
        ),
        (&next.reaction_playlist, &previous.reaction_playlist, None),
        (&next.gesture_playlist, &previous.gesture_playlist, None),
        (&next.dance_playlist, &previous.dance_playlist, None),
    ] {
        ensure!(
            (new.weights.is_empty() || new.weights.len() == new.clips.len())
                && new.weights.iter().all(|weight| (1..=100).contains(weight)),
            "Each animation weight must be between 1 and 100"
        );
        for path in &new.clips {
            if bundled != Some(path.as_str()) && !old.clips.contains(path) {
                providers::motion_asset(Path::new(path), store)?;
            }
        }
    }
    Ok(())
}

fn validate_settings(settings: &CharacterSettings) -> Result<()> {
    ensure!(
        (25..=200).contains(&settings.size)
            && (160..=8192).contains(&settings.roaming_width)
            && (180..=8192).contains(&settings.roaming_height),
        "Character settings are outside the supported range"
    );
    if let Some(area) = settings.wander_area {
        ensure!(
            (160..=8192).contains(&area.width) && (180..=8192).contains(&area.height),
            "Choose an area at least 160 × 180 logical pixels"
        );
    }
    Ok(())
}

pub(crate) fn run() -> Result<()> {
    let mut input = Vec::new();
    std::io::stdin()
        .take(64 * 1024 + 1)
        .read_to_end(&mut input)?;
    ensure!(
        input.len() <= 64 * 1024,
        "Management request exceeds its size limit"
    );
    let request = serde_json::from_slice::<Request>(&input)?;
    let animation_directory = super::content::motions::root()
        .ok()
        .filter(|path| path.is_dir())
        .map(|path| path.to_string_lossy().into_owned());
    #[cfg(target_os = "linux")]
    if matches!(&request, Request::Shutdown) {
        let _ = Store::user().and_then(|store| store.set(OVERLAY_PAUSED, &false));
        crate::hosts::implementation::stop_managed()?;
        let store = Store::user()?;
        let state = configuration(&store)?;
        let snapshot = Snapshot {
            renderer_status: renderer_status(&store, &state.companions)?,
            foot_plant_statuses: foot_plant_statuses(&store, &state.companions)?,
            runtime_version: env!("CARGO_PKG_VERSION").into(),
            language: state.language,
            drag_hit_area: state.drag_hit_area,
            providers: providers::file_catalog(&store, providers::Kind::Model)?,
            motion_providers: providers::file_catalog(&store, providers::Kind::Motion)?,
            built_in_plugins: providers::built_in_catalog(&store)?,
            animation_directory,
            motion_names: state.motion_names(),
            companions: state.companions,
            defaults: state.defaults,
            pause_processes: state.pause_processes,
            dance: store.get::<DancePlayback>(DANCE_PLAYBACK)?,
        };
        println!("{}", serde_json::to_string(&snapshot)?);
        return Ok(());
    }
    let mut store = Store::user()?;
    let providers = providers::file_catalog(&store, providers::Kind::Model)?;
    let motion_providers = providers::file_catalog(&store, providers::Kind::Motion)?;
    if let Request::SetDefaults { defaults } = &request {
        validate_shared(defaults, &configuration(&store)?.defaults, &store)?;
    }
    if let Request::Update {
        id,
        settings,
        overrides,
        ..
    } = &request
    {
        let current = configuration(&store)?;
        let previous = current
            .companions
            .iter()
            .find(|item| &item.id == id)
            .context("Character no longer exists")?;
        if let Some(overrides) = overrides {
            let resolved = overrides.resolve(&current.defaults);
            // Restoring inheritance can expose a file that has since moved. Playback falls back.
            let old = &previous.settings.shared;
            let mut accepted = current.defaults.clone();
            accepted
                .idle_playlist
                .clips
                .extend(old.idle_playlist.clips.clone());
            accepted
                .walk_playlist
                .clips
                .extend(old.walk_playlist.clips.clone());
            accepted
                .reaction_playlist
                .clips
                .extend(old.reaction_playlist.clips.clone());
            accepted
                .gesture_playlist
                .clips
                .extend(old.gesture_playlist.clips.clone());
            accepted
                .dance_playlist
                .clips
                .extend(old.dance_playlist.clips.clone());
            validate_shared(&resolved, &accepted, &store)?;
        }
        if let Some(settings) = settings {
            validate_settings(settings)?;
            #[cfg(target_os = "linux")]
            if settings.wander_area != previous.settings.wander_area
                && let Some(area) = settings.wander_area
                && std::env::var_os("WAYLAND_DISPLAY").is_some()
            {
                crate::hosts::implementation::validate_wander_area(area)?;
            }
        }
    }
    #[cfg(target_os = "linux")]
    let explicit_start = matches!(
        &request,
        Request::Save { id: None, .. }
            | Request::Update {
                enabled: Some(true),
                ..
            }
    );
    if let Request::Save { identity, id } = &request {
        let current = store.get::<Configuration>(STATE)?.unwrap_or_default();
        let unchanged_model = id
            .as_ref()
            .and_then(|id| current.companions.iter().find(|item| &item.id == id))
            .is_some_and(|item| {
                item.identity.model == identity.model && item.identity.provider == identity.provider
            });
        if !unchanged_model {
            providers::validate_model_import(
                &identity.provider,
                Path::new(&identity.model),
                &store,
            )?;
        }
    }
    let dance = handle_dance_control(&store, &request)?;
    let state = if matches!(request, Request::Snapshot) {
        configuration(&store)?
    } else if let Request::SetPaused { paused } = request {
        store.set(OVERLAY_PAUSED, &paused)?;
        configuration(&store)?
    } else {
        store.update::<Configuration>(STATE, |state| {
            state.resolve();
            if let Request::SetLanguage { language } = request {
                state.language = Some(language);
                return Ok(());
            }
            ensure!(state.language.is_some(), "Complete app setup first");
            match request {
                Request::Save { mut identity, id } => {
                    identity.name = identity.name.trim().into();
                    ensure!(
                        !identity.name.is_empty() && identity.name.chars().count() <= 100,
                        "Use a character name of 1–100 characters"
                    );
                    if let Some(id) = id {
                        let item = state
                            .companions
                            .iter_mut()
                            .find(|item| item.id == id)
                            .context("Character no longer exists")?;
                        item.identity = identity;
                    } else {
                        state.next_id = state
                            .next_id
                            .checked_add(1)
                            .context("Character ID limit reached")?;
                        state.companions.push(Character {
                            id: state.next_id.to_string(),
                            identity,
                            enabled: true,
                            settings: default_settings(),
                            position_revision: 0,
                            overrides: Some(Overrides::default()),
                        });
                    }
                }
                Request::SetDragHitArea { mode } => state.drag_hit_area = mode,
                Request::SetPaused { .. } | Request::DanceControl { .. } => {}
                Request::SetPauseProcesses { processes } => {
                    let mut normalized = Vec::new();
                    for process in processes {
                        let name = process.trim();
                        if name.is_empty() {
                            continue;
                        }
                        ensure!(
                            name.chars().count() <= 128 && !name.contains('\0'),
                            "Use process names of 1–128 characters"
                        );
                        if !normalized.iter().any(|existing: &String| existing == name) {
                            normalized.push(name.to_owned());
                        }
                    }
                    ensure!(normalized.len() <= 64, "Too many paused process entries");
                    state.pause_processes = normalized;
                }
                Request::SetDefaults { defaults } => state.defaults = defaults,
                Request::Update {
                    id,
                    enabled,
                    settings,
                    overrides,
                } => {
                    let item = state
                        .companions
                        .iter_mut()
                        .find(|item| item.id == id)
                        .context("Character no longer exists")?;
                    if let Some(settings) = settings {
                        validate_settings(&settings)?;
                        item.settings = settings;
                    }
                    if let Some(overrides) = overrides {
                        item.overrides = Some(overrides);
                    }
                    if let Some(enabled) = enabled {
                        item.enabled = enabled;
                    }
                }
                Request::SetFollowCursor { id, follow } => {
                    let character = state
                        .companions
                        .iter_mut()
                        .find(|character| character.id == id)
                        .context("Character no longer exists")?;
                    character
                        .overrides
                        .get_or_insert_with(Overrides::default)
                        .follow_cursor = Some(follow);
                }
                Request::ResetPosition { id } => {
                    let item = state
                        .companions
                        .iter_mut()
                        .find(|item| item.id == id)
                        .context("Character no longer exists")?;
                    ensure!(
                        item.enabled,
                        "Enable the companion before resetting its position"
                    );
                    item.position_revision = item.position_revision.wrapping_add(1);
                }
                Request::Remove { id } => state.companions.retain(|item| item.id != id),
                Request::Snapshot | Request::Shutdown | Request::SetLanguage { .. } => {}
            }
            state.resolve();
            Ok(())
        })?
    };
    #[cfg(target_os = "linux")]
    if std::env::var_os("DESKTOP_COMPANION_MANAGE_RENDERER").is_some()
        && std::env::var_os("WAYLAND_DISPLAY").is_some()
    {
        for character in state
            .companions
            .iter()
            .filter(|character| character.enabled)
        {
            let key = character_key(RENDERER_STATUS, &character.id);
            if (explicit_start
                || !store
                    .get::<String>(&key)?
                    .is_some_and(|status| status.starts_with("Could not")))
                && let Err(error) = crate::hosts::implementation::start_managed(&character.id)
            {
                store.set(
                    &key,
                    &format!("Could not start {}: {error:#}", character.identity.name),
                )?;
            }
        }
    }
    let snapshot = Snapshot {
        renderer_status: renderer_status(&store, &state.companions)?,
        foot_plant_statuses: foot_plant_statuses(&store, &state.companions)?,
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        language: state.language,
        drag_hit_area: state.drag_hit_area,
        providers,
        motion_providers,
        built_in_plugins: providers::built_in_catalog(&store)?,
        animation_directory,
        motion_names: state.motion_names(),
        companions: state.companions,
        defaults: state.defaults,
        pause_processes: state.pause_processes,
        dance,
    };
    println!("{}", serde_json::to_string(&snapshot)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_settings_migrate_and_shared_edits_only_affect_inheriting_fields() {
        let mut state: Configuration = serde_json::from_value(serde_json::json!({
            "language": "en",
            "next_id": 2,
            "companions": [{
                "id": "1", "name": "Mambo", "model": "mambo.vrm", "provider": "vrm", "enabled": true,
                "settings": {
                    "size": 120, "behavior": "idle", "idleAnimation": "none", "idleClip": "personal.vrma",
                    "wanderArea": {"x": 10, "y": 20, "width": 500, "height": 600},
                    "roamingWidth": 1920, "roamingHeight": 1080, "roamingSpeed": 70,
                    "followCursor": true, "lookTransition": 0.2, "footIk": true,
                    "debugIk": false, "debugSkeleton": false, "debugGaze": false
                }
            }]
        })).unwrap();
        assert_eq!(state.drag_hit_area, DragHitArea::Silhouette);
        state.drag_hit_area = DragHitArea::Bounds;
        let mut inherited = state.companions[0].clone();
        inherited.id = "2".into();
        inherited.settings.shared.foot_ik = false;
        inherited.overrides = Some(Overrides::default());
        state.companions.push(inherited);
        state.defaults.idle_playlist.clips = vec!["one.vrma".into(), "two.vrma".into()];
        state.defaults.walk_playlist.clips = vec!["walk.vrma".into()];
        state.resolve();

        let custom = &state.companions[0].settings;
        assert_eq!(custom.shared.idle_playlist.clips, ["personal.vrma"]);
        assert_eq!(custom.shared.walk_playlist.clips, ["walk.vrma"]);
        assert_eq!(custom.wander_area.unwrap().x, 10);
        assert_eq!(custom.size, 120);
        assert!(custom.shared.foot_ik);
        assert!(!state.companions[1].settings.shared.foot_ik);
        state.defaults.foot_ik = true;
        state.resolve();
        assert!(state.companions[1].settings.shared.foot_ik);
        state.defaults.foot_ik = false;
        state.resolve();
        assert!(!state.companions[1].settings.shared.foot_ik);
        assert!(state.companions[0].settings.shared.foot_ik);
        assert_eq!(
            state.companions[1].settings.shared.idle_playlist.clips,
            ["one.vrma", "two.vrma"]
        );

        state.companions[0]
            .overrides
            .as_mut()
            .unwrap()
            .idle_playlist = None;
        state.resolve();
        assert_eq!(
            state.companions[0].settings.shared.idle_playlist.clips,
            ["one.vrma", "two.vrma"]
        );
        let restored: Configuration =
            serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
        assert_eq!(restored.drag_hit_area, DragHitArea::Bounds);
        assert!(
            restored.companions[0]
                .overrides
                .as_ref()
                .unwrap()
                .idle_playlist
                .is_none()
        );
    }
}
