//! Application-owned importer API and trusted bundled capability registrations.
use crate::app::model::Model;
use crate::app::{
    animation::canonical::{self, Motion},
    clip::Clip,
    preferences,
};
use crate::management::{RigNodeSnapshot, RigSnapshot, SpringParameters};
use anyhow::{Context, Result, ensure};
use companion_plugin_api::motion::{MotionEvaluator, MotionRig};
use companion_plugin_api::{AnimationDecoder, DecodeLimits, MotionBuffer, SecondaryMotionPreset};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};
use virtual_character_asset as vca;

/// Content capability category used when resolving a registered importer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Model,
    Motion,
    AnimationSource,
}

/// Declarative built-in implementation reference, checked against trusted registrations.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    pub(crate) mode: String,
    pub(crate) name: String,
}

/// Versionless capability declaration; its metadata cannot grant execution authority.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Descriptor {
    pub(crate) id: String,
    #[serde(rename = "displayName")]
    display_name: String,
    pub(crate) provides: Vec<String>,
    pub(crate) requires: Vec<String>,
    pub(crate) permissions: Vec<String>,
    pub(crate) entry: Entry,
}

type ModelImporter = fn(&Path) -> Result<Model>;
type MotionImporter = fn(&[u8]) -> Result<Clip>;
type LiveMotionFactory = fn(&Path, MotionRig) -> Result<Box<dyn MotionEvaluator>>;

type AnimationSourceDecoder = fn(&[u8], DecodeLimits) -> Result<MotionBuffer>;
type SpringPresetProvider = fn() -> &'static [SecondaryMotionPreset];

/// Copies an imported model and its relative-file dependencies into durable user storage.
/// Symlinks are rejected so imports cannot escape the selected model directory.
pub(crate) fn retain_model_import(source: &Path) -> Result<PathBuf> {
    let source = source
        .canonicalize()
        .context("resolving selected model file")?;
    ensure!(
        source.is_file(),
        "Selected model file is not a regular file"
    );
    let root = preferences::root()?.join("models");
    if source.starts_with(&root) {
        return Ok(source);
    }
    let source_dir = source
        .parent()
        .context("selected model has no parent directory")?;
    std::fs::create_dir_all(&root).context("creating durable model storage")?;
    let destination = loop {
        let name = format!("import-{}-{}", std::process::id(), unique_import_suffix());
        let path = root.join(name);
        match std::fs::create_dir(&path) {
            Ok(()) => break path,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error).context("creating model import directory"),
        }
    };
    copy_import_tree(source_dir, &destination)?;
    Ok(destination.join(source.file_name().context("model file has no name")?))
}

fn unique_import_suffix() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "{}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

fn copy_import_tree(source: &Path, destination: &Path) -> Result<()> {
    for entry in std::fs::read_dir(source)
        .with_context(|| format!("reading model dependencies in {}", source.display()))?
    {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = destination.join(entry.file_name());
        ensure!(
            !kind.is_symlink(),
            "Model import contains a symlink: {}",
            entry.path().display()
        );
        if kind.is_dir() {
            std::fs::create_dir(&target)?;
            copy_import_tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

struct Registration {
    descriptor: Descriptor,
    name: &'static str,
    capabilities: &'static [&'static str],
    authorized_permissions: &'static [&'static str],
    live: Option<LiveMotionFactory>,
    model_extensions: &'static [&'static str],
    motion_extensions: &'static [&'static str],
    source_extensions: &'static [&'static str],
    model: Option<ModelImporter>,
    motion: Option<MotionImporter>,
    decoder: Option<AnimationSourceDecoder>,
    spring_presets: Option<SpringPresetProvider>,
}

impl Registration {
    fn validate(&self) -> Result<()> {
        ensure!(
            !self.descriptor.id.trim().is_empty(),
            "empty plugin identifier"
        );
        ensure!(
            !self.descriptor.display_name.trim().is_empty(),
            "empty plugin display name"
        );
        ensure!(
            self.descriptor.entry.mode == "builtin",
            "unsupported execution mode"
        );
        ensure!(
            self.descriptor.entry.name == self.name,
            "unregistered built-in entry"
        );
        ensure!(
            self.descriptor.provides == self.capabilities,
            "capability does not match host API"
        );
        ensure!(
            self.live.is_some() == self.capabilities.contains(&"motion.evaluate.humanoid"),
            "live capability does not match provider implementation"
        );
        ensure!(
            self.descriptor.requires.is_empty(),
            "unavailable required capability"
        );
        ensure!(
            self.descriptor
                .permissions
                .iter()
                .all(|permission| self.authorized_permissions.contains(&permission.as_str())),
            "plugin permission is not authorized"
        );
        ensure!(
            !self.model_extensions.is_empty()
                || !self.motion_extensions.is_empty()
                || !self.source_extensions.is_empty(),
            "registration has no file types"
        );
        ensure!(
            self.model.is_some()
                == self
                    .capabilities
                    .iter()
                    .any(|capability| capability.starts_with("model.import."))
                && self.motion.is_some()
                    == self
                        .capabilities
                        .iter()
                        .any(|capability| capability.starts_with("motion.import."))
                && self.decoder.is_some() == self.capabilities.contains(&"animation.decode.unity")
                && self.spring_presets.is_some()
                    == self.capabilities.contains(&"physics.spring-presets"),
            "registration does not implement its declared API"
        );
        Ok(())
    }
}

fn registrations() -> Result<Vec<Registration>> {
    // Only application-controlled registrations establish built-in authority.
    // No descriptor from an installed directory is loaded or executed here.
    let registrations = vec![
        Registration {
            descriptor: serde_json::from_str(include_str!(
                "../../../plugins/built-in/vrm/plugin.json"
            ))?,
            name: "vrm",
            capabilities: &[
                "model.import.vrm",
                "motion.import.vrma",
                "physics.spring-presets",
            ],
            authorized_permissions: &["filesystem.read"],
            live: None,
            model_extensions: &["vrm"],
            motion_extensions: &["vrma"],
            source_extensions: &[],
            model: Some(companion_vrm::model::inspect),
            motion: Some(Clip::from_bytes),
            decoder: None,
            spring_presets: Some(companion_vrm::secondary_motion_presets),
        },
        Registration {
            descriptor: serde_json::from_str(include_str!(
                "../../../plugins/built-in/unity/plugin.json"
            ))?,
            name: "unity",
            capabilities: &["animation.decode.unity", "motion.evaluate.humanoid"],
            authorized_permissions: &[],
            live: Some(|path, rig| Ok(Box::new(companion_unity::worker::Player::bind(path, rig)?))),
            model_extensions: &[],
            motion_extensions: &[],
            source_extensions: &["anim"],
            model: None,
            motion: None,
            decoder: Some(|bytes, limits| companion_unity::Unity.decode(bytes, limits)),
            spring_presets: None,
        },
        #[cfg(target_os = "linux")]
        Registration {
            descriptor: serde_json::from_str(include_str!(
                "../../../plugins/built-in/pmx/plugin.json"
            ))?,
            name: "pmx",
            capabilities: &[
                "model.import.pmx",
                "motion.import.vmd",
                "lighting.pbr",
                "physics.spring-presets",
            ],
            authorized_permissions: &["filesystem.read", "process.sandbox"],
            live: None,
            model_extensions: &["pmx"],
            motion_extensions: &["vmd"],
            source_extensions: &[],
            model: Some(crate::app::rendering::native_model::inspect),
            motion: Some(crate::app::animation::vmd::decode),
            decoder: None,
            spring_presets: Some(companion_pmx::secondary_motion_presets),
        },
    ];
    let mut identifiers = HashSet::new();
    for registration in &registrations {
        registration.validate()?;
        ensure!(
            identifiers.insert(registration.descriptor.id.clone()),
            "duplicate plugin identifier"
        );
    }
    Ok(registrations)
}

/// Returns validated, uniquely identified spring presets from compiled-in plugins.
pub(crate) fn secondary_motion_presets() -> Result<Vec<crate::management::SpringPreset>> {
    let mut presets = vec![
        crate::management::SpringPreset {
            id: "standard.hair".into(),
            name: "Hair".into(),
            stiffness: 0.22,
            damping: 0.42,
            gravity_power: 0.3,
            gravity_direction: [0.0, -1.0, 0.0],
        },
        crate::management::SpringPreset {
            id: "standard.ears".into(),
            name: "Ears".into(),
            stiffness: 0.3,
            damping: 0.55,
            gravity_power: 0.18,
            gravity_direction: [0.0, -1.0, 0.0],
        },
        crate::management::SpringPreset {
            id: "standard.cape".into(),
            name: "Cape".into(),
            stiffness: 0.14,
            damping: 0.32,
            gravity_power: 0.72,
            gravity_direction: [0.0, -1.0, 0.0],
        },
        crate::management::SpringPreset {
            id: "standard.skirt".into(),
            name: "Skirt".into(),
            stiffness: 0.2,
            damping: 0.58,
            gravity_power: 0.52,
            gravity_direction: [0.0, -1.0, 0.0],
        },
        crate::management::SpringPreset {
            id: "standard.tail".into(),
            name: "Tail".into(),
            stiffness: 0.2,
            damping: 0.4,
            gravity_power: 0.48,
            gravity_direction: [0.0, -1.0, 0.0],
        },
    ];
    for registration in registrations()? {
        if let Some(provider) = registration.spring_presets {
            for preset in provider() {
                presets.push(crate::management::SpringPreset {
                    id: preset.id.into(),
                    name: preset.name.into(),
                    stiffness: preset.stiffness,
                    damping: preset.damping,
                    gravity_power: preset.gravity_power,
                    gravity_direction: preset.gravity_direction,
                });
            }
        }
    }
    let mut identifiers = HashSet::new();
    for preset in &presets {
        ensure!(
            !preset.id.trim().is_empty()
                && !preset.name.trim().is_empty()
                && preset.stiffness.is_finite()
                && preset.stiffness >= 0.0
                && preset.damping.is_finite()
                && (0.0..=1.0).contains(&preset.damping)
                && preset.gravity_power.is_finite()
                && preset.gravity_power >= 0.0
                && preset
                    .gravity_direction
                    .iter()
                    .all(|value| value.is_finite()),
            "invalid spring preset '{}'",
            preset.id
        );
        ensure!(
            identifiers.insert(preset.id.as_str()),
            "duplicate spring preset ID"
        );
    }
    Ok(presets)
}

pub(crate) fn secondary_motion_preset(id: &str) -> Option<crate::management::SpringPreset> {
    static PRESETS: std::sync::OnceLock<Vec<crate::management::SpringPreset>> =
        std::sync::OnceLock::new();
    PRESETS
        .get_or_init(|| secondary_motion_presets().unwrap_or_default())
        .iter()
        .find(|preset| preset.id == id)
        .cloned()
}

/// Reads a model's source hierarchy for the character rig inspector.
pub(crate) fn rig_tree(
    provider_id: &str,
    path: &Path,
    store: &crate::app::preferences::Store,
) -> Result<RigSnapshot> {
    ensure!(
        path.is_absolute() && path.is_file(),
        "Character model is unavailable"
    );
    if vca::Encoding::from_path(path).is_ok()
        || path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("pmx"))
    {
        let model = crate::app::rendering::native_model::load(path)?;
        return Ok(vca_rig_snapshot(&model));
    }
    let registration = registrations()?
        .into_iter()
        .find(|entry| entry.descriptor.id == provider_id)
        .context("The selected model provider is unavailable")?;
    ensure!(
        store
            .get::<bool>(&format!("plugin.{}.enabled", registration.descriptor.id))?
            .unwrap_or(true),
        "The selected model provider is disabled"
    );
    ensure!(
        registration.descriptor.id == "org.desktop-companion.vrm",
        "This provider does not expose a rig hierarchy"
    );
    gltf_rig_snapshot(path)
}

fn vca_rig_snapshot(model: &vca::Model) -> RigSnapshot {
    let mut canonical = std::collections::HashMap::new();
    for binding in &model.humanoid {
        canonical.insert(
            binding.node as usize,
            camel_to_pascal(&serde_json::to_string(&binding.bone).unwrap_or_default()),
        );
    }
    let mut spring_default = std::collections::HashMap::new();
    for chain in &model.spring_chains {
        for joint in &chain.joints {
            spring_default
                .entry(joint.node as usize)
                .or_insert_with(|| SpringParameters {
                    stiffness: joint.stiffness,
                    damping: joint.drag,
                    gravity_power: joint.gravity_power,
                    gravity_direction: joint.gravity_direction,
                });
        }
    }
    let nodes = model
        .nodes
        .iter()
        .enumerate()
        .map(|(index, node)| {
            let mut depth = 0_u32;
            let mut parent = node.parent;
            while let Some(parent_index) = parent {
                depth = depth.saturating_add(1);
                parent = model
                    .nodes
                    .get(parent_index as usize)
                    .and_then(|entry| entry.parent);
                if depth as usize > model.nodes.len() {
                    break;
                }
            }
            RigNodeSnapshot {
                id: format!("n:{index}"),
                name: node.name.clone().unwrap_or_else(|| format!("Node {index}")),
                parent_id: node.parent.map(|value| format!("n:{value}")),
                canonical_id: canonical.get(&index).cloned(),
                depth,
                spring_default: spring_default.remove(&index),
            }
        })
        .collect();
    let physics_summary = model.physics.as_ref().map(|physics| {
        let mut skinned_nodes = std::collections::HashSet::new();
        for skin in &model.skins {
            for &joint in &skin.joints {
                skinned_nodes.insert(joint);
            }
        }
        let body_inputs: Vec<_> = physics
            .rigid_bodies
            .iter()
            .map(|b| companion_physics::GraphBodyInput {
                source_index: b.source_index,
                node: b.node,
                group: b.group,
                non_collision_mask: b.non_collision_mask,
                mode: match b.mode {
                    vca::RigidBodyMode::FollowBone => companion_physics::GraphBodyMode::FollowBone,
                    vca::RigidBodyMode::Physics => companion_physics::GraphBodyMode::Physics,
                    vca::RigidBodyMode::PhysicsWithBonePosition => {
                        companion_physics::GraphBodyMode::PhysicsWithBonePosition
                    }
                },
                mass: b.mass,
                has_skin_weights: b.node.is_some_and(|n| skinned_nodes.contains(&n)),
            })
            .collect();
        let joint_inputs: Vec<_> = physics
            .joints
            .iter()
            .map(|j| companion_physics::GraphJointInput {
                source_index: j.source_index,
                body_a: j.body_a,
                body_b: j.body_b,
                linear_lower: j.linear_lower,
                linear_upper: j.linear_upper,
                angular_lower: j.angular_lower,
                angular_upper: j.angular_upper,
            })
            .collect();
        let graph = companion_physics::PhysicsModelGraph::compile(&body_inputs, &joint_inputs);
        crate::management::PhysicsSummary {
            version: physics.version,
            rigid_bodies: physics.rigid_bodies.len(),
            joints: physics.joints.len(),
            unsupported: physics.unsupported.len(),
            islands: graph.islands.len(),
            diagnostics: graph.diagnostics.len(),
        }
    });
    RigSnapshot {
        nodes,
        mapping_targets: Vec::new(),
        automatic_springs: Vec::new(),
        append_constraints_count: model.append_constraints.len(),
        cycle_diagnostics: 0,
        physics_summary,
    }
}

fn gltf_rig_snapshot(path: &Path) -> Result<RigSnapshot> {
    let file = gltf::Gltf::open(path)?;
    let source_nodes: Vec<_> = file.nodes().collect();
    let mut parents = vec![None; source_nodes.len()];
    for node in &source_nodes {
        for child in node.children() {
            parents[child.index()] = Some(node.index());
        }
    }
    let mut canonical = std::collections::HashMap::new();
    if let Some(bones) = file
        .extension_value("VRM")
        .and_then(|vrm| vrm.get("humanoid"))
        .and_then(|humanoid| humanoid.get("humanBones"))
        .and_then(serde_json::Value::as_array)
    {
        for entry in bones {
            let (Some(name), Some(index)) = (
                entry.get("bone").and_then(serde_json::Value::as_str),
                entry.get("node").and_then(serde_json::Value::as_u64),
            ) else {
                continue;
            };
            if let Some(joint) = companion_vrm::model::joint_table().resolve_bone(name) {
                canonical.insert(index as usize, joint.to_string());
            }
        }
    }
    if let Some(bones) = file
        .extension_value("VRMC_vrm")
        .and_then(|vrm| vrm.get("humanoid"))
        .and_then(|humanoid| humanoid.get("humanBones"))
        .and_then(serde_json::Value::as_object)
    {
        for (name, entry) in bones {
            let Some(index) = entry.get("node").and_then(serde_json::Value::as_u64) else {
                continue;
            };
            if let Some(joint) = companion_vrm::model::joint_table().resolve_bone(name) {
                canonical.insert(index as usize, joint.to_string());
            }
        }
    }

    let mut spring_default = std::collections::HashMap::new();
    if let Some(springs) = file
        .extension_value("VRMC_springBone")
        .and_then(|extension| extension.get("springs"))
        .and_then(serde_json::Value::as_array)
    {
        for spring in springs {
            let Some(joints) = spring.get("joints").and_then(serde_json::Value::as_array) else {
                continue;
            };
            for joint in joints {
                let Some(index) = joint.get("node").and_then(serde_json::Value::as_u64) else {
                    continue;
                };
                spring_default
                    .entry(index as usize)
                    .or_insert_with(|| SpringParameters {
                        stiffness: json_number(joint.get("stiffness"), 0.2),
                        damping: json_number(joint.get("dragForce"), 0.5).clamp(0.0, 1.0),
                        gravity_power: json_number(joint.get("gravityPower"), 0.0),
                        gravity_direction: json_vec3(joint.get("gravityDir"), [0.0, -1.0, 0.0]),
                    });
            }
        }
    }
    if let Some(groups) = file
        .extension_value("VRM")
        .and_then(|vrm| vrm.get("secondaryAnimation"))
        .and_then(|secondary| secondary.get("boneGroups"))
        .and_then(serde_json::Value::as_array)
    {
        for group in groups {
            let Some(indices) = group.get("bones").and_then(serde_json::Value::as_array) else {
                continue;
            };
            for index in indices.iter().filter_map(serde_json::Value::as_u64) {
                spring_default
                    .entry(index as usize)
                    .or_insert_with(|| SpringParameters {
                        stiffness: json_number(group.get("stiffiness"), 0.2),
                        damping: json_number(group.get("dragForce"), 0.5).clamp(0.0, 1.0),
                        gravity_power: json_number(group.get("gravityPower"), 0.0),
                        gravity_direction: json_vec3(group.get("gravityDir"), [0.0, -1.0, 0.0]),
                    });
            }
        }
    }

    let nodes = source_nodes
        .into_iter()
        .enumerate()
        .map(|(index, node)| {
            let mut depth = 0_u32;
            let mut parent = parents[index];
            while let Some(parent_index) = parent {
                depth = depth.saturating_add(1);
                parent = parents[parent_index];
                if depth as usize > parents.len() {
                    break;
                }
            }
            let name = node
                .name()
                .map_or_else(|| format!("Node {index}"), ToOwned::to_owned);
            let resolved = canonical.get(&index).cloned().or_else(|| {
                companion_vrm::model::joint_table()
                    .resolve_bone(&name)
                    .map(ToString::to_string)
            });
            RigNodeSnapshot {
                id: format!("n:{index}"),
                name,
                parent_id: parents[index].map(|value| format!("n:{value}")),
                canonical_id: resolved,
                depth,
                spring_default: spring_default.remove(&index),
            }
        })
        .collect();
    Ok(RigSnapshot {
        nodes,
        mapping_targets: Vec::new(),
        automatic_springs: Vec::new(),
        append_constraints_count: 0,
        cycle_diagnostics: 0,
        physics_summary: None,
    })
}

fn camel_to_pascal(serialized: &str) -> String {
    let trimmed = serialized.trim_matches('"');
    let mut chars = trimmed.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().collect::<String>() + chars.as_str()
    })
}

fn json_number(value: Option<&serde_json::Value>, default: f32) -> f32 {
    value
        .and_then(serde_json::Value::as_f64)
        .map_or(default, |number| number as f32)
}

fn json_vec3(value: Option<&serde_json::Value>, default: [f32; 3]) -> [f32; 3] {
    value
        .and_then(serde_json::Value::as_array)
        .filter(|values| values.len() == 3)
        .map_or(default, |values| {
            std::array::from_fn(|index| {
                values[index]
                    .as_f64()
                    .map_or(default[index], |number| number as f32)
            })
        })
}

/// Returns declarations after validating them against compiled registrations.
///
/// # Errors
/// Rejects inconsistent identifiers, capabilities or built-in entry names.
pub(crate) fn descriptors() -> Result<Vec<Descriptor>> {
    Ok(registrations()?
        .into_iter()
        .map(|entry| entry.descriptor)
        .collect())
}

/// Normal distributions use native evaluation. Unity execution requires an explicit development build.
#[cfg(not(feature = "unity-player-development"))]
pub(crate) fn default_live_motion(_model: &Path) -> Result<Option<Box<dyn MotionEvaluator>>> {
    Ok(None)
}

/// Creates explicitly enabled development live-motion support when configured.
///
/// # Errors
/// Reports unavailable provider resources or invalid model binding.
#[cfg(feature = "unity-player-development")]
pub(crate) fn default_live_motion(model: &Path) -> Result<Option<Box<dyn MotionEvaluator>>> {
    let executable = if let Some(path) = std::env::var_os("COMPANION_UNITY_WORKER") {
        let path = std::path::PathBuf::from(path);
        ensure!(path.is_file(), "configured Unity worker is missing");
        path
    } else {
        let name = if cfg!(windows) {
            "companion-unity.exe"
        } else {
            "companion-unity"
        };
        let adjacent = std::env::current_exe()?
            .parent()
            .context("executable directory missing")?
            .join("plugins/unity")
            .join(name);
        let development = std::path::PathBuf::from("build/temp/plugins/unity").join(name);
        if adjacent.is_file() {
            adjacent
        } else if development.is_file() {
            development
        } else {
            return Ok(None);
        }
    };
    let registration = registrations()?
        .into_iter()
        .find(|entry| entry.capabilities.contains(&"motion.evaluate.humanoid"))
        .context("no live Unity provider registered")?;
    let factory = registration
        .live
        .context("live provider has no implementation")?;
    Ok(Some(factory(
        &executable,
        crate::app::model::motion_rig(model)?,
    )?))
}

fn select_from(
    path: &Path,
    kind: Kind,
    registrations: Vec<Registration>,
) -> Result<Option<Registration>> {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    let mut candidates = registrations.into_iter().filter(|entry| {
        let extensions = match kind {
            Kind::Model => entry.model_extensions,
            Kind::Motion => entry.motion_extensions,
            Kind::AnimationSource => entry.source_extensions,
        };
        extensions
            .iter()
            .any(|value| value.eq_ignore_ascii_case(extension))
    });
    let selected = candidates.next();
    ensure!(
        candidates.next().is_none(),
        "multiple plugins claim this file type; explicit provider selection is required"
    );
    Ok(selected)
}

/// Lists compiled plugins separately from file-picker providers.
pub(crate) fn built_in_catalog(
    store: &preferences::Store,
) -> Result<Vec<crate::management::BuiltInPlugin>> {
    registrations()?
        .into_iter()
        .map(|entry| {
            let enabled = store
                .get::<bool>(&format!("plugin.{}.enabled", entry.descriptor.id))?
                .unwrap_or(true);
            let extensions = |values: &[&str]| values.iter().map(|value| (*value).into()).collect();
            Ok(crate::management::BuiltInPlugin {
                id: entry.descriptor.id,
                name: entry.descriptor.display_name,
                enabled,
                model_extensions: extensions(entry.model_extensions),
                motion_extensions: extensions(entry.motion_extensions),
                source_extensions: extensions(entry.source_extensions),
                development_motion: entry.live.is_some(),
            })
        })
        .collect()
}

/// Lists enabled import providers and their accepted extensions for a capability.
pub(crate) fn file_catalog(
    store: &crate::app::preferences::Store,
    kind: Kind,
) -> Result<Vec<crate::management::ModelProvider>> {
    let mut catalog = Vec::new();
    for entry in registrations()? {
        let extensions = match kind {
            Kind::Model => entry.model_extensions,
            Kind::Motion => entry.motion_extensions,
            Kind::AnimationSource => entry.source_extensions,
        };
        if !extensions.is_empty()
            && store
                .get::<bool>(&format!("plugin.{}.enabled", entry.descriptor.id))?
                .unwrap_or(true)
        {
            catalog.push(crate::management::ModelProvider {
                id: entry.descriptor.id,
                name: entry.descriptor.display_name,
                extensions: extensions
                    .iter()
                    .map(|value| (*value).into())
                    .chain(
                        (kind == Kind::Motion
                            && entry
                                .capabilities
                                .iter()
                                .any(|capability| capability.starts_with("motion.import.")))
                        .then(|| "dcmotion".into()),
                    )
                    .collect(),
                lighting_technologies: if kind == Kind::Model {
                    use crate::management::LightingTechnology::*;
                    if entry.capabilities.contains(&"lighting.pbr") {
                        vec![Auto, Mtoon, Pbr, Unlit]
                    } else {
                        vec![Auto, Mtoon, Unlit]
                    }
                } else {
                    Vec::new()
                },
            });
        }
    }
    Ok(catalog)
}

/// Reads a bounded, playable motion using its registered and enabled provider.
pub(crate) fn motion_asset(path: &Path, store: &crate::app::preferences::Store) -> Result<Clip> {
    ensure!(path.is_absolute(), "Select a local animation file");
    let metadata = std::fs::metadata(path)?;
    ensure!(
        metadata.is_file() && metadata.len() <= canonical::MAX_FILE,
        "Invalid animation file or file exceeds 64 MiB"
    );
    let bytes = std::fs::read(path)?;
    if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("dcmotion"))
    {
        return Ok(Motion::decode(&bytes)?.into_clip());
    }

    let entry = select_from(path, Kind::Motion, registrations()?)?
        .context("No enabled playback provider supports this file type")?;
    ensure!(
        store
            .get::<bool>(&format!("plugin.{}.enabled", entry.descriptor.id))?
            .unwrap_or(true),
        "The animation provider is disabled"
    );
    let key = format!("{:x}", Sha256::digest(&bytes));
    if let Some(motion) = super::motions::linked_canonical(path, &key)? {
        let mut clip = motion.into_clip();
        // Library links compiled before facial tracks existed still carry useful
        // authored heading and bone data. Recover the facial channels from the
        // verified original without replacing that user-owned compiled file.
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("vmd"))
            && clip.morph_tracks.is_empty()
        {
            let import = entry.motion.context("motion API is not registered")?;
            let original = import(&bytes)?;
            clip.morph_tracks = original.morph_tracks;
            clip.authored_face_bones = original.authored_face_bones;
        }
        return Ok(clip);
    }
    let dir = preferences::root()?.join("motion-cache").join(format!(
        "{}-{}",
        canonical::SCHEMA,
        canonical::COMPILER_REVISION
    ));
    let cached = dir.join(format!("{key}.dcmotion"));
    if let Ok(bytes) = std::fs::read(&cached)
        && let Ok(motion) = Motion::decode(&bytes)
    {
        return Ok(motion.into_clip());
    }

    let import = entry.motion.context("motion API is not registered")?;
    let name = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let motion = Motion::compile(name, &import(&bytes)?, None)?;
    std::fs::create_dir_all(&dir)?;
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let temp = dir.join(format!("{key}.{}.{unique}.tmp", std::process::id()));
    let write =
        std::fs::write(&temp, motion.encode()?).and_then(|()| std::fs::rename(&temp, &cached));
    if let Err(error) = write {
        let _ = std::fs::remove_file(temp);
        if std::fs::read(&cached)
            .ok()
            .and_then(|bytes| Motion::decode(&bytes).ok())
            .is_none()
        {
            return Err(error).context("Saving compiled animation");
        }
    }
    Ok(motion.into_clip())
}

/// Validates an import against the caller's selected provider and its registered extensions.
pub(crate) fn validate_model_import(
    id: &str,
    path: &Path,
    store: &crate::app::preferences::Store,
) -> Result<()> {
    let entry = select_from(path, Kind::Model, registrations()?)?
        .filter(|entry| entry.descriptor.id == id)
        .context("The selected provider does not support this model file type")?;
    ensure!(
        store
            .get::<bool>(&format!("plugin.{}.enabled", entry.descriptor.id))?
            .unwrap_or(true),
        "The selected model provider is disabled"
    );
    ensure!(
        path.is_absolute() && std::fs::metadata(path)?.is_file(),
        "Select a local model file"
    );
    let importer = entry.model.context("model API is not registered")?;
    importer(path)?;
    Ok(())
}

/// Prepares a model through its registered importer.
///
/// # Errors
/// Reports missing support or invalid model contents.
pub(crate) fn model(path: &Path) -> Result<Model> {
    if virtual_character_asset::Encoding::from_path(path).is_ok() {
        return crate::app::rendering::native_model::inspect(path);
    }
    let registration = if let Some(registration) = select_from(path, Kind::Model, registrations()?)?
    {
        registration
    } else if companion_vrm::model::probe(path)? {
        registrations()?.remove(0)
    } else {
        anyhow::bail!("no installed model plugin handles this content");
    };
    let import = registration.model.context("model API is not registered")?;
    import(path)
}

/// Attempts motion import through registered capabilities.
///
/// # Errors
/// Reports malformed data from an applicable importer; absence of support returns None.
pub(crate) fn motion(path: &Path, bytes: &[u8]) -> Result<Option<Clip>> {
    let Some(registration) = select_from(path, Kind::Motion, registrations()?)? else {
        return Ok(None);
    };
    let import = registration
        .motion
        .context("motion API is not registered")?;
    Ok(Some(import(bytes)?))
}

/// Decoders return data, not playback authority. Validate provider results again at the host boundary.
pub(crate) fn animation_source(path: &Path, bytes: &[u8]) -> Result<Option<MotionBuffer>> {
    let Some(registration) = select_from(path, Kind::AnimationSource, registrations()?)? else {
        return Ok(None);
    };
    let limits = DecodeLimits::default();
    ensure!(
        bytes.len() <= limits.bytes,
        "animation input exceeds host budget"
    );
    let decoder = registration
        .decoder
        .context("animation decoder API is not registered")?;
    let buffer = decoder(bytes, limits)?;
    buffer.validate(limits)?;
    Ok(Some(buffer))
}

/// Explains model support independently of payload validation and activation.
pub(crate) fn model_requirement(
    path: &Path,
    store: &crate::app::preferences::Store,
) -> Result<Option<crate::app::content::selection::Failure>> {
    use crate::app::content::selection::{Failure, FailureKind};
    if virtual_character_asset::Encoding::from_path(path).is_ok() {
        return Ok(None);
    }
    let registration = if let Some(registration) = select_from(path, Kind::Model, registrations()?)?
    {
        Some(registration)
    } else if companion_vrm::model::probe(path).unwrap_or(false) {
        Some(registrations()?.remove(0))
    } else {
        None
    };
    let Some(registration) = registration else {
        use std::io::Read;
        let mut header = [0u8; 32];
        let length = std::fs::File::open(path)?.read(&mut header)?;
        let format = if header.starts_with(b"glTF") {
            Some("glTF model")
        } else if header.starts_with(b"Kaydara FBX Binary") {
            Some("FBX model")
        } else if header.starts_with(b"PMX ") || header.starts_with(b"Pmd") {
            Some("MMD model")
        } else if header.starts_with(b"UnityFS") {
            Some("Unity asset-bundle model")
        } else {
            None
        };
        if let Some(format) = format.filter(|_| length > 4) {
            return Ok(Some(Failure {
                kind: FailureKind::MissingPlugin,
                detail: format!(
                    "No installed plugin provides {format} loading; the Unity animation decoder does not provide model import"
                ),
            }));
        }
        return Ok(Some(Failure { kind: FailureKind::UnsupportedFormat,
            detail: "No registered model capability handles this candidate; adding an extension does not add a loader".into() }));
    };
    if !store
        .get::<bool>(&format!("plugin.{}.enabled", registration.descriptor.id))?
        .unwrap_or(true)
    {
        return Ok(Some(Failure {
            kind: FailureKind::DisabledPlugin,
            detail: format!("Required plugin {} is disabled", registration.descriptor.id),
        }));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_providers_match_host_interfaces() -> Result<()> {
        let descriptors = descriptors()?;
        assert_eq!(
            descriptors.len(),
            if cfg!(target_os = "linux") { 3 } else { 2 }
        );
        assert_eq!(
            descriptors[0].provides,
            [
                "model.import.vrm",
                "motion.import.vrma",
                "physics.spring-presets"
            ]
        );
        assert_eq!(
            descriptors[1].provides,
            ["animation.decode.unity", "motion.evaluate.humanoid"]
        );
        #[cfg(target_os = "linux")]
        assert_eq!(
            descriptors[2].provides,
            [
                "model.import.pmx",
                "motion.import.vmd",
                "lighting.pbr",
                "physics.spring-presets"
            ]
        );
        assert_eq!(
            secondary_motion_presets()?.len(),
            if cfg!(target_os = "linux") { 9 } else { 7 }
        );
        Ok(())
    }

    #[test]
    fn metadata_cannot_grant_execution_or_permissions() -> Result<()> {
        let mut entry = registrations()?.remove(0);
        entry.descriptor.permissions.push("shell.admin".into());
        assert!(entry.validate().is_err());
        entry.descriptor.permissions.clear();
        entry.descriptor.entry.mode = "worker".into();
        assert!(entry.validate().is_err());
        Ok(())
    }

    #[test]
    fn unsupported_capability_and_missing_interface_are_rejected() -> Result<()> {
        let mut entry = registrations()?.remove(0);
        entry.descriptor.provides = vec!["host.unrestricted".into()];
        assert!(entry.validate().is_err());
        entry.descriptor.provides = entry.capabilities.iter().map(|c| (*c).into()).collect();
        entry.model = None;
        assert!(entry.validate().is_err());
        Ok(())
    }

    #[test]
    fn selection_is_case_insensitive_and_rejects_ambiguity() -> Result<()> {
        assert!(select_from(Path::new("model.VRM"), Kind::Model, registrations()?)?.is_some());
        assert!(select_from(Path::new("model.unknown"), Kind::Model, registrations()?)?.is_none());
        let mut entries = registrations()?;
        entries.extend(registrations()?);
        assert!(select_from(Path::new("model.vrm"), Kind::Model, entries).is_err());
        Ok(())
    }

    #[test]
    fn decoder_registration_cannot_impersonate_playback_or_gain_permissions() -> Result<()> {
        let mut entry = registrations()?.remove(1);
        entry.descriptor.permissions.push("filesystem.read".into());
        assert!(entry.validate().is_err());
        entry.descriptor.permissions.clear();
        entry.decoder = None;
        assert!(entry.validate().is_err());
        assert!(
            select_from(
                Path::new("model.me"),
                Kind::AnimationSource,
                registrations()?
            )?
            .is_none()
        );
        Ok(())
    }

    #[test]
    fn malformed_motion_content_is_rejected() {
        assert!(motion(Path::new("motion.vrma"), b"not a glTF document").is_err());
    }
}
