//! App-wide setup and provider-backed character configuration, independent of native windows.

use super::{content::providers, emotes, preferences::Store};
use crate::management::{
    BUNDLED_IDLE, BUNDLED_WALK, Character, CharacterSettings, DanceCommand, DancePlayback,
    DragHitArea, EmoteDefinition, EmoteLibrary, EmoteLibraryCommand, EndBehavior, Language,
    Overrides, Playlist, Request, RootMotionSettings, SharedSettings, Snapshot, TaskbarPlacement,
    WanderArea,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{io::Read, path::Path};

const STATE: &str = "management.configuration";
pub(crate) const RENDERER_STATUS: &str = "management.renderer_status";
pub(crate) const MODEL_GPU_STATUS: &str = "management.model_gpu_status";
pub(crate) const FOOT_PLANT_STATUS: &str = "management.foot_plant_status";

pub(crate) fn configured_model_gpu(store: &Store) -> Option<String> {
    configuration(store)
        .ok()
        .and_then(|cfg| cfg.model_gpu)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("auto"))
}

pub(crate) fn record_model_gpu_status(
    store: &Store,
    status: &crate::management::ActiveGraphicsStatus,
) {
    let _ = store.set(MODEL_GPU_STATUS, status);
}
pub(crate) const OVERLAY_PAUSED: &str = "management.overlay_paused";
pub(crate) const DANCE_PLAYBACK: &str = "management.dance_playback";

fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn character_is_sitting(store: &Store, id: &str) -> bool {
    store
        .get::<Configuration>(STATE)
        .ok()
        .flatten()
        .is_some_and(|mut state| {
            state.resolve();
            state
                .companions
                .iter()
                .any(|character| character.id == id && character.taskbar_placement.is_some())
        })
}

fn reconcile_dance_with_sitting(
    state: &Configuration,
    current: &mut Option<DancePlayback>,
) -> bool {
    let Some(dance) = current else {
        return false;
    };
    let can_dance = |id: &str| {
        state
            .companions
            .iter()
            .any(|c| c.id == id && c.enabled && c.taskbar_placement.is_none())
    };
    let mut changed = false;
    let before = dance.assignments.len();
    dance.assignments.retain(|id, _| can_dance(id));
    if dance.assignments.len() != before {
        changed = true;
    }
    if !can_dance(&dance.character_id) {
        if let Some((next_id, next_clip)) = dance.assignments.iter().next() {
            dance.character_id = next_id.clone();
            dance.clip = next_clip.clone();
            dance.has_audio = super::content::motions::audio_path(Path::new(&dance.clip)).is_some();
            changed = true;
        } else {
            *current = None;
            return true;
        }
    }
    changed
}

pub(crate) fn character_z_depth(store: &Store, id: &str) -> f32 {
    store
        .get::<f32>(&character_key("character.z_depth", id))
        .ok()
        .flatten()
        .unwrap_or(0.0)
        .clamp(-10.0, 10.0)
}

pub(crate) fn set_character_z_depth(store: &mut Store, id: &str, z_depth: f32) -> Result<()> {
    let z_depth = z_depth.clamp(-10.0, 10.0);
    store.set(&character_key("character.z_depth", id), &z_depth)?;
    store.update::<Configuration>(STATE, |state| {
        if let Some(position) = state
            .companions
            .iter_mut()
            .find(|character| character.id == id)
            .and_then(|character| character.canvas_position.as_mut())
        {
            position.z = z_depth;
        }
        Ok(())
    })?;
    Ok(())
}

pub(crate) fn report_canvas_position(store: &Store, character: &Character, x: f32, y: f32) {
    let _ = store.set(
        &character_key("character.canvas_report", &character.id),
        &(character.position_revision, x, y),
    );
}

fn snapshot_companions(store: &Store, mut characters: Vec<Character>) -> Vec<Character> {
    for character in &mut characters {
        let key = character_key("character.canvas_report", &character.id);
        if let Some((revision, x, y)) = store.get::<(u64, f32, f32)>(&key).ok().flatten()
            && revision == character.position_revision
        {
            let z = character.canvas_position.map_or_else(
                || character_z_depth(store, &character.id),
                |requested| requested.z,
            );
            character.canvas_position = Some(crate::management::CanvasPosition { x, y, z });
        }
    }
    characters
}

fn handle_emote_library(
    store: &mut Store,
    command: &EmoteLibraryCommand,
) -> Result<Option<serde_json::Value>> {
    match command {
        EmoteLibraryCommand::List => Ok(None),
        EmoteLibraryCommand::Save { emote } => {
            store.update::<EmoteLibrary>(emotes::EMOTE_LIBRARY, |lib| {
                if let Some(existing) = lib.emotes.iter_mut().find(|e| e.id == emote.id) {
                    *existing = emote.clone();
                } else {
                    lib.emotes.push(emote.clone());
                }
                Ok(())
            })?;
            // Live-update active sessions using this emote so formation/spacing/yaw
            // changes move performers immediately without restarting playback.
            let mut sessions = emotes::load_sessions(store)?;
            let mut updated_sessions = false;
            let cfg = configuration(store).ok();
            for session in &mut sessions {
                if session.emote_id.as_deref() != Some(emote.id.as_str()) {
                    continue;
                }
                let speed = f64::from(emote.speed.clamp(0.1, 4.0));
                if session.speed != speed || session.looping != emote.looping {
                    emotes::reanchor_session(session, emotes::monotonic_now_ms());
                    session.speed = speed;
                }
                if let Some(cfg) = &cfg {
                    let ids: Vec<_> = session
                        .performers
                        .iter()
                        .map(|p| p.character_id.clone())
                        .collect();
                    let slots = session
                        .performers
                        .iter()
                        .filter_map(|p| Some((p.character_id.clone(), p.slot_id.clone()?)))
                        .collect();
                    let performers = resolve_emote_performers(emote, cfg, &ids, &slots);
                    update_emote_performers(store, session, emote, performers);
                }
                session.emote_name = Some(emote.name.clone());
                session.placement_mode = emote.placement_mode;
                session.formation = emote.formation;
                session.root_motion = emote.root_motion.clone();
                session.looping = emote.looping;
                session.motion_loop = emote.motion_loop;
                session.audio_loop = emote.audio_loop;
                session.end_behavior = emote.end_behavior;
                session.audio_offset_ms = emote.audio_offset_ms;
                session.emote_volume = emote.audio_volume.clamp(0.0, 1.0);
                session.camera_enabled = emote.camera_enabled;
                session.camera_motion_path = emote.camera_motion_path.clone();
                session.camera_rig_path = emote.camera_rig_path.clone();
                session.camera_scale = emote.camera_scale.clamp(0.0, 4.0);
                session.camera_framing = emote.camera_framing;
                session.camera_fov_deg = emote.camera_fov_deg;
                session.camera_settings = emote.camera_settings;
                updated_sessions = true;
            }
            if updated_sessions {
                let _ = emotes::save_sessions(store, &sessions);
            }
            // Live-update transient editor preview state if it matches this emote.
            if let Ok(Some(mut preview)) = emotes::load_preview(store)
                && preview.emote_id == emote.id
            {
                let avg_scale = cfg.as_ref().map_or(1.0, |c| {
                    let mut sum = 0.0_f32;
                    let mut n = 0_usize;
                    for p in &preview.performers {
                        if let Some(ch) = c.companions.iter().find(|ch| ch.id == p.character_id) {
                            sum += ch.settings.shared.size as f32 / 100.0;
                            n += 1;
                        }
                    }
                    if n > 0 { sum / n as f32 } else { 1.0 }
                });
                emotes::refresh_formation(emote, &mut preview.performers, avg_scale);
                preview.formation = emote.formation;
                preview.spacing_percent = emote.spacing_percent;
                preview.placement_mode = emote.placement_mode;
                let _ = emotes::save_preview(store, &Some(preview));
            }
            Ok(None)
        }
        EmoteLibraryCommand::Create { name, motion_path } => {
            let trimmed = name.trim();
            ensure!(!trimmed.is_empty(), "Emote name cannot be empty");
            let id = emotes::new_id();
            let audio_path = motion_path
                .as_deref()
                .and_then(|p| super::content::motions::audio_path(Path::new(p)))
                .map(|p| p.to_string_lossy().into_owned());
            let emote = EmoteDefinition {
                id: id.clone(),
                name: trimmed.to_owned(),
                shared_motion_path: motion_path.clone().filter(|p| !p.is_empty()),
                audio_path,
                ..Default::default()
            };
            store.update::<EmoteLibrary>(emotes::EMOTE_LIBRARY, |lib| {
                lib.emotes.push(emote);
                Ok(())
            })?;
            Ok(Some(serde_json::json!({ "createdId": id })))
        }
        EmoteLibraryCommand::Rename { id, name } => {
            let trimmed = name.trim();
            ensure!(!trimmed.is_empty(), "Emote name cannot be empty");
            store.update::<EmoteLibrary>(emotes::EMOTE_LIBRARY, |lib| {
                if let Some(emote) = lib.emotes.iter_mut().find(|e| e.id == *id) {
                    emote.name = trimmed.to_owned();
                }
                Ok(())
            })?;
            Ok(None)
        }
        EmoteLibraryCommand::Duplicate { id } => {
            let mut new_id_out = None;
            store.update::<EmoteLibrary>(emotes::EMOTE_LIBRARY, |lib| {
                if let Some(orig) = lib.emotes.iter().find(|e| e.id == *id).cloned() {
                    let dup_id = emotes::new_id();
                    let mut dup = orig;
                    dup.id = dup_id.clone();
                    dup.name = format!("{} (Copy)", dup.name);
                    lib.emotes.push(dup);
                    new_id_out = Some(dup_id);
                }
                Ok(())
            })?;
            Ok(new_id_out.map(|dup_id| serde_json::json!({ "createdId": dup_id })))
        }
        EmoteLibraryCommand::Delete { id } => {
            store.update::<EmoteLibrary>(emotes::EMOTE_LIBRARY, |lib| {
                lib.emotes.retain(|e| e.id != *id);
                Ok(())
            })?;
            Ok(None)
        }
        EmoteLibraryCommand::RelinkMotion { id, slot_id, path } => {
            store.update::<EmoteLibrary>(emotes::EMOTE_LIBRARY, |lib| {
                if let Some(emote) = lib.emotes.iter_mut().find(|e| e.id == *id) {
                    if let Some(sid) = slot_id.as_deref() {
                        if let Some(slot) = emote.slots.iter_mut().find(|s| s.id == sid) {
                            slot.motion_path = Some(path.clone());
                        }
                    } else {
                        emote.shared_motion_path = Some(path.clone());
                    }
                }
                Ok(())
            })?;
            Ok(None)
        }
        EmoteLibraryCommand::RelinkAudio { id, path } => {
            store.update::<EmoteLibrary>(emotes::EMOTE_LIBRARY, |lib| {
                if let Some(emote) = lib.emotes.iter_mut().find(|e| e.id == *id) {
                    emote.audio_path = path.clone().filter(|p| !p.is_empty());
                }
                Ok(())
            })?;
            Ok(None)
        }
        EmoteLibraryCommand::ImportManifest { json } => {
            let emote = emotes::import_manifest(json)?;
            let created_id = emote.id.clone();
            store.update::<EmoteLibrary>(emotes::EMOTE_LIBRARY, |lib| {
                lib.emotes.push(emote);
                Ok(())
            })?;
            Ok(Some(serde_json::json!({ "createdId": created_id })))
        }
        EmoteLibraryCommand::ImportFolder { directory } => {
            let emote = emotes::import_folder(Path::new(directory))?;
            let created_id = emote.id.clone();
            store.update::<EmoteLibrary>(emotes::EMOTE_LIBRARY, |lib| {
                lib.emotes.push(emote);
                Ok(())
            })?;
            Ok(Some(serde_json::json!({ "createdId": created_id })))
        }
        EmoteLibraryCommand::SetPreview { preview } => {
            emotes::save_preview(store, preview)?;
            Ok(None)
        }
        EmoteLibraryCommand::ExportManifest { id } => {
            let lib = emotes::load_library(store)?;
            let emote = lib
                .emotes
                .iter()
                .find(|e| e.id == *id)
                .context("Emote not found")?;
            let manifest = emotes::export_manifest(emote)?;
            Ok(Some(serde_json::json!({ "manifest": manifest })))
        }
        EmoteLibraryCommand::MigrateLegacy { dances } => {
            let defaults = configuration(store)?.defaults;
            let root_motion = RootMotionSettings {
                preserve_movement: false,
                lock_x: defaults.dance_lock_x,
                lock_y: defaults.dance_lock_y,
                lock_z: defaults.dance_lock_z,
                ..Default::default()
            };
            emotes::migrate_legacy_dances(store, dances, &root_motion)?;
            Ok(None)
        }
        EmoteLibraryCommand::ComputeFormation {
            preset,
            count,
            spacing_percent,
            character_scale,
            slots,
        } => {
            let poses = if *preset == crate::management::FormationPreset::None {
                let paths: Vec<&str> = slots
                    .iter()
                    .map(|slot| slot.motion_path.as_deref().unwrap_or_default())
                    .collect();
                emotes::compute_authored_offsets(&paths)
            } else {
                emotes::compute_formation(
                    *preset,
                    *count,
                    *spacing_percent,
                    *character_scale,
                    slots,
                )
            };
            Ok(Some(serde_json::json!({ "formation": poses })))
        }
        EmoteLibraryCommand::SetGlobalVolume { volume } => {
            let clamped = volume.clamp(0.0, 1.0);
            store.update::<EmoteLibrary>(emotes::EMOTE_LIBRARY, |lib| {
                lib.global_volume = clamped;
                Ok(())
            })?;
            let mut sessions = emotes::load_sessions(store)?;
            for s in &mut sessions {
                s.volume = clamped;
            }
            emotes::save_sessions(store, &sessions)?;
            Ok(None)
        }
    }
}

fn find_session_idx(
    sessions: &[DancePlayback],
    session_id: Option<&str>,
    character_id: &str,
) -> Option<usize> {
    if let Some(sid) = session_id.filter(|s| !s.is_empty()) {
        return sessions.iter().position(|s| s.session_id == sid);
    }
    sessions
        .iter()
        .position(|s| {
            s.performers.iter().any(|p| p.character_id == character_id)
                || s.assignments.contains_key(character_id)
                || s.character_id == character_id
        })
        .or_else(|| (!sessions.is_empty()).then_some(0))
}

fn motion_duration_seconds(clip: &str, store: &Store) -> f64 {
    let clip_path = Path::new(clip);
    if let Some(cached) = emotes::lookup_cached_duration(store, clip_path) {
        return cached;
    }
    let dur = super::content::motions::duration_seconds(clip_path)
        .unwrap_or_else(|| providers::motion_asset(clip_path, store).map_or(10.0, |c| c.duration))
        as f64;
    emotes::store_cached_duration(store, clip_path, dur);
    dur
}

fn audio_duration_seconds_cached(path: &Path, store: &Store) -> Option<f64> {
    if let Some(cached) = emotes::lookup_cached_duration(store, path) {
        return Some(cached);
    }
    let dur = super::audio::duration_seconds(path)?;
    emotes::store_cached_duration(store, path, dur);
    Some(dur)
}

fn resolve_emote_performers(
    emote: &EmoteDefinition,
    cfg: &Configuration,
    ids: &[String],
    slots: &std::collections::BTreeMap<String, String>,
) -> Vec<crate::management::ActivePerformer> {
    let mut seen = std::collections::BTreeSet::new();
    let mut used_slots = std::collections::BTreeSet::new();
    let eligible: Vec<_> = ids
        .iter()
        .filter_map(|id| {
            let companion = cfg
                .companions
                .iter()
                .find(|c| &c.id == id && c.enabled && c.taskbar_placement.is_none())?;
            if !seen.insert(id) {
                return None;
            }
            if emote.performer_mode == crate::management::PerformerMode::FixedSlots {
                let slot = slots.get(id)?;
                if !emote.slots.iter().any(|definition| &definition.id == slot)
                    || !used_slots.insert(slot)
                {
                    return None;
                }
            }
            Some(companion)
        })
        .collect();
    let scale = if eligible.is_empty() {
        1.0
    } else {
        eligible
            .iter()
            .map(|c| c.settings.shared.size as f32)
            .sum::<f32>()
            / (eligible.len() as f32 * 100.0)
    };
    let eligible_ids: Vec<_> = eligible.iter().map(|c| c.id.clone()).collect();
    emotes::assign_performers(emote, &eligible_ids, slots, scale).unwrap_or_default()
}

fn emote_media(
    store: &Store,
    emote: &EmoteDefinition,
    performers: &[crate::management::ActivePerformer],
) -> (f64, Option<String>) {
    let paths: std::collections::BTreeSet<_> =
        performers.iter().map(|p| p.motion_path.as_str()).collect();
    let motion_duration = paths
        .into_iter()
        .map(|path| motion_duration_seconds(path, store))
        .fold(0.0, f64::max);
    let audio_path = emote.audio_path.clone().filter(|path| !path.is_empty());
    let audio_duration = audio_path
        .as_deref()
        .and_then(|path| audio_duration_seconds_cached(Path::new(path), store));
    (
        emotes::compute_performance_duration(
            emote.duration_source,
            motion_duration,
            audio_duration,
        ),
        audio_path,
    )
}

fn update_emote_performers(
    store: &Store,
    session: &mut DancePlayback,
    emote: &EmoteDefinition,
    performers: Vec<crate::management::ActivePerformer>,
) {
    let next_lead = performers.first();
    session.character_id = next_lead.map_or_else(String::new, |lead| lead.character_id.clone());
    session.clip = next_lead.map_or_else(String::new, |lead| lead.motion_path.clone());
    if !performers
        .iter()
        .any(|p| p.character_id == session.audio_owner_id)
    {
        session.audio_owner_id = session.character_id.clone();
    }
    session.assignments = performers
        .iter()
        .map(|p| (p.character_id.clone(), p.motion_path.clone()))
        .collect();
    if !session.preview_only && !performers.is_empty() {
        let (duration, audio_path) = emote_media(store, emote, &performers);
        if duration != session.duration_seconds {
            emotes::reanchor_session(session, emotes::monotonic_now_ms());
            session.duration_seconds = duration;
        }
        session.has_audio = audio_path.is_some();
        session.audio_path = audio_path;
    }
    session.performers = performers;
}

fn handle_dance_control(store: &Store, request: &Request) -> Result<Option<DancePlayback>> {
    let mut sessions = emotes::load_sessions(store)?;
    let Request::DanceControl {
        character_id,
        command,
    } = request
    else {
        return Ok(sessions.first().cloned());
    };

    let now_mono = emotes::monotonic_now_ms();
    let now_unix = now_unix_ms();
    let library = emotes::load_library(store)?;

    match command {
        DanceCommand::Play { clip } => {
            if character_is_sitting(store, character_id) {
                return Ok(sessions.first().cloned());
            }
            emotes::detach_character_from_sessions(&mut sessions, character_id);
            let duration_seconds = motion_duration_seconds(clip, store);
            let has_audio = super::content::motions::audio_path(Path::new(clip)).is_some();
            let audio_path = super::content::motions::audio_path(Path::new(clip))
                .map(|p| p.to_string_lossy().into_owned());
            let mut assignments = std::collections::BTreeMap::new();
            assignments.insert(character_id.clone(), clip.clone());
            sessions.insert(
                0,
                DancePlayback {
                    session_id: emotes::new_id(),
                    emote_id: None,
                    emote_name: None,
                    character_id: character_id.clone(),
                    audio_owner_id: character_id.clone(),
                    clip: clip.clone(),
                    assignments,
                    performers: vec![crate::management::ActivePerformer {
                        character_id: character_id.clone(),
                        slot_id: None,
                        slot_label: None,
                        motion_path: clip.clone(),
                        timing_offset_ms: 0,
                        pre_start: crate::management::PreStartBehavior::HoldFirstPose,
                        offset_x: 0.0,
                        offset_y: 0.0,
                        offset_z: 0.0,
                        yaw_degrees: 0.0,
                    }],
                    playing: true,
                    position_seconds: 0.0,
                    duration_seconds,
                    speed: 1.0,
                    looping: false,
                    motion_loop: false,
                    audio_loop: false,
                    end_behavior: EndBehavior::ReturnToIdle,
                    root_motion: RootMotionSettings::default(),
                    placement_mode: crate::management::PlacementMode::Automatic,
                    formation: crate::management::FormationPreset::None,
                    volume: library.global_volume,
                    emote_volume: 1.0,
                    audio_path,
                    audio_offset_ms: 0,
                    has_audio,
                    anchor_monotonic_ms: now_mono,
                    updated_unix_ms: now_unix,
                    camera_enabled: false,
                    camera_motion_path: None,
                    camera_rig_path: None,
                    camera_scale: 1.0,
                    camera_framing: Default::default(),
                    camera_fov_deg: crate::management::EMOTE_CAMERA_DEFAULT_FOV_DEG,
                    camera_settings: None,
                    hold_at_end: false,
                    preview_only: false,
                },
            );
        }
        DanceCommand::PlayAll { assignments } => {
            let filtered: std::collections::BTreeMap<String, String> = assignments
                .iter()
                .filter(|(id, _)| !character_is_sitting(store, id))
                .map(|(id, clip)| (id.clone(), clip.clone()))
                .collect();
            let Some((lead_id, lead_clip)) = filtered.iter().next() else {
                emotes::save_sessions(store, &sessions)?;
                return Ok(sessions.first().cloned());
            };
            for id in filtered.keys() {
                emotes::detach_character_from_sessions(&mut sessions, id);
            }
            let mut duration_seconds = 0.0_f64;
            let mut has_audio = false;
            let mut audio_path = None;
            let mut performers = Vec::new();
            let mut measured = std::collections::BTreeSet::new();
            for (cid, clip) in &filtered {
                if measured.insert(clip.as_str()) {
                    let dur = motion_duration_seconds(clip, store);
                    duration_seconds = duration_seconds.max(dur);
                }
                if audio_path.is_none()
                    && let Some(a) = super::content::motions::audio_path(Path::new(clip))
                {
                    has_audio = true;
                    audio_path = Some(a.to_string_lossy().into_owned());
                }
                performers.push(crate::management::ActivePerformer {
                    character_id: cid.clone(),
                    slot_id: None,
                    slot_label: None,
                    motion_path: clip.clone(),
                    timing_offset_ms: 0,
                    pre_start: crate::management::PreStartBehavior::HoldFirstPose,
                    offset_x: 0.0,
                    offset_y: 0.0,
                    offset_z: 0.0,
                    yaw_degrees: 0.0,
                });
            }
            sessions.insert(
                0,
                DancePlayback {
                    session_id: emotes::new_id(),
                    emote_id: None,
                    emote_name: None,
                    character_id: lead_id.clone(),
                    audio_owner_id: lead_id.clone(),
                    clip: lead_clip.clone(),
                    assignments: filtered,
                    performers,
                    playing: true,
                    position_seconds: 0.0,
                    duration_seconds: duration_seconds.max(1.0),
                    speed: 1.0,
                    looping: false,
                    motion_loop: false,
                    audio_loop: false,
                    end_behavior: EndBehavior::ReturnToIdle,
                    root_motion: RootMotionSettings::default(),
                    placement_mode: crate::management::PlacementMode::Automatic,
                    formation: crate::management::FormationPreset::None,
                    volume: library.global_volume,
                    emote_volume: 1.0,
                    audio_path,
                    audio_offset_ms: 0,
                    has_audio,
                    anchor_monotonic_ms: now_mono,
                    updated_unix_ms: now_unix,
                    camera_enabled: false,
                    camera_motion_path: None,
                    camera_rig_path: None,
                    camera_scale: 1.0,
                    camera_framing: Default::default(),
                    camera_fov_deg: crate::management::EMOTE_CAMERA_DEFAULT_FOV_DEG,
                    camera_settings: None,
                    hold_at_end: false,
                    preview_only: false,
                },
            );
        }
        DanceCommand::StartPerformance {
            emote_id,
            character_ids,
            slot_assignments,
            placement_mode,
            preview_only,
        } => {
            let emote = library
                .emotes
                .iter()
                .find(|e| e.id == *emote_id)
                .context("Emote not found in library")?;
            let cfg = configuration(store)?;
            // The radial menu supplies a character without an explicit slot.
            let implicit_slots;
            let slot_assignments = if slot_assignments.is_empty()
                && emote.performer_mode == crate::management::PerformerMode::FixedSlots
            {
                implicit_slots = character_ids
                    .iter()
                    .zip(&emote.slots)
                    .map(|(id, slot)| (id.clone(), slot.id.clone()))
                    .collect();
                &implicit_slots
            } else {
                slot_assignments
            };
            let performers = resolve_emote_performers(emote, &cfg, character_ids, slot_assignments);
            if performers.is_empty() {
                return Ok(sessions.first().cloned());
            }
            for p in &performers {
                emotes::detach_character_from_sessions(&mut sessions, &p.character_id);
            }
            let assignments = performers
                .iter()
                .map(|p| (p.character_id.clone(), p.motion_path.clone()))
                .collect();
            let (duration_seconds, audio_path) = if *preview_only {
                (0.0, None)
            } else {
                emote_media(store, emote, &performers)
            };
            let has_audio = audio_path.is_some();
            let playing = !*preview_only;
            let lead = &performers[0];
            sessions.insert(
                0,
                DancePlayback {
                    session_id: emotes::new_id(),
                    emote_id: Some(emote.id.clone()),
                    emote_name: Some(emote.name.clone()),
                    character_id: lead.character_id.clone(),
                    audio_owner_id: lead.character_id.clone(),
                    clip: lead.motion_path.clone(),
                    assignments,
                    performers,
                    playing,
                    position_seconds: 0.0,
                    duration_seconds,
                    speed: emote.speed.clamp(0.1, 4.0) as f64,
                    looping: emote.looping,
                    motion_loop: emote.motion_loop,
                    audio_loop: emote.audio_loop,
                    end_behavior: emote.end_behavior,
                    root_motion: emote.root_motion.clone(),
                    placement_mode: *placement_mode,
                    formation: emote.formation,
                    volume: library.global_volume,
                    emote_volume: emote.audio_volume.clamp(0.0, 1.0),
                    has_audio,
                    audio_path,
                    audio_offset_ms: emote.audio_offset_ms,
                    anchor_monotonic_ms: now_mono,
                    updated_unix_ms: now_unix,
                    camera_enabled: emote.camera_enabled,
                    camera_motion_path: emote.camera_motion_path.clone(),
                    camera_rig_path: emote.camera_rig_path.clone(),
                    camera_scale: emote.camera_scale.clamp(0.0, 4.0),
                    camera_framing: emote.camera_framing,
                    camera_fov_deg: emote.camera_fov_deg,
                    camera_settings: emote.camera_settings,
                    hold_at_end: false,
                    preview_only: *preview_only,
                },
            );
        }
        DanceCommand::SetPerformers {
            session_id,
            character_ids,
            slot_assignments,
        } => {
            if let Some(index) = sessions
                .iter()
                .position(|session| &session.session_id == session_id)
                && let Some(emote) = library
                    .emotes
                    .iter()
                    .find(|emote| Some(emote.id.as_str()) == sessions[index].emote_id.as_deref())
            {
                let cfg = configuration(store)?;
                let performers =
                    resolve_emote_performers(emote, &cfg, character_ids, slot_assignments);
                let mut session = sessions.remove(index);
                for performer in &performers {
                    emotes::detach_character_from_sessions(&mut sessions, &performer.character_id);
                }
                update_emote_performers(store, &mut session, emote, performers);
                sessions.insert(index.min(sessions.len()), session);
            }
        }
        DanceCommand::AddPerformer {
            session_id,
            character_id: joining_id,
            slot_id,
        } => {
            if character_is_sitting(store, joining_id) {
                return Ok(sessions.first().cloned());
            }
            if let Some(idx) = find_session_idx(&sessions, session_id.as_deref(), character_id) {
                let target_sid = sessions[idx].session_id.clone();
                // Detach from any *other* session without disturbing the target session.
                if sessions.len() > 1 {
                    let target = sessions.remove(idx);
                    emotes::detach_character_from_sessions(&mut sessions, joining_id);
                    sessions.insert(0, target);
                }
                let Some(session) = sessions.iter_mut().find(|s| s.session_id == target_sid) else {
                    emotes::save_sessions(store, &sessions)?;
                    return Ok(sessions.first().cloned());
                };
                if !session
                    .performers
                    .iter()
                    .any(|p| p.character_id == *joining_id)
                {
                    let (motion_path, timing_offset_ms, pre_start, slot_label) = session
                        .emote_id
                        .as_deref()
                        .and_then(|eid| library.emotes.iter().find(|e| e.id == eid))
                        .and_then(|e| {
                            slot_id
                                .as_deref()
                                .and_then(|sid| e.slots.iter().find(|s| s.id == sid))
                                .map(|s| {
                                    (
                                        s.motion_path
                                            .clone()
                                            .or_else(|| e.shared_motion_path.clone())
                                            .unwrap_or_else(|| session.clip.clone()),
                                        s.timing_offset_ms,
                                        s.pre_start,
                                        Some(s.label.clone()),
                                    )
                                })
                        })
                        .unwrap_or_else(|| {
                            (
                                session.clip.clone(),
                                0,
                                crate::management::PreStartBehavior::HoldFirstPose,
                                None,
                            )
                        });
                    session
                        .assignments
                        .insert(joining_id.clone(), motion_path.clone());
                    session.performers.push(crate::management::ActivePerformer {
                        character_id: joining_id.clone(),
                        slot_id: slot_id.clone(),
                        slot_label,
                        motion_path,
                        timing_offset_ms,
                        pre_start,
                        offset_x: 0.0,
                        offset_y: 0.0,
                        offset_z: 0.0,
                        yaw_degrees: 0.0,
                    });
                }
            }
        }
        DanceCommand::RemovePerformer {
            session_id,
            character_id: leaving_id,
        } => {
            if let Some(sid) = session_id.as_deref() {
                let mut kept = Vec::new();
                for s in sessions.drain(..) {
                    if s.session_id == sid {
                        let mut one = vec![s];
                        emotes::detach_character_from_sessions(&mut one, leaving_id);
                        kept.extend(one);
                    } else {
                        kept.push(s);
                    }
                }
                sessions = kept;
            } else {
                emotes::detach_character_from_sessions(&mut sessions, leaving_id);
            }
        }
        DanceCommand::Pause { session_id } => {
            if let Some(idx) = find_session_idx(&sessions, session_id.as_deref(), character_id)
                && sessions[idx].playing
            {
                emotes::reanchor_session(&mut sessions[idx], now_mono);
                sessions[idx].playing = false;
            }
        }
        DanceCommand::Resume { session_id } => {
            if let Some(idx) = find_session_idx(&sessions, session_id.as_deref(), character_id) {
                let state = &mut sessions[idx];
                if !state.playing {
                    if state.hold_at_end && state.position_seconds >= state.duration_seconds {
                        state.position_seconds = 0.0;
                    }
                    state.hold_at_end = false;
                    state.playing = true;
                    state.anchor_monotonic_ms = now_mono;
                    state.updated_unix_ms = now_unix;
                }
            }
        }
        DanceCommand::Stop { session_id } => {
            if let Some(sid) = session_id.as_deref() {
                sessions.retain(|s| s.session_id != sid);
            } else {
                sessions.clear();
            }
        }
        DanceCommand::Seek {
            session_id,
            seconds,
        } => {
            if let Some(idx) = find_session_idx(&sessions, session_id.as_deref(), character_id) {
                let state = &mut sessions[idx];
                state.position_seconds = seconds.clamp(0.0, state.duration_seconds);
                state.hold_at_end = false;
                state.anchor_monotonic_ms = now_mono;
                state.updated_unix_ms = now_unix;
            }
        }
        DanceCommand::SetVolume { volume } | DanceCommand::SetGlobalVolume { volume } => {
            let clamped = volume.clamp(0.0, 1.0);
            for s in &mut sessions {
                s.volume = clamped;
            }
        }
        DanceCommand::SetEmoteVolume { session_id, volume } => {
            if let Some(idx) = find_session_idx(&sessions, session_id.as_deref(), character_id) {
                sessions[idx].emote_volume = volume.clamp(0.0, 1.0);
            }
        }
        DanceCommand::SetSpeed { session_id, speed } => {
            if let Some(idx) = find_session_idx(&sessions, session_id.as_deref(), character_id) {
                emotes::reanchor_session(&mut sessions[idx], now_mono);
                sessions[idx].speed = speed.clamp(0.1, 4.0);
            }
        }
        DanceCommand::PairAudio { clip, audio_path } => {
            let _ = super::content::motions::set_audio(
                Path::new(clip),
                audio_path.as_deref().map(Path::new),
            );
            for s in &mut sessions {
                if s.clip == *clip {
                    s.has_audio = audio_path.is_some();
                    s.audio_path = audio_path.clone();
                    s.updated_unix_ms = now_unix;
                }
            }
        }
    }
    emotes::save_sessions(store, &sessions)?;
    Ok(sessions.first().cloned())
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
        .find(|character| character.enabled && character.id == id)
        .map(|mut character| {
            character.settings.wander_area = state.wander_area;
            character
        });
    Ok((active, state.drag_hit_area))
}

#[cfg(target_os = "linux")]
pub(crate) fn active_world(store: &Store) -> Result<(Vec<Character>, DragHitArea, f32)> {
    let state = configuration(store)?;
    let scale = if state.render_scale > 0.0 {
        state.render_scale.clamp(0.5, 1.5)
    } else {
        1.0
    };
    let active = state
        .companions
        .into_iter()
        .filter(|character| character.enabled)
        .map(|mut character| {
            character.settings.wander_area = state.wander_area;
            character
        })
        .collect();
    Ok((active, state.drag_hit_area, scale))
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

pub(crate) fn set_taskbar_placement(id: &str, placement: Option<TaskbarPlacement>) -> Result<()> {
    let mut store = Store::user()?;
    let sitting = placement.is_some();
    let state = store.update::<Configuration>(STATE, |state| {
        state.resolve();
        let character = state
            .companions
            .iter_mut()
            .find(|character| character.id == id)
            .context("Character no longer exists")?;
        character.taskbar_placement = placement;
        character.position_revision = character.position_revision.wrapping_add(1);
        Ok(())
    })?;
    if sitting && let Some(dance) = store.get::<DancePlayback>(DANCE_PLAYBACK)? {
        let mut current = Some(dance);
        if reconcile_dance_with_sitting(&state, &mut current) {
            store.set(DANCE_PLAYBACK, &current)?;
        }
    }
    Ok(())
}

pub(crate) fn character_key(key: &str, id: &str) -> String {
    format!("{key}.{id}")
}

fn renderer_status(store: &Store, characters: &[Character]) -> Result<Option<String>> {
    let mut first = None;
    for character in characters.iter().filter(|character| character.enabled) {
        if let Some(status) = store.get::<String>(&character_key(RENDERER_STATUS, &character.id))? {
            if status.starts_with("Could not") || status.contains(": Skipped animation") {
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

fn default_render_scale() -> f32 {
    1.0
}

#[derive(Default, Deserialize, Serialize)]
struct Configuration {
    language: Option<Language>,
    #[serde(default)]
    drag_hit_area: DragHitArea,
    #[serde(default)]
    render_mode: crate::management::RenderMode,
    #[serde(default = "default_render_scale")]
    render_scale: f32,
    #[serde(default)]
    model_gpu: Option<String>,
    next_id: u64,
    companions: Vec<Character>,
    #[serde(default)]
    defaults: SharedSettings,
    #[serde(default)]
    environment: crate::management::EnvironmentSettings,
    #[serde(default)]
    wander_area: Option<WanderArea>,
    #[serde(default)]
    pause_processes: Vec<String>,
    #[serde(default)]
    shared_foot_ik: bool,
}

fn default_settings() -> CharacterSettings {
    CharacterSettings {
        shared: SharedSettings::default(),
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
        rig: Default::default(),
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
                    &settings.sit_playlist,
                    &settings.lay_playlist,
                    &settings.taskbar_playlist,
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
        if self.defaults.lay_playlist.clips.is_empty()
            && !self.defaults.taskbar_playlist.clips.is_empty()
        {
            self.defaults.lay_playlist = std::mem::take(&mut self.defaults.taskbar_playlist);
        }
        self.defaults.taskbar_playlist = Playlist::default();
        if self.defaults.sit_playlist.clips.is_empty() {
            self.defaults.sit_playlist = super::content::motions::support_poses(true);
        }
        if self.defaults.lay_playlist.clips.is_empty() {
            self.defaults.lay_playlist = super::content::motions::support_poses(false);
        }
        for character in &mut self.companions {
            let settings = &mut character.settings;
            if settings.shared.lay_playlist.clips.is_empty()
                && !settings.shared.taskbar_playlist.clips.is_empty()
            {
                settings.shared.lay_playlist =
                    std::mem::take(&mut settings.shared.taskbar_playlist);
            }
            settings.shared.taskbar_playlist = Playlist::default();
            if settings.shared.sit_playlist.clips.is_empty() {
                settings.shared.sit_playlist = self.defaults.sit_playlist.clone();
            }
            if settings.shared.lay_playlist.clips.is_empty() {
                settings.shared.lay_playlist = self.defaults.lay_playlist.clone();
            }
            if settings.rig.bone_grouping.is_none() {
                settings.rig.bone_grouping = Some(crate::management::BoneGrouping::from_legacy(
                    &settings.rig.spring_groups,
                ));
            }
            if settings.rig.organization.is_none() {
                let legacy = settings.rig.bone_grouping.as_ref();
                let mut organization = crate::management::BoneOrganization::default();
                if let Some(legacy) = legacy {
                    organization.groups.extend(
                        legacy.groups.iter().filter(|g| !g.auto_humanoid).map(|g| {
                            crate::management::OrganizationGroup {
                                id: g.id.clone(),
                                name: g.name.clone(),
                            }
                        }),
                    );
                    for group in &legacy.groups {
                        if group.auto_humanoid {
                            continue;
                        }
                        for node in &group.node_ids {
                            let owner = legacy.primary.get(node).unwrap_or(&group.id);
                            organization.assignments.insert(node.clone(), owner.clone());
                        }
                    }
                }
                settings.rig.organization = Some(organization);
            }
            if settings.rig.motion_owners.is_empty()
                && let Some(grouping) = &settings.rig.bone_grouping
            {
                settings.rig.motion_owners = grouping.primary.clone();
            }
            if settings.rig.collision_filter.is_none() {
                settings.rig.collision_filter =
                    Some(settings.rig.bone_grouping.as_ref().map_or_else(
                        Default::default,
                        |grouping| crate::management::CollisionFilter {
                            groups: grouping.groups.clone(),
                            collisions: grouping.collisions.clone(),
                        },
                    ));
            }
            let legacy_playlist = |path: Option<String>| {
                path.map(|path| Playlist {
                    clips: vec![path],
                    ..Playlist::default()
                })
            };
            let overrides = character.overrides.get_or_insert_with(|| Overrides {
                size: (settings.shared.size != 100).then_some(settings.shared.size),
                behavior_profile: Some(settings.shared.behavior_profile),
                behavior: Some(settings.shared.behavior),
                roaming_speed: Some(settings.shared.roaming_speed),
                follow_cursor: Some(settings.shared.follow_cursor),
                look_transition: Some(settings.shared.look_transition),
                window_offset_enabled: None,
                window_offset_y: None,
                window_offset_z: None,
                window_pane_depth: None,
                lighting_technology: None,
                lighting_settings: None,
                wander_mode: None,
                foot_ik: (migrate_foot_ik && settings.shared.foot_ik).then_some(true),
                drag_gravity: None,
                dance_lock_x: None,
                dance_lock_y: None,
                dance_lock_z: None,
                bone_assignment_policy: None,
                bone_assignment_rules: None,
                hover_behavior: None,
                idle_playlist: legacy_playlist(settings.idle_clip.take()),
                walk_playlist: legacy_playlist(settings.walk_clip.take()),
                sit_playlist: None,
                lay_playlist: None,
                taskbar_playlist: None,
                reaction_playlist: legacy_playlist(settings.reaction_clip.take()),
                gesture_playlist: legacy_playlist(settings.gesture_clip.take()),
                dance_playlist: legacy_playlist(settings.dance_clip.take()),
            });
            if let Some(idle) = &mut overrides.idle_playlist {
                restore_bundled(idle, BUNDLED_IDLE);
            }
            if let Some(walk) = &mut overrides.walk_playlist {
                restore_bundled(walk, BUNDLED_WALK);
            }
            if overrides.lay_playlist.is_none() {
                overrides.lay_playlist = overrides.taskbar_playlist.take();
            } else {
                overrides.taskbar_playlist = None;
            }
            if let Some(percent) = overrides.size.take() {
                character
                    .scale_override
                    .get_or_insert(crate::management::CharacterScale {
                        mode: crate::management::ScaleMode::FitToHeight,
                        percent,
                    });
            }
            let independent = overrides.is_independent();
            settings.shared = overrides.resolve(&self.defaults);
            if let Some(scale) = character.scale_override {
                settings.shared.size = scale.percent;
                settings.shared.scale_mode = scale.mode;
            }
            // Axis constraints are Emotes playback controls, not transferable
            // character settings. Ignore and discard legacy per-character
            // values so an older snapshot cannot contradict the Emotes UI.
            settings.shared.dance_lock_x = self.defaults.dance_lock_x;
            settings.shared.dance_lock_y = self.defaults.dance_lock_y;
            settings.shared.dance_lock_z = self.defaults.dance_lock_z;
            settings.shared.wander_mode = self.defaults.wander_mode;
            // Older saves could contain a partial override map. Preserve its
            // effective values as a complete independent snapshot so later
            // default edits do not change only part of a character's behavior.
            if independent {
                overrides.materialize(&settings.shared);
            }
            overrides.dance_lock_x = None;
            overrides.dance_lock_y = None;
            overrides.dance_lock_z = None;
            overrides.wander_mode = None;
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

pub(crate) fn environment(store: &Store) -> Result<crate::management::EnvironmentSettings> {
    Ok(configuration(store)?.environment)
}

fn validate_shared(next: &SharedSettings, previous: &SharedSettings, store: &Store) -> Result<()> {
    ensure!(
        (25..=200).contains(&next.size)
            && (1..=2000).contains(&next.roaming_speed)
            && (0.2..=3.0).contains(&next.look_transition)
            && next.window_offset_y.is_finite()
            && (-10.0..=10.0).contains(&next.window_offset_y)
            && next.window_offset_z.is_finite()
            && (-10.0..=10.0).contains(&next.window_offset_z)
            && (-10.0..=10.0).contains(&next.window_pane_depth)
            && next.drag_gravity.is_finite()
            && (0.0..=3.0).contains(&next.drag_gravity),
        "Behavior settings are outside the supported range"
    );
    ensure!(
        !next.idle_playlist.clips.is_empty() && !next.walk_playlist.clips.is_empty(),
        "Idle and Walk each need at least one animation"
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
        (&next.taskbar_playlist, &previous.taskbar_playlist, None),
        (&next.sit_playlist, &previous.sit_playlist, None),
        (&next.lay_playlist, &previous.lay_playlist, None),
        (&next.reaction_playlist, &previous.reaction_playlist, None),
        (&next.gesture_playlist, &previous.gesture_playlist, None),
        (&next.dance_playlist, &previous.dance_playlist, None),
    ] {
        ensure!(
            (new.weights.is_empty() || new.weights.len() == new.clips.len())
                && new.weights.iter().all(|weight| (1..=100).contains(weight))
                && (new.names.is_empty() || new.names.len() == new.clips.len()),
            "Animation names and weights must match the clip count; weights must be between 1 and 100"
        );
        for path in &new.clips {
            if bundled != Some(path.as_str()) && !old.clips.contains(path) {
                providers::motion_asset(Path::new(path), store)?;
            }
        }
    }
    Ok(())
}

fn validate_effective_mappings(
    rig: &crate::management::RigSnapshot,
    overrides: &std::collections::BTreeMap<String, Option<String>>,
) -> Result<()> {
    let mut targets = std::collections::HashMap::<String, (String, bool)>::new();
    for node in &rig.nodes {
        let manual = overrides.get(&node.id);
        let target = match manual {
            Some(Some(value)) => Some(companion_joints::JointId::parse(value)?.to_string()),
            Some(None) => None,
            None => node.canonical_id.as_deref().and_then(|value| {
                companion_joints::JointId::parse(value)
                    .ok()
                    .map(|joint| joint.to_string())
            }),
        };
        let Some(target) = target else { continue };
        let explicitly_mapped = matches!(manual, Some(Some(_)));
        if let Some((other_node, other_explicit)) = targets.get(&target)
            && (explicitly_mapped || *other_explicit)
        {
            anyhow::bail!(
                "Mapping conflict: {} and {} both target {}",
                other_node,
                node.id,
                target
            );
        }
        targets
            .entry(target)
            .or_insert_with(|| (node.id.clone(), explicitly_mapped));
    }
    Ok(())
}

fn validate_settings(settings: &CharacterSettings) -> Result<()> {
    ensure!(
        (160..=8192).contains(&settings.roaming_width)
            && (180..=8192).contains(&settings.roaming_height),
        "Character settings are outside the supported range"
    );
    if let Some(area) = settings.wander_area {
        ensure!(
            (160..=8192).contains(&area.width) && (180..=8192).contains(&area.height),
            "Choose an area at least 160 × 180 logical pixels"
        );
    }
    if let Some(nodes) = &settings.rig.selected_nodes {
        ensure!(
            nodes.len() <= 4096 && nodes.iter().all(|id| valid_node_id(id)),
            "Invalid selected bones"
        );
    }
    if let Some(grouping) = &settings.rig.bone_grouping {
        use crate::management::DEFAULT_BONE_GROUP;
        ensure!(
            grouping.groups.len() <= 65 && grouping.primary.len() <= 4096,
            "Too many bone groups or assignments"
        );
        let mut ids = std::collections::HashSet::new();
        ids.insert(DEFAULT_BONE_GROUP);
        let mut count = 0_usize;
        for group in &grouping.groups {
            ensure!(
                !group.id.trim().is_empty() && group.id.len() <= 96 && ids.insert(&group.id),
                "Invalid or duplicate bone group ID"
            );
            ensure!(
                !group.name.trim().is_empty() && group.name.len() <= 128,
                "Invalid bone group name"
            );
            ensure!(
                !group.auto_humanoid || group.node_ids.is_empty(),
                "Automatic body groups cannot contain explicit bone IDs"
            );
            count = count.saturating_add(group.node_ids.len());
            let mut nodes = std::collections::HashSet::new();
            ensure!(
                count <= 4096
                    && group
                        .node_ids
                        .iter()
                        .all(|id| valid_node_id(id) && nodes.insert(id)),
                "Invalid or excessive bone group membership"
            );
        }
        for (node, group) in &grouping.primary {
            ensure!(
                valid_node_id(node) && ids.contains(group.as_str()),
                "Invalid primary bone group"
            );
            ensure!(
                group == DEFAULT_BONE_GROUP
                    || grouping
                        .groups
                        .iter()
                        .any(|g| g.id == *group && g.node_ids.contains(node)),
                "Primary bone group must contain the bone"
            );
        }
        let mut pairs = std::collections::HashSet::new();
        for pair in &grouping.collisions {
            ensure!(
                ids.contains(pair.first.as_str()) && ids.contains(pair.second.as_str()),
                "Unknown collision group"
            );
            let key = if pair.first <= pair.second {
                (&pair.first, &pair.second)
            } else {
                (&pair.second, &pair.first)
            };
            ensure!(pairs.insert(key), "Duplicate collision group pair");
        }
    }
    if let Some(organization) = &settings.rig.organization {
        ensure!(
            organization.groups.len() <= 64 && organization.assignments.len() <= 4096,
            "Too many organization groups or assignments"
        );
        let mut ids = std::collections::HashSet::new();
        for group in &organization.groups {
            ensure!(
                !group.id.trim().is_empty()
                    && group.id.len() <= 96
                    && ids.insert(group.id.as_str()),
                "Invalid or duplicate organization group ID"
            );
            ensure!(
                !group.name.trim().is_empty() && group.name.len() <= 128,
                "Invalid organization group name"
            );
        }
        for (node, group) in &organization.assignments {
            ensure!(
                valid_node_id(node) && ids.contains(group.as_str()),
                "Invalid organization assignment"
            );
        }
    }
    for (node, owner) in &settings.rig.motion_owners {
        let known_owner = settings
            .rig
            .spring_groups
            .iter()
            .any(|group| group.id == *owner)
            || settings
                .rig
                .organization
                .as_ref()
                .is_some_and(|organization| {
                    organization.groups.iter().any(|group| group.id == *owner)
                });
        ensure!(
            valid_node_id(node) && (known_owner || owner == crate::management::DEFAULT_BONE_GROUP),
            "Invalid motion owner assignment"
        );
    }
    ensure!(
        settings.rig.mapping_overrides.len() <= 4096,
        "Too many manual bone mappings"
    );
    let mut mapped_targets = std::collections::HashSet::new();
    for (node, mapping) in &settings.rig.mapping_overrides {
        ensure!(valid_node_id(node), "Invalid manual mapping source node");
        if let Some(mapping) = mapping {
            let target = match companion_joints::JointId::parse(mapping) {
                Ok(companion_joints::JointId::Canonical(joint)) => joint.as_str().to_owned(),
                Ok(companion_joints::JointId::Chain {
                    base,
                    instance,
                    index,
                }) if companion_joints::JointId::is_standardized_chain_base(&base) => {
                    match instance {
                        Some(instance) => format!("{base}.{instance}.{index}"),
                        None => format!("{base}.{index}"),
                    }
                }
                _ => anyhow::bail!(
                    "Manual mapping must target a canonical joint or standardized chain"
                ),
            };
            ensure!(
                mapped_targets.insert(target.clone()),
                "Conflicting manual assignment for target {target}"
            );
        }
    }
    if let Some(filter) = &settings.rig.collision_filter {
        ensure!(filter.groups.len() <= 65, "Too many collision categories");
        let mut ids = std::collections::HashSet::from([crate::management::DEFAULT_BONE_GROUP]);
        for group in &filter.groups {
            ensure!(
                !group.id.trim().is_empty()
                    && group.id.len() <= 96
                    && ids.insert(group.id.as_str()),
                "Invalid collision category"
            );
            ensure!(
                group.node_ids.len() <= 4096 && group.node_ids.iter().all(|id| valid_node_id(id)),
                "Invalid collision category membership"
            );
        }
        let mut pairs = std::collections::HashSet::new();
        for pair in &filter.collisions {
            ensure!(
                ids.contains(pair.first.as_str()) && ids.contains(pair.second.as_str()),
                "Unknown collision category"
            );
            let key = if pair.first <= pair.second {
                (&pair.first, &pair.second)
            } else {
                (&pair.second, &pair.first)
            };
            ensure!(pairs.insert(key), "Duplicate collision relationship");
        }
    }
    ensure!(
        settings.rig.spring_groups.len() <= 65,
        "Too many secondary-motion groups"
    );
    let mut total_spring_nodes = 0_usize;
    let mut group_ids = std::collections::HashSet::new();
    for group in &settings.rig.spring_groups {
        ensure!(
            !group.id.trim().is_empty()
                && group.id.len() <= 96
                && !group.name.trim().is_empty()
                && group.name.len() <= 128
                && !group.preset_id.trim().is_empty()
                && group.preset_id.len() <= 160,
            "Secondary-motion group identity is invalid"
        );
        ensure!(
            group_ids.insert(group.id.as_str()),
            "Duplicate secondary-motion group ID"
        );
        if let Some(grouping) = &settings.rig.bone_grouping {
            ensure!(
                group.id == crate::management::DEFAULT_BONE_GROUP
                    || grouping.groups.iter().any(|entry| entry.id == group.id),
                "Physics settings reference an unknown bone group"
            );
        }
        ensure!(
            (settings.rig.organization.is_some()
                || settings.rig.bone_grouping.is_some()
                || !group.node_ids.is_empty())
                && group.node_ids.len() <= 4096
                && group.node_ids.iter().all(|id| valid_node_id(id)),
            "Secondary-motion group has invalid or excessive bone identifiers"
        );
        total_spring_nodes = total_spring_nodes.saturating_add(group.node_ids.len());
        ensure!(
            total_spring_nodes <= 4096,
            "Secondary-motion groups contain too many bone references"
        );
        let mut node_ids = std::collections::HashSet::new();
        ensure!(
            group.node_ids.iter().all(|id| node_ids.insert(id.as_str())),
            "Secondary-motion group contains a duplicate bone"
        );
        ensure!(
            group.influence.is_finite()
                && (0.0..=1.0).contains(&group.influence)
                && group.damping.is_finite()
                && (0.0..=1.0).contains(&group.damping)
                && group.gravity_scale.is_finite()
                && (0.0..=3.0).contains(&group.gravity_scale)
                && group.collision_scale.is_finite()
                && (0.25..=2.0).contains(&group.collision_scale),
            "Secondary-motion tuning is outside the supported range"
        );
    }
    Ok(())
}

fn valid_node_id(id: &str) -> bool {
    id.strip_prefix("n:").is_some_and(|index| {
        !index.is_empty()
            && index.bytes().all(|byte| byte.is_ascii_digit())
            && index.parse::<u32>().is_ok()
    })
}

fn reconcile_renderers(
    store: &Store,
    state: &Configuration,
    host: &dyn crate::host_api::HostControl,
    is_render_mode_change: bool,
    explicit_start: bool,
) -> Result<()> {
    if is_render_mode_change {
        host.stop_managed()?;
    }
    if state.render_mode == crate::management::RenderMode::SharedWorld {
        if state.companions.iter().any(|character| character.enabled) {
            if let Err(error) = host.start_shared_world()
                && let Some(first) = state.companions.iter().find(|c| c.enabled)
            {
                let key = character_key(RENDERER_STATUS, &first.id);
                store.set(&key, &format!("Could not start Shared World: {error:#}"))?;
            }
        } else {
            host.stop_managed()?;
        }
    } else {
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
                && let Err(error) = host.start_managed(&character.id)
            {
                store.set(
                    &key,
                    &format!("Could not start {}: {error:#}", character.identity.name),
                )?;
            }
        }
    }
    Ok(())
}

pub(crate) fn run(host: &dyn crate::host_api::HostControl) -> Result<()> {
    let mut input = Vec::new();
    const MAX_REQUEST_BYTES: u64 = 2 * 1024 * 1024;
    std::io::stdin()
        .take(MAX_REQUEST_BYTES + 1)
        .read_to_end(&mut input)?;
    ensure!(
        input.len() as u64 <= MAX_REQUEST_BYTES,
        "Management request exceeds its size limit"
    );
    let mut request = serde_json::from_slice::<Request>(&input)?;
    if let Request::CameraSample { path, time_seconds } = &request {
        let sample =
            emotes::load_camera_track_cached(path).map(|track| track.editor_sample(*time_seconds));
        println!("{}", serde_json::json!({ "cameraSample": sample }));
        return Ok(());
    }
    if let Request::RootMotionReview {
        emote_id,
        character_ids,
        slot_assignments,
    } = &request
    {
        let store = Store::user()?;
        let library = emotes::load_library(&store)?;
        let emote = library
            .emotes
            .iter()
            .find(|emote| emote.id == *emote_id)
            .context("Emote not found")?;
        let cfg = configuration(&store)?;
        let mut performers = resolve_emote_performers(emote, &cfg, character_ids, slot_assignments);
        if performers.is_empty() {
            let ids: Vec<_> = (0..emote.slots.len().max(1))
                .map(|i| format!("review:{i}"))
                .collect();
            let slots = ids
                .iter()
                .zip(&emote.slots)
                .map(|(id, slot)| (id.clone(), slot.id.clone()))
                .collect();
            performers = emotes::assign_performers(emote, &ids, &slots, 1.0).unwrap_or_default();
        }
        let review = super::root_motion::resolve(
            &emote.root_motion,
            &performers,
            emote.camera_motion_path.as_deref(),
            emote.formation == crate::management::FormationPreset::None,
            emote.motion_loop || emote.looping,
        );
        println!(
            "{}",
            serde_json::json!({ "rows": review.rows, "roles": review.roles, "cameraStatus": review.camera_status })
        );
        return Ok(());
    }
    if matches!(&request, Request::DanceStatus) {
        let store = Store::user()?;
        let cfg = store.get::<Configuration>(STATE)?;
        let render_mode_str = cfg
            .as_ref()
            .map(|c| match c.render_mode {
                crate::management::RenderMode::SharedWorld => "sharedWorld",
                crate::management::RenderMode::PerCharacter => "perCharacter",
            })
            .unwrap_or("perCharacter");
        let sitting_ids: Vec<String> = cfg
            .map(|mut state| {
                state.resolve();
                state
                    .companions
                    .into_iter()
                    .filter(|c| c.taskbar_placement.is_some())
                    .map(|c| c.id)
                    .collect()
            })
            .unwrap_or_default();
        let sessions = emotes::load_sessions(&store)?;
        let now_mono = emotes::monotonic_now_ms();
        let diagnostics: Vec<_> = sessions
            .iter()
            .map(|s| emotes::build_diagnostics(s, render_mode_str, None, now_mono))
            .collect();
        println!(
            "{}",
            serde_json::json!({
                "dance": sessions.first(),
                "danceSessions": sessions,
                "diagnostics": diagnostics,
                "clockSource": "monotonic",
                "monotonicNowMs": now_mono,
                "sittingIds": sitting_ids,
            })
        );
        return Ok(());
    }
    if let Request::EmoteLibrary { command } = &request {
        let mut store = Store::user()?;
        let extra = handle_emote_library(&mut store, command)?;
        let library = emotes::load_library(&store)?;
        let statuses: Vec<_> = library
            .emotes
            .iter()
            .map(emotes::compute_asset_status)
            .collect();
        let mut response = serde_json::json!({
            "emoteLibrary": library,
            "emoteAssetStatuses": statuses,
        });
        if let (Some(obj), Some(extra_obj)) = (
            response.as_object_mut(),
            extra.as_ref().and_then(|v| v.as_object()),
        ) {
            for (k, v) in extra_obj {
                obj.insert(k.clone(), v.clone());
            }
        }
        println!("{}", serde_json::to_string(&response)?);
        return Ok(());
    }
    if let Request::SetCharacterZDepth { id, z_depth } = &request {
        let mut store = Store::user()?;
        set_character_z_depth(&mut store, id, *z_depth)?;
        println!(
            "{}",
            serde_json::json!({ "ok": true, "id": id, "zDepth": z_depth.clamp(-10.0, 10.0) })
        );
        return Ok(());
    }
    let rig_character_id = match &request {
        Request::RigTree { id } => Some(id.clone()),
        _ => None,
    };
    let animation_directory = super::content::motions::root()
        .ok()
        .filter(|path| path.is_dir())
        .map(|path| path.to_string_lossy().into_owned());
    if matches!(&request, Request::Shutdown) {
        let _ = Store::user().and_then(|store| store.set(OVERLAY_PAUSED, &false));
        host.stop_managed()?;
        let store = Store::user()?;
        let state = configuration(&store)?;
        let snapshot = Snapshot {
            renderer_status: renderer_status(&store, &state.companions)?,
            foot_plant_statuses: foot_plant_statuses(&store, &state.companions)?,
            runtime_version: env!("CARGO_PKG_VERSION").into(),
            language: state.language,
            drag_hit_area: state.drag_hit_area,
            render_mode: state.render_mode,
            render_scale: if state.render_scale > 0.0 {
                state.render_scale
            } else {
                1.0
            },
            graphics_adapters: super::rendering::enumerate_graphics_adapters(),
            model_gpu: state.model_gpu.clone(),
            model_gpu_status: store
                .get::<crate::management::ActiveGraphicsStatus>(MODEL_GPU_STATUS)
                .ok()
                .flatten()
                .unwrap_or_default(),
            providers: providers::file_catalog(&store, providers::Kind::Model)?,
            motion_providers: providers::file_catalog(&store, providers::Kind::Motion)?,
            built_in_plugins: providers::built_in_catalog(&store)?,
            animation_directory,
            motion_names: state.motion_names(),
            companions: snapshot_companions(&store, state.companions),
            defaults: state.defaults,
            environment: state.environment,
            wander_area: state.wander_area,
            pause_processes: state.pause_processes,
            dance: store.get::<DancePlayback>(DANCE_PLAYBACK)?,
            dance_sessions: emotes::load_sessions(&store).unwrap_or_default(),
            emote_preview: emotes::load_preview(&store).unwrap_or_default(),
            emote_library: emotes::load_library(&store).unwrap_or_default(),
            emote_asset_statuses: emotes::load_library(&store)
                .map(|l| l.emotes.iter().map(emotes::compute_asset_status).collect())
                .unwrap_or_default(),
            rig: None,
            spring_presets: providers::secondary_motion_presets()?,
        };
        println!("{}", serde_json::to_string(&snapshot)?);
        return Ok(());
    }
    let mut store = Store::user()?;
    if matches!(request, Request::PickWanderArea) {
        if !host.capabilities().wander_area_picker {
            anyhow::bail!("Desktop area selection is not available on this host");
        }
        let paused = store.get::<bool>(OVERLAY_PAUSED)?.unwrap_or(false);
        store.set(OVERLAY_PAUSED, &true)?;
        let selection = host.pick_wander_area();
        store.set(OVERLAY_PAUSED, &paused)?;
        request = selection
            .map_err(anyhow::Error::msg)?
            .map_or(Request::Snapshot, |area| Request::SetWanderArea { area });
    }
    if let Request::SetWanderArea { area } = &request {
        ensure!(
            (160..=8192).contains(&area.width) && (180..=8192).contains(&area.height),
            "Choose an area between 160 × 180 and 8192 × 8192 logical pixels"
        );
        host.validate_wander_area(*area)?;
    }
    let providers = providers::file_catalog(&store, providers::Kind::Model)?;
    let motion_providers = providers::file_catalog(&store, providers::Kind::Motion)?;
    let mut rig_for_response = None;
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
            if settings.rig.mapping_overrides != previous.settings.rig.mapping_overrides {
                let mut rig = providers::rig_tree(
                    &previous.identity.provider,
                    Path::new(&previous.identity.model),
                    &store,
                )?;
                validate_effective_mappings(&rig, &settings.rig.mapping_overrides)?;
                rig.mapping_targets = canonical_mapping_targets();
                for node in &mut rig.nodes {
                    if let Some(mapping) = settings.rig.mapping_overrides.get(&node.id) {
                        node.canonical_id = mapping.clone();
                    }
                }
                rig_for_response = Some(rig);
            }
            if settings.wander_area != previous.settings.wander_area
                && let Some(area) = settings.wander_area
                && host.capabilities().desktop_session
            {
                host.validate_wander_area(area)?;
            }
        }
    }
    let is_render_mode_change = matches!(
        &request,
        Request::SetRenderMode { .. }
            | Request::SetRenderScale { .. }
            | Request::SetModelGpu { .. }
    );
    let explicit_start = matches!(
        &request,
        Request::Save { id: None, .. }
            | Request::SetRenderMode { .. }
            | Request::SetModelGpu { .. }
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
            let model_path = Path::new(&identity.model);
            if emotes::is_camera_only_pmx(model_path) {
                anyhow::bail!(
                    "This PMX file appears to be a camera rig, not a character model. Attach it in Emotes → Camera instead."
                );
            }
            providers::validate_model_import(&identity.provider, model_path, &store)?;
        }
    }
    if let Request::Save { identity, id: _ } = &mut request {
        let path = Path::new(&identity.model);
        if path.is_file() {
            identity.model = providers::retain_model_import(path)?
                .to_string_lossy()
                .into_owned();
        }
    }
    let removed_performer = match &request {
        Request::Remove { id }
        | Request::Update {
            id,
            enabled: Some(false),
            ..
        } => Some(id.clone()),
        _ => None,
    };
    let mut dance = handle_dance_control(&store, &request)?;
    let state = if matches!(&request, Request::Snapshot | Request::RigTree { .. }) {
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
                            scale_override: None,
                            canvas_position: None,
                            taskbar_placement: None,
                        });
                    }
                }
                Request::SetDragHitArea { mode } => state.drag_hit_area = mode,
                Request::SetRenderMode { mode } => state.render_mode = mode,
                Request::SetRenderScale { scale } => {
                    ensure!(
                        scale.is_finite() && (0.5..=1.5).contains(&scale),
                        "Render scale must be between 0.5 and 1.5"
                    );
                    state.render_scale = scale;
                }
                Request::SetModelGpu { adapter } => {
                    state.model_gpu = adapter
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("auto"));
                }
                Request::SetPaused { .. }
                | Request::DanceControl { .. }
                | Request::EmoteLibrary { .. }
                | Request::SetCharacterZDepth { .. } => {}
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
                Request::SetEnvironment { environment } => state.environment = environment,
                Request::SetPickingDebug { enabled } => state.environment.picking_debug = enabled,
                Request::ReleaseWindow { id } => {
                    let character = state
                        .companions
                        .iter_mut()
                        .find(|item| item.id == id)
                        .context("Character no longer exists")?;
                    character.taskbar_placement = None;
                    character.position_revision = character.position_revision.wrapping_add(1);
                }
                Request::ResetDefaults => {
                    let previous = &state.defaults;
                    state.defaults = SharedSettings {
                        wander_mode: previous.wander_mode,
                        dance_lock_x: previous.dance_lock_x,
                        dance_lock_y: previous.dance_lock_y,
                        dance_lock_z: previous.dance_lock_z,
                        ..default_settings().shared
                    };
                }
                Request::SyncCharacter { id } => {
                    let character = state
                        .companions
                        .iter_mut()
                        .find(|item| item.id == id)
                        .context("Character no longer exists")?;
                    character.overrides = Some(Overrides::default());
                    character.scale_override = None;
                }
                Request::SetCharacterScale { id, scale } => {
                    if let Some(scale) = scale {
                        ensure!(
                            (25..=200).contains(&scale.percent),
                            "Size must be between 25% and 200%"
                        );
                    }
                    let character = state
                        .companions
                        .iter_mut()
                        .find(|item| item.id == id)
                        .context("Character no longer exists")?;
                    character.scale_override = scale;
                }
                Request::SetWanderArea { area } => {
                    state.wander_area = Some(area);
                    state.defaults.wander_mode = crate::management::WanderMode::InArea;
                }
                Request::PickWanderArea => unreachable!("area picker request was resolved above"),
                Request::Update {
                    id,
                    enabled,
                    settings,
                    mut overrides,
                } => {
                    let item = state
                        .companions
                        .iter_mut()
                        .find(|item| item.id == id)
                        .context("Character no longer exists")?;
                    if let Some(next) = &mut overrides {
                        // Older shells can still edit size through the generic update.
                        if let Some(percent) = next.size.take()
                            && percent != item.settings.shared.size
                        {
                            item.scale_override = Some(crate::management::CharacterScale {
                                mode: item.settings.shared.scale_mode,
                                percent,
                            });
                        }
                        next.dance_lock_x = None;
                        next.dance_lock_y = None;
                        next.dance_lock_z = None;
                        next.wander_mode = None;
                        if item
                            .overrides
                            .as_ref()
                            .is_none_or(|current| !current.is_independent())
                            && next.resolve(&state.defaults) == state.defaults
                        {
                            *next = Overrides::default();
                        }
                    }
                    if let Some(settings) = settings {
                        validate_settings(&settings)?;
                        if let Some(overrides) = overrides.as_mut()
                            && overrides.is_independent()
                        {
                            overrides.materialize(&settings.shared);
                        }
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
                    if character.settings.shared.follow_cursor == follow {
                        return Ok(());
                    }
                    let overrides = character.overrides.get_or_insert_with(Overrides::default);
                    if !overrides.is_independent() {
                        *overrides = Overrides::snapshot(&character.settings.shared);
                    }
                    overrides.follow_cursor = Some(follow);
                }
                Request::SetCanvasPosition { id, position } => {
                    ensure!(
                        position.x.is_finite()
                            && position.y.is_finite()
                            && position.x.abs() <= 100_000.0
                            && position.y.abs() <= 100_000.0
                            && (-10.0..=10.0).contains(&position.z),
                        "Invalid canvas position"
                    );
                    let item = state
                        .companions
                        .iter_mut()
                        .find(|item| item.id == id)
                        .context("Character no longer exists")?;
                    item.canvas_position = Some(position);
                    item.taskbar_placement = None;
                    item.position_revision = item.position_revision.wrapping_add(1);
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
                    item.taskbar_placement = None;
                    item.canvas_position = None;
                    item.position_revision = item.position_revision.wrapping_add(1);
                }
                Request::Remove { id } => state.companions.retain(|item| item.id != id),
                Request::Snapshot
                | Request::DanceStatus
                | Request::CameraSample { .. }
                | Request::RootMotionReview { .. }
                | Request::RigTree { .. }
                | Request::Shutdown
                | Request::SetLanguage { .. } => {}
            }
            state.resolve();
            Ok(())
        })?
    };
    if let Some(id) = removed_performer {
        let mut sessions = emotes::load_sessions(&store)?;
        if emotes::detach_character_from_sessions(&mut sessions, &id) {
            emotes::save_sessions(&store, &sessions)?;
            dance = sessions.first().cloned();
        }
        if let Some(mut preview) = emotes::load_preview(&store)? {
            let count = preview.performers.len();
            preview
                .performers
                .retain(|performer| performer.character_id != id);
            if preview.performers.len() != count {
                emotes::save_preview(
                    &store,
                    &Some(preview).filter(|preview| !preview.performers.is_empty()),
                )?;
            }
        }
    }
    if std::env::var_os("DESKTOP_COMPANION_MANAGE_RENDERER").is_some()
        && host.capabilities().desktop_session
    {
        reconcile_renderers(&store, &state, host, is_render_mode_change, explicit_start)?;
    }
    let rig = if let Some(rig) = rig_for_response {
        Some(rig)
    } else {
        rig_character_id
            .as_deref()
            .map(|id| {
                let character = state
                    .companions
                    .iter()
                    .find(|character| character.id == id)
                    .context("Character no longer exists")?;
                let mut rig = providers::rig_tree(
                    &character.identity.provider,
                    Path::new(&character.identity.model),
                    &store,
                )?;
                rig.mapping_targets = canonical_mapping_targets();
                for node in &mut rig.nodes {
                    if let Some(mapping) = character.settings.rig.mapping_overrides.get(&node.id) {
                        node.canonical_id = mapping.clone();
                    }
                }
                if character.settings.shared.bone_assignment_policy
                    == crate::management::BoneAssignmentPolicy::Auto
                {
                    use crate::app::animation::secondary_auto::{self, Node};
                    let config = &character.settings.rig;
                    let candidates: Vec<_> = rig
                        .nodes
                        .iter()
                        .map(|node| Node {
                            id: &node.id,
                            name: &node.name,
                            parent: node.parent_id.as_deref(),
                            eligible: node.canonical_id.is_none()
                                && node.spring_default.is_none()
                                && !config.mapping_overrides.contains_key(&node.id),
                        })
                        .collect();
                    let mut groups = std::collections::BTreeMap::<
                        _,
                        crate::management::SpringGroupSettings,
                    >::new();
                    for edge in secondary_auto::detect(&candidates) {
                        if config.motion_owners.contains_key(&edge.node)
                            || config.bone_grouping.as_ref().is_some_and(|group| {
                                group.primary_group(&edge.node)
                                    != crate::management::DEFAULT_BONE_GROUP
                            })
                        {
                            continue;
                        }
                        let (id, name, preset) = edge.family.settings();
                        let Some(preset) = providers::secondary_motion_preset(preset) else {
                            continue;
                        };
                        let group = groups.entry(id).or_insert_with(|| {
                            crate::management::SpringGroupSettings {
                                id: id.into(),
                                name: name.into(),
                                node_ids: Vec::new(),
                                preset_id: preset.id,
                                enabled: true,
                                damping: preset.damping,
                                influence: 0.65,
                                gravity_scale: 1.0,
                                collision_enabled: true,
                                collision_scale: 1.0,
                            }
                        });
                        if !group.node_ids.contains(&edge.node) {
                            group.node_ids.push(edge.node);
                        }
                    }
                    rig.automatic_springs = groups.into_values().collect();
                }
                Ok::<_, anyhow::Error>(rig)
            })
            .transpose()?
    };
    let emote_library = emotes::load_library(&store)?;
    let emote_asset_statuses = emote_library
        .emotes
        .iter()
        .map(emotes::compute_asset_status)
        .collect();
    let dance_sessions = emotes::load_sessions(&store)?;
    let snapshot = Snapshot {
        renderer_status: renderer_status(&store, &state.companions)?,
        foot_plant_statuses: foot_plant_statuses(&store, &state.companions)?,
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        language: state.language,
        drag_hit_area: state.drag_hit_area,
        render_mode: state.render_mode,
        render_scale: if state.render_scale > 0.0 {
            state.render_scale
        } else {
            1.0
        },
        graphics_adapters: super::rendering::enumerate_graphics_adapters(),
        model_gpu: state.model_gpu.clone(),
        model_gpu_status: store
            .get::<crate::management::ActiveGraphicsStatus>(MODEL_GPU_STATUS)
            .ok()
            .flatten()
            .unwrap_or_default(),
        providers,
        motion_providers,
        built_in_plugins: providers::built_in_catalog(&store)?,
        animation_directory,
        motion_names: state.motion_names(),
        companions: snapshot_companions(&store, state.companions),
        defaults: state.defaults,
        environment: state.environment,
        wander_area: state.wander_area,
        pause_processes: state.pause_processes,
        dance,
        dance_sessions,
        emote_preview: emotes::load_preview(&store).unwrap_or_default(),
        emote_library,
        emote_asset_statuses,
        rig,
        spring_presets: providers::secondary_motion_presets()?,
    };
    println!("{}", serde_json::to_string(&snapshot)?);
    Ok(())
}

fn canonical_mapping_targets() -> Vec<String> {
    let mut targets: Vec<String> = companion_joints::CanonicalJoint::ALL
        .into_iter()
        .map(|joint| joint.as_str().to_owned())
        .collect();
    targets.extend(
        companion_joints::STANDARD_CHAIN_BASES
            .iter()
            .chain(companion_joints::EXTRA_CHAIN_BASES.iter())
            .map(|base| format!("{base}.0")),
    );
    targets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_projection_defaults_to_perspective_and_preserves_saved_orthographic() -> Result<()> {
        use crate::management::CameraProjection;

        let store = Store::open(Path::new(":memory:"))?;
        assert_eq!(
            environment(&store)?.camera_projection,
            CameraProjection::Perspective
        );

        let state: Configuration = serde_json::from_value(serde_json::json!({
            "next_id": 1, "companions": [], "environment": {"alwaysOnTop": true}
        }))?;
        assert_eq!(
            state.environment.camera_projection,
            CameraProjection::Perspective
        );

        let state: Configuration = serde_json::from_value(serde_json::json!({
            "next_id": 1, "companions": [], "environment": {"cameraProjection": "orthographic"}
        }))?;
        store.set(STATE, &state)?;
        assert_eq!(
            environment(&store)?.camera_projection,
            CameraProjection::Orthographic
        );
        Ok(())
    }

    #[test]
    fn stage_performance_carries_preset_when_slot_depth_is_zero() -> Result<()> {
        use crate::management::{FormationPreset, PlacementMode};

        let mut store = Store::open(Path::new(":memory:"))?;
        let state: Configuration = serde_json::from_value(serde_json::json!({
            "next_id": 2,
            "companions": [{
                "id": "1", "name": "A", "model": "a.vrm", "provider": "vrm", "enabled": true,
                "settings": {"roamingWidth": 1920, "roamingHeight": 1080,
                    "debugIk": false, "debugSkeleton": false, "debugGaze": false},
                "overrides": {}
            }]
        }))?;
        store.set(STATE, &state)?;
        let mut emote = EmoteDefinition {
            id: "stage-test".into(),
            name: "Stage test".into(),
            shared_motion_path: Some("motion.vmd".into()),
            formation: FormationPreset::Circle,
            ..Default::default()
        };
        handle_emote_library(
            &mut store,
            &EmoteLibraryCommand::Save {
                emote: emote.clone(),
            },
        )?;
        let request = Request::DanceControl {
            character_id: "1".into(),
            command: DanceCommand::StartPerformance {
                emote_id: emote.id.clone(),
                character_ids: vec!["1".into()],
                slot_assignments: Default::default(),
                placement_mode: PlacementMode::Automatic,
                preview_only: true,
            },
        };
        let active = handle_dance_control(&store, &request)?.expect("performance started");
        assert_eq!(active.formation, FormationPreset::Circle);
        assert_eq!(active.performers[0].offset_z, 0.0);
        assert_eq!(
            emotes::load_sessions(&store)?[0].formation,
            FormationPreset::Circle
        );

        emote.formation = FormationPreset::None;
        handle_emote_library(&mut store, &EmoteLibraryCommand::Save { emote })?;
        assert_eq!(
            emotes::load_sessions(&store)?[0].formation,
            FormationPreset::None
        );
        Ok(())
    }

    #[test]
    fn legacy_taskbar_playlist_migrates_to_lay() {
        let legacy = Playlist {
            clips: vec!["/poses/window-lay.vrma".into()],
            weights: vec![4],
            names: vec!["Lean".into()],
        };
        let mut state = Configuration {
            defaults: SharedSettings {
                taskbar_playlist: legacy.clone(),
                ..SharedSettings::default()
            },
            ..Configuration::default()
        };
        state.resolve();
        assert_eq!(state.defaults.lay_playlist.clips, legacy.clips);
        assert_eq!(state.defaults.lay_playlist.weights, legacy.weights);
        assert_eq!(state.defaults.lay_playlist.names, legacy.names);
        assert!(state.defaults.taskbar_playlist.clips.is_empty());
    }

    #[test]
    fn stopping_a_dance_clears_the_shared_playback_state() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let dance = DancePlayback {
            session_id: "sess-1".into(),
            emote_id: None,
            emote_name: None,
            character_id: "1".into(),
            audio_owner_id: "1".into(),
            clip: "dance.vrma".into(),
            assignments: std::collections::BTreeMap::from([("1".into(), "dance.vrma".into())]),
            performers: Vec::new(),
            playing: true,
            position_seconds: 1.0,
            duration_seconds: 10.0,
            speed: 1.0,
            looping: false,
            motion_loop: false,
            audio_loop: false,
            end_behavior: EndBehavior::ReturnToIdle,
            root_motion: RootMotionSettings::default(),
            placement_mode: crate::management::PlacementMode::Automatic,
            formation: crate::management::FormationPreset::None,
            volume: 0.8,
            emote_volume: 1.0,
            audio_path: None,
            audio_offset_ms: 0,
            has_audio: false,
            anchor_monotonic_ms: emotes::monotonic_now_ms(),
            updated_unix_ms: now_unix_ms(),
            camera_enabled: false,
            camera_motion_path: None,
            camera_rig_path: None,
            camera_scale: 1.0,
            camera_framing: Default::default(),
            camera_fov_deg: crate::management::EMOTE_CAMERA_DEFAULT_FOV_DEG,
            camera_settings: None,
            hold_at_end: false,
            preview_only: false,
        };
        store.set(DANCE_PLAYBACK, &Some(dance)).unwrap();
        let request = Request::DanceControl {
            character_id: "1".into(),
            command: DanceCommand::Stop { session_id: None },
        };

        assert!(handle_dance_control(&store, &request).unwrap().is_none());
        assert!(
            store
                .get::<DancePlayback>(DANCE_PLAYBACK)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn sitting_characters_cannot_play_and_unload_active_dance() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let mut config = Configuration {
            companions: vec![
                Character {
                    id: "1".into(),
                    identity: crate::management::CharacterIdentity {
                        name: "Marche".into(),
                        model: "model.vrm".into(),
                        provider: "vrm".into(),
                    },
                    enabled: true,
                    overrides: Default::default(),
                    settings: default_settings(),
                    position_revision: 0,
                    scale_override: None,
                    canvas_position: None,
                    taskbar_placement: Some(crate::management::TaskbarPlacement {
                        x: 100,
                        y: 100,
                        window: Some("win-1".into()),
                        window_offset: None,
                        panel: None,
                        support_edge: false,
                    }),
                },
                Character {
                    id: "2".into(),
                    identity: crate::management::CharacterIdentity {
                        name: "Other".into(),
                        model: "model2.vrm".into(),
                        provider: "vrm".into(),
                    },
                    enabled: true,
                    overrides: Default::default(),
                    settings: default_settings(),
                    position_revision: 0,
                    scale_override: None,
                    canvas_position: None,
                    taskbar_placement: None,
                },
            ],
            ..Default::default()
        };
        config.resolve();
        store.set(STATE, &config).unwrap();

        let blocked_play = Request::DanceControl {
            character_id: "1".into(),
            command: DanceCommand::Play {
                clip: "dance.vrma".into(),
            },
        };
        assert!(
            handle_dance_control(&store, &blocked_play)
                .unwrap()
                .is_none()
        );

        let play_all = Request::DanceControl {
            character_id: "1".into(),
            command: DanceCommand::PlayAll {
                assignments: std::collections::BTreeMap::from([
                    ("1".into(), "dance1.vrma".into()),
                    ("2".into(), "dance2.vrma".into()),
                ]),
            },
        };
        let active = handle_dance_control(&store, &play_all).unwrap().unwrap();
        assert_eq!(active.character_id, "2");
        assert!(!active.assignments.contains_key("1"));

        config.companions[1].taskbar_placement = Some(crate::management::TaskbarPlacement {
            x: 200,
            y: 200,
            window: Some("win-2".into()),
            window_offset: None,
            panel: None,
            support_edge: false,
        });
        let mut current = Some(active);
        assert!(reconcile_dance_with_sitting(&config, &mut current));
        assert!(current.is_none());
    }

    #[test]
    fn rig_settings_accept_stable_node_ids_and_reject_malformed_references() {
        let mut settings = default_settings();
        settings
            .rig
            .spring_groups
            .push(crate::management::SpringGroupSettings {
                id: "cape".into(),
                name: "Cape".into(),
                node_ids: vec!["n:4".into(), "n:5".into()],
                preset_id: "standard.cape".into(),
                enabled: true,
                influence: 0.8,
                damping: 0.4,
                gravity_scale: 1.0,
                collision_enabled: true,
                collision_scale: 1.0,
            });
        assert!(validate_settings(&settings).is_ok());
        settings.rig.spring_groups[0].node_ids[1] = "bone:5".into();
        assert!(validate_settings(&settings).is_err());
    }

    #[test]
    fn motion_ownership_can_precede_physics_tuning_for_an_organization_group() {
        let mut settings = default_settings();
        settings.rig.organization = Some(crate::management::BoneOrganization {
            groups: vec![crate::management::OrganizationGroup {
                id: "hair".into(),
                name: "Hair".into(),
            }],
            assignments: [("n:4".into(), "hair".into())].into_iter().collect(),
        });
        settings
            .rig
            .motion_owners
            .insert("n:4".into(), "hair".into());
        assert!(validate_settings(&settings).is_ok());
        settings
            .rig
            .motion_owners
            .insert("n:4".into(), "missing".into());
        assert!(validate_settings(&settings).is_err());
    }

    #[test]
    fn manual_mapping_accepts_canonical_and_chain_targets_but_rejects_custom_targets() {
        let mut settings = default_settings();
        settings
            .rig
            .mapping_overrides
            .insert("n:4".into(), Some("Hips".into()));
        assert!(validate_settings(&settings).is_ok());
        settings
            .rig
            .mapping_overrides
            .insert("n:4".into(), Some("Tail.0".into()));
        assert!(validate_settings(&settings).is_ok());
        settings
            .rig
            .mapping_overrides
            .insert("n:5".into(), Some("Tail.0".into()));
        assert!(validate_settings(&settings).is_err());
        settings.rig.mapping_overrides.remove("n:5");
        settings
            .rig
            .mapping_overrides
            .insert("n:5".into(), Some("Tail.Left.0".into()));
        assert!(validate_settings(&settings).is_ok());
        settings
            .rig
            .mapping_overrides
            .insert("n:5".into(), Some("randomName.0".into()));
        assert!(validate_settings(&settings).is_err());
        settings.rig.mapping_overrides.remove("n:5");
        settings
            .rig
            .mapping_overrides
            .insert("n:4".into(), Some("randomName".into()));
        assert!(validate_settings(&settings).is_err());
        settings
            .rig
            .mapping_overrides
            .insert("n:4".into(), Some("Hips".into()));
        settings
            .rig
            .mapping_overrides
            .insert("n:5".into(), Some("Hips".into()));
        assert!(validate_settings(&settings).is_err());
        settings.rig.mapping_overrides.remove("n:5");
        settings.rig.mapping_overrides.insert("n:4".into(), None);
        assert!(validate_settings(&settings).is_ok());
    }

    #[test]
    fn manual_mapping_conflicts_with_an_automatically_inferred_target_are_rejected() {
        let rig = crate::management::RigSnapshot {
            automatic_springs: Vec::new(),
            mapping_targets: vec![],
            append_constraints_count: 0,
            cycle_diagnostics: 0,
            physics_summary: None,
            nodes: vec![
                crate::management::RigNodeSnapshot {
                    id: "n:1".into(),
                    name: "hips".into(),
                    parent_id: None,
                    canonical_id: Some("Hips".into()),
                    depth: 0,
                    spring_default: None,
                },
                crate::management::RigNodeSnapshot {
                    id: "n:2".into(),
                    name: "pelvis".into(),
                    parent_id: None,
                    canonical_id: None,
                    depth: 0,
                    spring_default: None,
                },
            ],
        };
        let overrides = [("n:2".into(), Some("Hips".into()))].into_iter().collect();
        assert!(validate_effective_mappings(&rig, &overrides).is_err());
        let overrides = [("n:2".into(), Some("Spine".into()))].into_iter().collect();
        assert!(validate_effective_mappings(&rig, &overrides).is_ok());
        let overrides = [("n:1".into(), None), ("n:2".into(), Some("Hips".into()))]
            .into_iter()
            .collect();
        assert!(validate_effective_mappings(&rig, &overrides).is_ok());
    }

    #[test]
    fn legacy_overlap_migrates_to_exclusive_organization_and_independent_collision_filter() {
        let mut state: Configuration = serde_json::from_value(serde_json::json!({
            "language":"en", "next_id":1, "companions":[{"id":"1","name":"A","model":"a.vrm","provider":"vrm","enabled":true,
              "settings":{"roamingWidth":1920,"roamingHeight":1080,"debugIk":false,"debugSkeleton":false,"debugGaze":false,"rig":{"springGroups":[
                {"id":"cape","name":"Cape","nodeIds":["n:1","n:2"],"presetId":"standard.cape","enabled":true,"influence":1.0,"damping":0.4,"gravityScale":1.0},
                {"id":"hair","name":"Hair","nodeIds":["n:2","n:3"],"presetId":"standard.hair","enabled":true,"influence":1.0,"damping":0.4,"gravityScale":1.0}
              ]}}
            }]
        })).unwrap();
        state.resolve();
        let rig = &state.companions[0].settings.rig;
        let organization = rig.organization.as_ref().unwrap();
        assert_eq!(
            organization.assignments.get("n:2").map(String::as_str),
            Some("hair")
        );
        assert_eq!(
            organization.assignments.get("n:1").map(String::as_str),
            Some("cape")
        );
        assert_eq!(
            rig.motion_owners.get("n:2").map(String::as_str),
            Some("hair")
        );
        let filter = rig.collision_filter.as_ref().unwrap();
        assert!(filter.groups.iter().any(|group| group.auto_humanoid));
        assert!(
            filter
                .collisions
                .iter()
                .any(|pair| pair.first == "cape" && pair.second == "hair")
        );
        assert!(
            filter
                .groups
                .iter()
                .find(|group| group.id == "cape")
                .unwrap()
                .node_ids
                .contains(&"n:2".into())
        );
    }

    #[test]
    fn legacy_partial_overrides_become_independent_snapshots_and_empty_overrides_inherit() {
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
        inherited.settings.shared = state.defaults.clone();
        inherited.overrides = Some(Overrides::default());
        state.companions.push(inherited);
        state.defaults.idle_playlist.clips = vec!["one.vrma".into(), "two.vrma".into()];
        state.defaults.walk_playlist.clips = vec!["walk.vrma".into()];
        state.resolve();

        let custom = &state.companions[0].settings;
        assert_eq!(custom.shared.idle_playlist.clips, ["personal.vrma"]);
        assert_eq!(custom.shared.walk_playlist.clips, ["walk.vrma"]);
        assert_eq!(custom.wander_area.unwrap().x, 10);
        assert_eq!(custom.shared.size, 120);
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

        assert!(
            state.companions[0]
                .overrides
                .as_ref()
                .unwrap()
                .idle_playlist
                .is_some()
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
                .is_some()
        );
    }

    #[test]
    fn sync_survives_non_factory_defaults_and_reload() {
        let mut state: Configuration = serde_json::from_value(serde_json::json!({
            "next_id": 2,
            "defaults": {"size": 150, "footIk": true, "wanderMode": "inArea"},
            "companions": [{
                "id": "1", "name": "A", "model": "a.vrm", "provider": "vrm", "enabled": true,
                "settings": {"size": 125, "roamingWidth": 1920, "roamingHeight": 1080,
                    "debugIk": true, "debugSkeleton": false, "debugGaze": false},
                "overrides": {"size": 125, "wanderMode": "offScreen"}
            }]
        }))
        .unwrap();

        state.resolve();
        assert_eq!(state.companions[0].settings.shared.size, 125);
        assert_eq!(
            state.companions[0].settings.shared.wander_mode,
            state.defaults.wander_mode
        );
        state.companions[0].overrides = Some(Overrides::default());
        state.companions[0].scale_override = None;
        state.resolve();
        assert_eq!(state.companions[0].settings.shared.size, 150);
        assert!(state.companions[0].settings.debug_ik);

        let mut restored: Configuration =
            serde_json::from_value(serde_json::to_value(state).unwrap()).unwrap();
        restored.defaults.size = 100;
        restored.defaults.foot_ik = false;
        restored.resolve();
        let synced = &restored.companions[0];
        assert_eq!(synced.settings.shared.size, 100);
        assert!(!synced.settings.shared.foot_ik);
        assert!(!synced.overrides.as_ref().unwrap().is_independent());
        assert!(synced.settings.debug_ik);
    }

    #[test]
    fn character_scaling_migrates_legacy_size_without_freezing_behavior() -> Result<()> {
        use crate::management::{CharacterScale, ScaleMode};
        let mut state: Configuration = serde_json::from_value(serde_json::json!({
            "next_id": 3,
            "defaults": {"size": 150},
            "companions": [{
                "id": "1", "name": "Legacy", "model": "a.vrm", "provider": "vrm", "enabled": true,
                "settings": {"size": 125, "roamingWidth": 1920, "roamingHeight": 1080,
                    "debugIk": false, "debugSkeleton": false, "debugGaze": false},
                "overrides": {"size": 125}
            }, {
                "id": "2", "name": "Local behavior", "model": "b.vrm", "provider": "vrm", "enabled": true,
                "settings": {"roamingWidth": 1920, "roamingHeight": 1080,
                    "debugIk": false, "debugSkeleton": false, "debugGaze": false},
                "overrides": {"followCursor": true}
            }]
        }))?;
        state.resolve();
        assert_eq!(state.companions[0].settings.shared.size, 125);
        assert_eq!(
            state.companions[0].settings.shared.scale_mode,
            ScaleMode::FitToHeight
        );
        assert!(
            !state.companions[0]
                .overrides
                .as_ref()
                .unwrap()
                .is_independent()
        );
        assert_eq!(state.companions[1].settings.shared.size, 150);

        state.defaults.scale_mode = ScaleMode::ModelScale;
        state.defaults.size = 170;
        state.defaults.foot_ik = true;
        state.resolve();
        assert_eq!(state.companions[0].settings.shared.size, 125);
        assert!(state.companions[0].settings.shared.foot_ik);
        assert_eq!(state.companions[1].settings.shared.size, 170);
        assert_eq!(
            state.companions[1].settings.shared.scale_mode,
            ScaleMode::ModelScale
        );
        assert!(state.companions[1].settings.shared.follow_cursor);

        let first = &mut state.companions[0];
        first.scale_override = Some(CharacterScale {
            mode: ScaleMode::ModelScale,
            percent: 137,
        });
        let mut reloaded: Configuration = serde_json::from_value(serde_json::to_value(state)?)?;
        reloaded.resolve();
        assert_eq!(reloaded.companions[0].settings.shared.size, 137);
        reloaded.companions[1].scale_override = Some(CharacterScale {
            mode: ScaleMode::FitToHeight,
            percent: 135,
        });
        reloaded.resolve();
        assert_eq!(reloaded.companions[1].settings.shared.size, 135);
        reloaded.companions[1].scale_override = None;
        reloaded.resolve();
        assert_eq!(reloaded.companions[1].settings.shared.size, 170);
        assert!(reloaded.companions[1].settings.shared.follow_cursor);
        Ok(())
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn both_renderer_modes_read_the_same_environment_boundary() {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::open(&directory.path().join("state.sqlite")).unwrap();
        let state: Configuration = serde_json::from_value(serde_json::json!({
            "next_id": 3,
            "defaults": {"wanderMode": "inArea"},
            "wander_area": {"x": 140, "y": 100, "width": 640, "height": 420},
            "companions": [{
                "id": "1", "name": "Synced", "model": "a.vrm", "provider": "vrm", "enabled": true,
                "settings": {"roamingWidth": 1920, "roamingHeight": 1080,
                    "debugIk": false, "debugSkeleton": false, "debugGaze": false},
                "overrides": {}
            }, {
                "id": "2", "name": "Independent", "model": "b.vrm", "provider": "vrm", "enabled": true,
                "settings": {"roamingWidth": 1920, "roamingHeight": 1080,
                    "debugIk": false, "debugSkeleton": false, "debugGaze": false,
                    "wanderArea": {"x": 10, "y": 20, "width": 360, "height": 280}},
                "overrides": {"size": 125, "wanderMode": "offScreen"}
            }]
        })).unwrap();
        store.set(STATE, &state).unwrap();
        let (characters, _, _) = active_world(&store).unwrap();
        assert_eq!(characters.len(), 2);
        for actor in characters {
            let (single, _) = active_character(&store, &actor.id).unwrap();
            let single = single.unwrap();
            for settings in [&actor.settings, &single.settings] {
                assert_eq!(settings.wander_area.unwrap().x, 140);
                assert_eq!(settings.wander_area.unwrap().width, 640);
                assert_eq!(
                    settings.shared.wander_mode,
                    crate::management::WanderMode::InArea
                );
            }
            assert_eq!(actor.overrides.unwrap().is_independent(), actor.id == "2");
        }
    }

    #[test]
    fn emotes_axis_constraints_are_global_and_ignore_legacy_character_overrides() {
        let mut state: Configuration = serde_json::from_value(serde_json::json!({
            "next_id": 2,
            "defaults": {"danceLockX": true, "danceLockY": false, "danceLockZ": true},
            "companions": [{
                "id": "1", "name": "A", "model": "a.vrm", "provider": "vrm", "enabled": true,
                "settings": {"roamingWidth": 1920, "roamingHeight": 1080, "debugIk": false,
                    "debugSkeleton": false, "debugGaze": false,
                    "danceLockX": false, "danceLockY": true, "danceLockZ": false},
                "overrides": {"danceLockX": false, "danceLockY": true, "danceLockZ": false,
                    "size": 125, "behavior": "idle"}
            }]
        }))
        .unwrap();

        state.resolve();
        let character = &state.companions[0];
        assert!(character.settings.shared.dance_lock_x);
        assert!(!character.settings.shared.dance_lock_y);
        assert!(character.settings.shared.dance_lock_z);
        let serialized = serde_json::to_value(character).unwrap();
        let overrides = serialized.get("overrides").unwrap();
        assert!(overrides.get("danceLockX").is_none());
        assert!(overrides.get("danceLockY").is_none());
        assert!(overrides.get("danceLockZ").is_none());
    }

    #[test]
    fn save_resets_offsets_for_default_layout() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut store = Store::open(&dir.path().join("state.sqlite"))?;
        let preview = crate::management::EmotePreviewState {
            emote_id: "e1".into(),
            formation: crate::management::FormationPreset::Line,
            spacing_percent: 100.0,
            placement_mode: crate::management::PlacementMode::Automatic,
            performers: vec![crate::management::ActivePerformer {
                character_id: "c1".into(),
                slot_id: None,
                slot_label: None,
                motion_path: "a.vmd".into(),
                timing_offset_ms: 0,
                pre_start: crate::management::PreStartBehavior::HoldFirstPose,
                offset_x: 1.5,
                offset_y: 0.25,
                offset_z: -0.75,
                yaw_degrees: 30.0,
            }],
        };
        emotes::save_preview(&store, &Some(preview))?;
        let emote = EmoteDefinition {
            id: "e1".into(),
            name: "Reset".into(),
            formation: crate::management::FormationPreset::None,
            ..Default::default()
        };
        handle_emote_library(&mut store, &EmoteLibraryCommand::Save { emote })?;
        let updated = emotes::load_preview(&store)?.expect("preview preserved");
        assert_eq!(updated.performers[0].offset_x, 0.0);
        assert_eq!(updated.performers[0].offset_y, 0.0);
        assert_eq!(updated.performers[0].offset_z, 0.0);
        assert_eq!(updated.performers[0].yaw_degrees, 0.0);
        Ok(())
    }

    #[test]
    fn replacing_fixed_performers_preserves_the_running_session() -> Result<()> {
        use crate::management::{PerformerMode, PerformerSlotDefinition, PlacementMode};

        let mut store = Store::open(Path::new(":memory:"))?;
        let companions = ["1", "2"].map(|id| {
            serde_json::json!({
                "id": id, "name": id, "model": "a.vrm", "provider": "vrm", "enabled": true,
                "settings": {"roamingWidth": 1920, "roamingHeight": 1080,
                    "debugIk": false, "debugSkeleton": false, "debugGaze": false},
                "overrides": {}
            })
        });
        let state: Configuration =
            serde_json::from_value(serde_json::json!({ "next_id": 3, "companions": companions }))?;
        store.set(STATE, &state)?;
        let emote = EmoteDefinition {
            id: "fixed-test".into(),
            name: "Fixed test".into(),
            shared_motion_path: Some("motion.vmd".into()),
            performer_mode: PerformerMode::FixedSlots,
            slots: vec![PerformerSlotDefinition {
                id: "lead".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        handle_emote_library(
            &mut store,
            &EmoteLibraryCommand::Save {
                emote: emote.clone(),
            },
        )?;
        let command = |command| Request::DanceControl {
            character_id: String::new(),
            command,
        };
        let started = handle_dance_control(
            &store,
            &command(DanceCommand::StartPerformance {
                emote_id: emote.id,
                character_ids: vec!["1".into()],
                slot_assignments: [("1".into(), "lead".into())].into(),
                placement_mode: PlacementMode::Automatic,
                preview_only: false,
            }),
        )?
        .context("performance started")?;

        let updated = handle_dance_control(
            &store,
            &command(DanceCommand::SetPerformers {
                session_id: started.session_id.clone(),
                character_ids: vec!["2".into(), "1".into()],
                slot_assignments: [("2".into(), "lead".into())].into(),
            }),
        )?
        .context("performance continued")?;
        assert_eq!(updated.session_id, started.session_id);
        assert_eq!(updated.anchor_monotonic_ms, started.anchor_monotonic_ms);
        assert_eq!(updated.audio_owner_id, "2");
        assert_eq!(updated.performers.len(), 1);
        assert!(emotes::session_for_character(std::slice::from_ref(&updated), "1").is_none());
        assert!(emotes::session_for_character(&[updated], "2").is_some());
        Ok(())
    }

    #[test]
    fn seek_pause_resume_preserves_monotonic_position() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Store::open(&dir.path().join("state.sqlite"))?;
        let session = DancePlayback {
            session_id: "s1".into(),
            emote_id: Some("e1".into()),
            emote_name: Some("Test".into()),
            character_id: "c1".into(),
            audio_owner_id: "c1".into(),
            clip: "a.vmd".into(),
            assignments: std::collections::BTreeMap::from([("c1".into(), "a.vmd".into())]),
            performers: Vec::new(),
            playing: true,
            position_seconds: 0.0,
            duration_seconds: 120.0,
            speed: 1.0,
            looping: false,
            motion_loop: false,
            audio_loop: false,
            end_behavior: EndBehavior::ReturnToIdle,
            root_motion: RootMotionSettings::default(),
            placement_mode: crate::management::PlacementMode::Automatic,
            formation: crate::management::FormationPreset::None,
            volume: 0.8,
            emote_volume: 1.0,
            audio_path: None,
            audio_offset_ms: 0,
            has_audio: false,
            anchor_monotonic_ms: emotes::monotonic_now_ms(),
            updated_unix_ms: now_unix_ms(),
            camera_enabled: false,
            camera_motion_path: None,
            camera_rig_path: None,
            camera_scale: 1.0,
            camera_framing: Default::default(),
            camera_fov_deg: crate::management::EMOTE_CAMERA_DEFAULT_FOV_DEG,
            camera_settings: None,
            hold_at_end: false,
            preview_only: false,
        };
        emotes::save_sessions(&store, &[session])?;
        let req_seek = Request::DanceControl {
            character_id: "c1".into(),
            command: DanceCommand::Seek {
                session_id: Some("s1".into()),
                seconds: 42.5,
            },
        };
        let after_seek = handle_dance_control(&store, &req_seek)?.expect("active session");
        assert!((after_seek.position_seconds - 42.5).abs() < 1e-6);

        let req_pause = Request::DanceControl {
            character_id: "c1".into(),
            command: DanceCommand::Pause {
                session_id: Some("s1".into()),
            },
        };
        let after_pause = handle_dance_control(&store, &req_pause)?.expect("paused session");
        assert!(!after_pause.playing);
        assert!(after_pause.position_seconds >= 42.5);

        let req_stop = Request::DanceControl {
            character_id: "c1".into(),
            command: DanceCommand::Stop {
                session_id: Some("s1".into()),
            },
        };
        assert!(handle_dance_control(&store, &req_stop)?.is_none());
        Ok(())
    }

    struct FakeHost {
        capabilities: crate::host_api::HostCapabilities,
        events: std::cell::RefCell<Vec<String>>,
        fail_start: bool,
    }

    impl crate::host_api::HostControl for FakeHost {
        fn capabilities(&self) -> crate::host_api::HostCapabilities {
            self.capabilities
        }

        fn stop_managed(&self) -> Result<()> {
            self.events.borrow_mut().push("stop".into());
            Ok(())
        }

        fn start_managed(&self, id: &str) -> Result<()> {
            self.events.borrow_mut().push(format!("start:{id}"));
            if self.fail_start {
                anyhow::bail!("simulated start failure");
            }
            Ok(())
        }

        fn start_shared_world(&self) -> Result<()> {
            self.events.borrow_mut().push("start_shared".into());
            if self.fail_start {
                anyhow::bail!("simulated shared failure");
            }
            Ok(())
        }

        fn pick_wander_area(&self) -> Result<Option<WanderArea>, String> {
            self.events.borrow_mut().push("pick".into());
            Ok(None)
        }

        fn validate_wander_area(&self, _area: WanderArea) -> Result<()> {
            self.events.borrow_mut().push("validate".into());
            Ok(())
        }
    }

    #[test]
    fn reconcile_renderers_uses_injected_host_port_and_records_failures() -> Result<()> {
        let store = Store::open(Path::new(":memory:"))?;
        let mut state = Configuration::default();
        state.companions.push(Character {
            id: "c1".into(),
            identity: crate::management::CharacterIdentity {
                name: "Demo".into(),
                model: "demo.vrm".into(),
                provider: "vrm".into(),
            },
            enabled: true,
            overrides: Default::default(),
            settings: default_settings(),
            position_revision: 0,
            scale_override: None,
            canvas_position: None,
            taskbar_placement: None,
        });
        state.render_mode = crate::management::RenderMode::PerCharacter;

        let fake = FakeHost {
            capabilities: crate::host_api::HostCapabilities {
                desktop_session: true,
                ..Default::default()
            },
            events: std::cell::RefCell::new(Vec::new()),
            fail_start: true,
        };
        reconcile_renderers(&store, &state, &fake, true, true)?;
        assert_eq!(fake.events.borrow().as_slice(), &["stop", "start:c1"]);
        let status = store.get::<String>(&character_key(RENDERER_STATUS, "c1"))?;
        assert!(
            status
                .as_deref()
                .is_some_and(|s| s.starts_with("Could not start Demo:"))
        );

        fake.events.borrow_mut().clear();
        reconcile_renderers(&store, &state, &fake, false, false)?;
        assert!(
            fake.events.borrow().is_empty(),
            "non-explicit call should not retry failed start"
        );

        state.render_mode = crate::management::RenderMode::SharedWorld;
        state.companions[0].enabled = false;
        reconcile_renderers(&store, &state, &fake, false, false)?;
        assert_eq!(fake.events.borrow().as_slice(), &["stop"]);
        Ok(())
    }
}
