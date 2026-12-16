//! Application-owned importer API and trusted bundled capability registrations.
use crate::app::model::Model;
use crate::app::{
    animation::canonical::{self, Motion},
    clip::Clip,
    preferences,
};
use anyhow::{Context, Result, ensure};
use companion_plugin_api::motion::{MotionEvaluator, MotionRig};
use companion_plugin_api::{AnimationDecoder, DecodeLimits, MotionBuffer};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, path::Path};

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
                && self.decoder.is_some() == self.capabilities.contains(&"animation.decode.unity"),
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
            capabilities: &["model.import.vrm", "motion.import.vrma"],
            authorized_permissions: &["filesystem.read"],
            live: None,
            model_extensions: &["vrm"],
            motion_extensions: &["vrma"],
            source_extensions: &[],
            model: Some(companion_vrm::model::inspect),
            motion: Some(Clip::from_bytes),
            decoder: None,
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
        },
        #[cfg(target_os = "linux")]
        Registration {
            descriptor: serde_json::from_str(include_str!(
                "../../../plugins/built-in/pmx/plugin.json"
            ))?,
            name: "pmx",
            capabilities: &["model.import.pmx", "motion.import.vmd", "lighting.pbr"],
            authorized_permissions: &["filesystem.read", "process.sandbox"],
            live: None,
            model_extensions: &["pmx"],
            motion_extensions: &["vmd"],
            source_extensions: &[],
            model: Some(crate::app::rendering::native_model::inspect),
            motion: Some(crate::app::animation::vmd::decode),
            decoder: None,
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
        return Ok(motion.into_clip());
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
            ["model.import.vrm", "motion.import.vrma"]
        );
        assert_eq!(
            descriptors[1].provides,
            ["animation.decode.unity", "motion.evaluate.humanoid"]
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
