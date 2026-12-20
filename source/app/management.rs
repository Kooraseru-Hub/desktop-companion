//! App-wide setup and provider-backed character configuration, independent of native windows.

use super::{content::providers, preferences::Store};
use crate::management::{
    BUNDLED_IDLE, BUNDLED_WALK, Character, CharacterSettings, DanceCommand, DancePlayback,
    DragHitArea, Language, Overrides, Playlist, Request, SharedSettings, Snapshot, TaskbarPlacement, WanderArea,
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
            let mut assignments = std::collections::BTreeMap::new();
            assignments.insert(character_id.clone(), clip.clone());
            current = Some(DancePlayback {
                character_id: character_id.clone(),
                clip: clip.clone(),
                assignments,
                playing: true,
                position_seconds: 0.0,
                duration_seconds,
                volume,
                has_audio,
                updated_unix_ms: now,
            });
        }
        DanceCommand::PlayAll { assignments } => {
            let Some((lead_id, lead_clip)) = assignments.iter().next() else {
                current = None;
                store.set(DANCE_PLAYBACK, &current)?;
                return Ok(current);
            };
            let mut duration_seconds = 0.0_f64;
            let mut has_audio = false;
            for clip in assignments.values() {
                let clip_path = Path::new(clip);
                let dur = super::content::motions::duration_seconds(clip_path)
                    .unwrap_or_else(|| {
                        providers::motion_asset(clip_path, store)
                            .map_or(10.0, |c| c.duration)
                    }) as f64;
                duration_seconds = duration_seconds.max(dur);
                if super::content::motions::audio_path(clip_path).is_some() {
                    has_audio = true;
                }
            }
            let volume = current.as_ref().map_or(0.8, |c| c.volume);
            current = Some(DancePlayback {
                character_id: lead_id.clone(),
                clip: lead_clip.clone(),
                assignments: assignments.clone(),
                playing: true,
                position_seconds: 0.0,
                duration_seconds: duration_seconds.max(1.0),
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
    store.update::<Configuration>(STATE, |state| {
        state.resolve();
        let character = state.companions.iter_mut().find(|character| character.id == id)
            .context("Character no longer exists")?;
        character.taskbar_placement = placement;
        character.position_revision = character.position_revision.wrapping_add(1);
        Ok(())
    })?;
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
        if self.defaults.lay_playlist.clips.is_empty() && !self.defaults.taskbar_playlist.clips.is_empty() {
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
            if settings.shared.lay_playlist.clips.is_empty() && !settings.shared.taskbar_playlist.clips.is_empty() {
                settings.shared.lay_playlist = std::mem::take(&mut settings.shared.taskbar_playlist);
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
                    organization.groups.extend(legacy.groups.iter().filter(|g| !g.auto_humanoid).map(|g| {
                        crate::management::OrganizationGroup { id: g.id.clone(), name: g.name.clone() }
                    }));
                    for group in &legacy.groups {
                        if group.auto_humanoid { continue; }
                        for node in &group.node_ids {
                            let owner = legacy.primary.get(node).unwrap_or(&group.id);
                            organization.assignments.insert(node.clone(), owner.clone());
                        }
                    }
                }
                settings.rig.organization = Some(organization);
            }
            if settings.rig.motion_owners.is_empty() {
                if let Some(grouping) = &settings.rig.bone_grouping {
                    settings.rig.motion_owners = grouping.primary.clone();
                }
            }
            if settings.rig.collision_filter.is_none() {
                settings.rig.collision_filter = Some(settings.rig.bone_grouping.as_ref().map_or_else(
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
            let independent = overrides.is_independent();
            settings.shared = overrides.resolve(&self.defaults);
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
                companion_joints::JointId::parse(value).ok().map(|joint| joint.to_string())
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
        targets.entry(target).or_insert_with(|| (node.id.clone(), explicitly_mapped));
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
        ensure!(nodes.len() <= 4096 && nodes.iter().all(|id| valid_node_id(id)), "Invalid selected bones");
    }
    if let Some(grouping) = &settings.rig.bone_grouping {
        use crate::management::DEFAULT_BONE_GROUP;
        ensure!(grouping.groups.len() <= 65 && grouping.primary.len() <= 4096, "Too many bone groups or assignments");
        let mut ids = std::collections::HashSet::new();
        ids.insert(DEFAULT_BONE_GROUP);
        let mut count = 0_usize;
        for group in &grouping.groups {
            ensure!(!group.id.trim().is_empty() && group.id.len() <= 96 && ids.insert(&group.id), "Invalid or duplicate bone group ID");
            ensure!(!group.name.trim().is_empty() && group.name.len() <= 128, "Invalid bone group name");
            ensure!(!group.auto_humanoid || group.node_ids.is_empty(), "Automatic body groups cannot contain explicit bone IDs");
            count = count.saturating_add(group.node_ids.len());
            let mut nodes = std::collections::HashSet::new();
            ensure!(count <= 4096 && group.node_ids.iter().all(|id| valid_node_id(id) && nodes.insert(id)), "Invalid or excessive bone group membership");
        }
        for (node, group) in &grouping.primary {
            ensure!(valid_node_id(node) && ids.contains(group.as_str()), "Invalid primary bone group");
            ensure!(group == DEFAULT_BONE_GROUP || grouping.groups.iter().any(|g| g.id == *group && g.node_ids.contains(node)), "Primary bone group must contain the bone");
        }
        let mut pairs = std::collections::HashSet::new();
        for pair in &grouping.collisions {
            ensure!(ids.contains(pair.first.as_str()) && ids.contains(pair.second.as_str()), "Unknown collision group");
            let key = if pair.first <= pair.second { (&pair.first, &pair.second) } else { (&pair.second, &pair.first) };
            ensure!(pairs.insert(key), "Duplicate collision group pair");
        }
    }
    if let Some(organization) = &settings.rig.organization {
        ensure!(organization.groups.len() <= 64 && organization.assignments.len() <= 4096, "Too many organization groups or assignments");
        let mut ids = std::collections::HashSet::new();
        for group in &organization.groups {
            ensure!(!group.id.trim().is_empty() && group.id.len() <= 96 && ids.insert(group.id.as_str()), "Invalid or duplicate organization group ID");
            ensure!(!group.name.trim().is_empty() && group.name.len() <= 128, "Invalid organization group name");
        }
        for (node, group) in &organization.assignments {
            ensure!(valid_node_id(node) && ids.contains(group.as_str()), "Invalid organization assignment");
        }
    }
    for (node, owner) in &settings.rig.motion_owners {
        let known_owner = settings.rig.spring_groups.iter().any(|group| group.id == *owner)
            || settings.rig.organization.as_ref().is_some_and(|organization| {
                organization.groups.iter().any(|group| group.id == *owner)
            });
        ensure!(valid_node_id(node) && known_owner, "Invalid motion owner assignment");
    }
    ensure!(settings.rig.mapping_overrides.len() <= 4096, "Too many manual bone mappings");
    let mut mapped_targets = std::collections::HashSet::new();
    for (node, mapping) in &settings.rig.mapping_overrides {
        ensure!(valid_node_id(node), "Invalid manual mapping source node");
        if let Some(mapping) = mapping {
            let target = match companion_joints::JointId::parse(mapping) {
                Ok(companion_joints::JointId::Canonical(joint)) => joint.as_str().to_owned(),
                Ok(companion_joints::JointId::Chain { base, instance, index })
                    if companion_joints::JointId::is_standardized_chain_base(&base) =>
                {
                    match instance {
                        Some(instance) => format!("{base}.{instance}.{index}"),
                        None => format!("{base}.{index}"),
                    }
                }
                _ => anyhow::bail!("Manual mapping must target a canonical joint or standardized chain"),
            };
            ensure!(mapped_targets.insert(target.clone()), "Conflicting manual assignment for target {target}");
        }
    }
    if let Some(filter) = &settings.rig.collision_filter {
        ensure!(filter.groups.len() <= 65, "Too many collision categories");
        let mut ids = std::collections::HashSet::from([crate::management::DEFAULT_BONE_GROUP]);
        for group in &filter.groups {
            ensure!(!group.id.trim().is_empty() && group.id.len() <= 96 && ids.insert(group.id.as_str()), "Invalid collision category");
            ensure!(group.node_ids.len() <= 4096 && group.node_ids.iter().all(|id| valid_node_id(id)), "Invalid collision category membership");
        }
        let mut pairs = std::collections::HashSet::new();
        for pair in &filter.collisions {
            ensure!(ids.contains(pair.first.as_str()) && ids.contains(pair.second.as_str()), "Unknown collision category");
            let key = if pair.first <= pair.second { (&pair.first, &pair.second) } else { (&pair.second, &pair.first) };
            ensure!(pairs.insert(key), "Duplicate collision relationship");
        }
    }
    ensure!(settings.rig.spring_groups.len() <= 65, "Too many secondary-motion groups");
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
        ensure!(group_ids.insert(group.id.as_str()), "Duplicate secondary-motion group ID");
        if let Some(grouping) = &settings.rig.bone_grouping {
            ensure!(group.id == crate::management::DEFAULT_BONE_GROUP
                || grouping.groups.iter().any(|entry| entry.id == group.id),
                "Physics settings reference an unknown bone group");
        }
        ensure!(
            (settings.rig.bone_grouping.is_some() || !group.node_ids.is_empty())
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
    id.strip_prefix("n:")
        .is_some_and(|index| !index.is_empty() && index.bytes().all(|byte| byte.is_ascii_digit()) && index.parse::<u32>().is_ok())
}

pub(crate) fn run() -> Result<()> {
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
    if matches!(&request, Request::DanceStatus) {
        let store = Store::user()?;
        println!(
            "{}",
            serde_json::json!({ "dance": store.get::<DancePlayback>(DANCE_PLAYBACK)? })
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
            render_mode: state.render_mode,
            render_scale: if state.render_scale > 0.0 { state.render_scale } else { 1.0 },
            providers: providers::file_catalog(&store, providers::Kind::Model)?,
            motion_providers: providers::file_catalog(&store, providers::Kind::Motion)?,
            built_in_plugins: providers::built_in_catalog(&store)?,
            animation_directory,
            motion_names: state.motion_names(),
            companions: state.companions,
            defaults: state.defaults,
            environment: state.environment,
            wander_area: state.wander_area,
            pause_processes: state.pause_processes,
            dance: store.get::<DancePlayback>(DANCE_PLAYBACK)?,
            rig: None,
            spring_presets: providers::secondary_motion_presets()?,
        };
        println!("{}", serde_json::to_string(&snapshot)?);
        return Ok(());
    }
    let mut store = Store::user()?;
    if matches!(request, Request::PickWanderArea) {
        #[cfg(target_os = "linux")]
        {
            let paused = store.get::<bool>(OVERLAY_PAUSED)?.unwrap_or(false);
            store.set(OVERLAY_PAUSED, &true)?;
            let selection = crate::hosts::implementation::pick_wander_area();
            store.set(OVERLAY_PAUSED, &paused)?;
            request = selection.map_err(anyhow::Error::msg)?
                .map_or(Request::Snapshot, |area| Request::SetWanderArea { area });
        }
        #[cfg(not(target_os = "linux"))]
        anyhow::bail!("Desktop area selection is currently available on Linux");
    }
    if let Request::SetWanderArea { area } = &request {
        ensure!((160..=8192).contains(&area.width) && (180..=8192).contains(&area.height),
            "Choose an area between 160 × 180 and 8192 × 8192 logical pixels");
        #[cfg(target_os = "linux")]
        crate::hosts::implementation::validate_wander_area(*area)?;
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
    let is_render_mode_change = matches!(
        &request,
        Request::SetRenderMode { .. } | Request::SetRenderScale { .. }
    );
    #[cfg(target_os = "linux")]
    let explicit_start = matches!(
        &request,
        Request::Save { id: None, .. }
            | Request::SetRenderMode { .. }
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
    if let Request::Save { identity, id: _ } = &mut request {
        let path = Path::new(&identity.model);
        if path.is_file() {
            identity.model = providers::retain_model_import(path)?
                .to_string_lossy()
                .into_owned();
        }
    }
    let dance = handle_dance_control(&store, &request)?;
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
                            taskbar_placement: None,
                        });
                    }
                }
                Request::SetDragHitArea { mode } => state.drag_hit_area = mode,
                Request::SetRenderMode { mode } => state.render_mode = mode,
                Request::SetRenderScale { scale } => {
                    ensure!(scale.is_finite() && (0.5..=1.5).contains(&scale), "Render scale must be between 0.5 and 1.5");
                    state.render_scale = scale;
                }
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
                Request::SetEnvironment { environment } => state.environment = environment,
                Request::ReleaseWindow { id } => {
                    let character = state.companions.iter_mut().find(|item| item.id == id)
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
                    let character = state.companions.iter_mut().find(|item| item.id == id)
                        .context("Character no longer exists")?;
                    character.overrides = Some(Overrides::default());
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
                        next.dance_lock_x = None;
                        next.dance_lock_y = None;
                        next.dance_lock_z = None;
                        next.wander_mode = None;
                        if item.overrides.as_ref().is_none_or(|current| !current.is_independent())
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
                    item.position_revision = item.position_revision.wrapping_add(1);
                }
                Request::Remove { id } => state.companions.retain(|item| item.id != id),
                Request::Snapshot
                | Request::DanceStatus
                | Request::RigTree { .. }
                | Request::Shutdown
                | Request::SetLanguage { .. } => {}
            }
            state.resolve();
            Ok(())
        })?
    };
    #[cfg(target_os = "linux")]
    if is_render_mode_change
        && std::env::var_os("DESKTOP_COMPANION_MANAGE_RENDERER").is_some()
        && std::env::var_os("WAYLAND_DISPLAY").is_some()
    {
        crate::hosts::implementation::stop_managed()?;
    }
    #[cfg(target_os = "linux")]
    if std::env::var_os("DESKTOP_COMPANION_MANAGE_RENDERER").is_some()
        && std::env::var_os("WAYLAND_DISPLAY").is_some()
    {
        if state.render_mode == crate::management::RenderMode::SharedWorld {
            if state.companions.iter().any(|character| character.enabled) {
                if let Err(error) = crate::hosts::implementation::start_shared_world() {
                    if let Some(first) = state.companions.iter().find(|c| c.enabled) {
                        let key = character_key(RENDERER_STATUS, &first.id);
                        store.set(&key, &format!("Could not start Shared World: {error:#}"))?;
                    }
                }
            } else {
                crate::hosts::implementation::stop_managed()?;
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
                    && let Err(error) = crate::hosts::implementation::start_managed(&character.id)
                {
                    store.set(
                        &key,
                        &format!("Could not start {}: {error:#}", character.identity.name),
                    )?;
                }
            }
        }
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
            Ok::<_, anyhow::Error>(rig)
        })
            .transpose()?
    };
    let snapshot = Snapshot {
        renderer_status: renderer_status(&store, &state.companions)?,
        foot_plant_statuses: foot_plant_statuses(&store, &state.companions)?,
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        language: state.language,
        drag_hit_area: state.drag_hit_area,
        render_mode: state.render_mode,
        render_scale: if state.render_scale > 0.0 { state.render_scale } else { 1.0 },
        providers,
        motion_providers,
        built_in_plugins: providers::built_in_catalog(&store)?,
        animation_directory,
        motion_names: state.motion_names(),
        companions: state.companions,
        defaults: state.defaults,
        environment: state.environment,
        wander_area: state.wander_area,
        pause_processes: state.pause_processes,
        dance,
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
            character_id: "1".into(),
            clip: "dance.vrma".into(),
            assignments: std::collections::BTreeMap::from([("1".into(), "dance.vrma".into())]),
            playing: true,
            position_seconds: 1.0,
            duration_seconds: 10.0,
            volume: 0.8,
            has_audio: false,
            updated_unix_ms: now_unix_ms(),
        };
        store.set(DANCE_PLAYBACK, &Some(dance)).unwrap();
        let request = Request::DanceControl {
            character_id: "1".into(),
            command: DanceCommand::Stop,
        };

        assert!(handle_dance_control(&store, &request).unwrap().is_none());
        assert!(store.get::<DancePlayback>(DANCE_PLAYBACK).unwrap().is_none());
    }

    #[test]
    fn rig_settings_accept_stable_node_ids_and_reject_malformed_references() {
        let mut settings = default_settings();
        settings.rig.spring_groups.push(crate::management::SpringGroupSettings {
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
            groups: vec![crate::management::OrganizationGroup { id: "hair".into(), name: "Hair".into() }],
            assignments: [("n:4".into(), "hair".into())].into_iter().collect(),
        });
        settings.rig.motion_owners.insert("n:4".into(), "hair".into());
        assert!(validate_settings(&settings).is_ok());
        settings.rig.motion_owners.insert("n:4".into(), "missing".into());
        assert!(validate_settings(&settings).is_err());
    }

    #[test]
    fn manual_mapping_accepts_canonical_and_chain_targets_but_rejects_custom_targets() {
        let mut settings = default_settings();
        settings.rig.mapping_overrides.insert("n:4".into(), Some("Hips".into()));
        assert!(validate_settings(&settings).is_ok());
        settings.rig.mapping_overrides.insert("n:4".into(), Some("Tail.0".into()));
        assert!(validate_settings(&settings).is_ok());
        settings.rig.mapping_overrides.insert("n:5".into(), Some("Tail.0".into()));
        assert!(validate_settings(&settings).is_err());
        settings.rig.mapping_overrides.remove("n:5");
        settings.rig.mapping_overrides.insert("n:5".into(), Some("Tail.Left.0".into()));
        assert!(validate_settings(&settings).is_ok());
        settings.rig.mapping_overrides.insert("n:5".into(), Some("randomName.0".into()));
        assert!(validate_settings(&settings).is_err());
        settings.rig.mapping_overrides.remove("n:5");
        settings.rig.mapping_overrides.insert("n:4".into(), Some("randomName".into()));
        assert!(validate_settings(&settings).is_err());
        settings.rig.mapping_overrides.insert("n:4".into(), Some("Hips".into()));
        settings.rig.mapping_overrides.insert("n:5".into(), Some("Hips".into()));
        assert!(validate_settings(&settings).is_err());
        settings.rig.mapping_overrides.remove("n:5");
        settings.rig.mapping_overrides.insert("n:4".into(), None);
        assert!(validate_settings(&settings).is_ok());
    }

    #[test]
    fn manual_mapping_conflicts_with_an_automatically_inferred_target_are_rejected() {
        let rig = crate::management::RigSnapshot {
            mapping_targets: vec![],
            nodes: vec![
                crate::management::RigNodeSnapshot {
                    id: "n:1".into(), name: "hips".into(), parent_id: None,
                    canonical_id: Some("Hips".into()), depth: 0, spring_default: None,
                },
                crate::management::RigNodeSnapshot {
                    id: "n:2".into(), name: "pelvis".into(), parent_id: None,
                    canonical_id: None, depth: 0, spring_default: None,
                },
            ],
        };
        let overrides = [("n:2".into(), Some("Hips".into()))].into_iter().collect();
        assert!(validate_effective_mappings(&rig, &overrides).is_err());
        let overrides = [("n:2".into(), Some("Spine".into()))].into_iter().collect();
        assert!(validate_effective_mappings(&rig, &overrides).is_ok());
        let overrides = [("n:1".into(), None), ("n:2".into(), Some("Hips".into()))]
            .into_iter().collect();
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
        assert_eq!(organization.assignments.get("n:2").map(String::as_str), Some("hair"));
        assert_eq!(organization.assignments.get("n:1").map(String::as_str), Some("cape"));
        assert_eq!(rig.motion_owners.get("n:2").map(String::as_str), Some("hair"));
        let filter = rig.collision_filter.as_ref().unwrap();
        assert!(filter.groups.iter().any(|group| group.auto_humanoid));
        assert!(filter.collisions.iter().any(|pair| pair.first == "cape" && pair.second == "hair"));
        assert!(filter.groups.iter().find(|group| group.id == "cape").unwrap().node_ids.contains(&"n:2".into()));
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

        assert!(state.companions[0].overrides.as_ref().unwrap().idle_playlist.is_some());
        let restored: Configuration =
            serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
        assert_eq!(restored.drag_hit_area, DragHitArea::Bounds);
        assert!(restored.companions[0].overrides.as_ref().unwrap().idle_playlist.is_some());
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
        })).unwrap();

        state.resolve();
        assert_eq!(state.companions[0].settings.shared.size, 125);
        assert_eq!(state.companions[0].settings.shared.wander_mode, state.defaults.wander_mode);
        state.companions[0].overrides = Some(Overrides::default());
        state.resolve();
        assert_eq!(state.companions[0].settings.shared.size, 150);
        assert!(state.companions[0].settings.debug_ik);

        let mut restored: Configuration = serde_json::from_value(serde_json::to_value(state).unwrap()).unwrap();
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
                assert_eq!(settings.shared.wander_mode, crate::management::WanderMode::InArea);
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
        })).unwrap();

        state.resolve();
        let character = &state.companions[0];
        assert_eq!(character.settings.shared.dance_lock_x, true);
        assert_eq!(character.settings.shared.dance_lock_y, false);
        assert_eq!(character.settings.shared.dance_lock_z, true);
        let serialized = serde_json::to_value(character).unwrap();
        let overrides = serialized.get("overrides").unwrap();
        assert!(overrides.get("danceLockX").is_none());
        assert!(overrides.get("danceLockY").is_none());
        assert!(overrides.get("danceLockZ").is_none());
    }
}
