//! Application-owned importer API and trusted bundled capability registrations.
use crate::{clip::Clip, model::Model};
use anyhow::{Context, Result, ensure};
use companion_plugin_api::motion::{MotionEvaluator, MotionRig};
use companion_plugin_api::{AnimationDecoder, DecodeLimits, MotionBuffer};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::Path};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Model,
    Motion,
    AnimationSource,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub mode: String,
    pub name: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Descriptor {
    pub id: String,
    pub provides: Vec<String>,
    pub requires: Vec<String>,
    pub permissions: Vec<String>,
    pub entry: Entry,
}

pub trait ModelPackage {
    fn import_model(&self, path: &Path) -> Result<Model>;
}
pub trait MotionPackage {
    fn import_motion(&self, bytes: &[u8]) -> Result<Clip>;
}
struct Vrm;
impl ModelPackage for Vrm {
    fn import_model(&self, path: &Path) -> Result<Model> {
        crate::model::inspect(path)
    }
}
struct Vrma;
impl MotionPackage for Vrma {
    fn import_motion(&self, bytes: &[u8]) -> Result<Clip> {
        Clip::from_bytes(bytes)
    }
}

type ModelImporter = fn(&Path) -> Result<Model>;
type MotionImporter = fn(&[u8]) -> Result<Clip>;
type LiveMotionFactory = fn(&Path, MotionRig) -> Result<Box<dyn MotionEvaluator>>;

type AnimationSourceDecoder = fn(&[u8], DecodeLimits) -> Result<MotionBuffer>;

struct Registration {
    descriptor: Descriptor,
    name: &'static str,
    capabilities: &'static [&'static str],
    live: Option<LiveMotionFactory>,
    kind: Kind,
    extensions: &'static [&'static str],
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
            self.descriptor.permissions.is_empty(),
            "plugin permission is not authorized"
        );
        ensure!(
            !self.extensions.is_empty(),
            "registration has no file types"
        );
        ensure!(
            match self.kind {
                Kind::Model =>
                    self.model.is_some() && self.motion.is_none() && self.decoder.is_none(),
                Kind::Motion =>
                    self.motion.is_some() && self.model.is_none() && self.decoder.is_none(),
                Kind::AnimationSource =>
                    self.decoder.is_some() && self.model.is_none() && self.motion.is_none(),
            },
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
            descriptor: serde_json::from_str(include_str!("../plugins/builtin/vrm/plugin.json"))?,
            name: "vrm",
            capabilities: &["model.import.vrm"],
            live: None,
            kind: Kind::Model,
            extensions: &["vrm"],
            model: Some(|path| Vrm.import_model(path)),
            motion: None,
            decoder: None,
        },
        Registration {
            descriptor: serde_json::from_str(include_str!("../plugins/builtin/vrma/plugin.json"))?,
            name: "vrma",
            capabilities: &["motion.import.vrma"],
            live: None,
            kind: Kind::Motion,
            extensions: &["vrma"],
            model: None,
            motion: Some(|bytes| Vrma.import_motion(bytes)),
            decoder: None,
        },
        Registration {
            descriptor: serde_json::from_str(include_str!("../plugins/builtin/unity/plugin.json"))?,
            name: "unity",
            capabilities: &["animation.decode.unity", "motion.evaluate.humanoid"],
            live: Some(|path, rig| Ok(Box::new(companion_unity::worker::Player::bind(path, rig)?))),
            kind: Kind::AnimationSource,
            extensions: &["anim"],
            model: None,
            motion: None,
            decoder: Some(|bytes, limits| companion_unity::Unity.decode(bytes, limits)),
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

pub fn descriptors() -> Result<Vec<Descriptor>> {
    Ok(registrations()?
        .into_iter()
        .map(|entry| entry.descriptor)
        .collect())
}

pub fn default_live_motion(model: &Path) -> Result<Option<Box<dyn MotionEvaluator>>> {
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
        let development = std::path::PathBuf::from("build/plugins/unity").join(name);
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
        crate::model::motion_rig(model)?,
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
        entry.kind == kind
            && entry
                .extensions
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

pub fn model(path: &Path) -> Result<Model> {
    let registration = select_from(path, Kind::Model, registrations()?)?
        .context("no installed model plugin handles this file type")?;
    let import = registration.model.context("model API is not registered")?;
    import(path)
}

pub fn motion(path: &Path, bytes: &[u8]) -> Result<Option<Clip>> {
    let Some(registration) = select_from(path, Kind::Motion, registrations()?)? else {
        return Ok(None);
    };
    let import = registration
        .motion
        .context("motion API is not registered")?;
    Ok(Some(import(bytes)?))
}

/// Decoders return data, not playback authority. Validate provider results again at the host boundary.
pub fn animation_source(path: &Path, bytes: &[u8]) -> Result<Option<MotionBuffer>> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_providers_match_host_interfaces() -> Result<()> {
        let descriptors = descriptors()?;
        assert_eq!(descriptors.len(), 3);
        assert_eq!(descriptors[0].provides, ["model.import.vrm"]);
        assert_eq!(descriptors[1].provides, ["motion.import.vrma"]);
        assert_eq!(
            descriptors[2].provides,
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
        let mut entry = registrations()?.remove(2);
        entry.descriptor.permissions.push("filesystem.read".into());
        assert!(entry.validate().is_err());
        entry.descriptor.permissions.clear();
        entry.kind = Kind::Motion;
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
