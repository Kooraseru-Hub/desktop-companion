//! User-owned animation library and the shared format-import boundary.
use crate::app::clip::Clip;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Persisted identity and source metadata for an imported animation collection.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    pub(crate) version: u32,
    pub(crate) id: String,
    pub(crate) source: String,
    pub(crate) format: String,
    pub(crate) duration_seconds: f32,
    pub(crate) humanoid_tracks: usize,
}

/// Resolves the user animation-library directory, honoring an explicit override.
///
/// # Errors
/// Reports unavailable user-directory environment values.
pub(crate) fn root() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("DESKTOP_COMPANION_ANIMATIONS") {
        return Ok(PathBuf::from(path));
    }
    #[cfg(target_os = "windows")]
    let base = PathBuf::from(std::env::var_os("APPDATA").context("APPDATA is unset")?);
    #[cfg(target_os = "macos")]
    let base = PathBuf::from(std::env::var_os("HOME").context("HOME is unset")?)
        .join("Library/Application Support");
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let base = match std::env::var_os("XDG_DATA_HOME") {
        Some(path) if Path::new(&path).is_absolute() => PathBuf::from(path),
        _ => PathBuf::from(std::env::var_os("HOME").context("HOME is unset")?).join(".local/share"),
    };
    Ok(base.join("desktop-companion/animations"))
}

/// Remembered animation locators, distinct from whether their files currently exist.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Selection {
    pub(crate) version: u32,
    #[serde(default)]
    pub(crate) idle: Option<String>,
    pub(crate) walk: Option<String>,
    #[serde(default)]
    pub(crate) mate_reference: Option<String>,
}

impl Default for Selection {
    fn default() -> Self {
        Self {
            version: 1,
            idle: None,
            walk: None,
            mate_reference: None,
        }
    }
}

/// Reads the shared animation preference, importing legacy choices without overwriting newer ones.
///
/// # Errors
/// Reports invalid stored preferences or legacy selection data.
pub(crate) fn selection() -> Result<Selection> {
    let mut store = crate::app::preferences::Store::user()?;
    if store.get::<Selection>("animation.selection")?.is_none() {
        let path = root()?.join("playback.json");
        let mut values = serde_json::Map::new();
        if path.is_file() {
            ensure!(
                std::fs::metadata(&path)?.len() <= 64 * 1024,
                "legacy animation selection exceeds budget"
            );
            let selected: Selection = serde_json::from_slice(&std::fs::read(path)?)?;
            ensure!(
                selected.version == 1,
                "unsupported legacy animation selection"
            );
            values.insert(
                "animation.selection".into(),
                serde_json::to_value(selected)?,
            );
        }
        store.import("animation-playback", &values)?;
    }
    Ok(store.get("animation.selection")?.unwrap_or_default())
}

fn valid_id(id: &str) -> Result<()> {
    ensure!(
        !id.is_empty()
            && id.len() <= 80
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'),
        "animation ID must contain 1–80 ASCII letters, digits, underscores or hyphens"
    );
    Ok(())
}

/// Resolves a direct motion path or library identity against a specific library root.
///
/// # Errors
/// Rejects missing or invalid collection entries and escaping resource paths.
pub(crate) fn resolve_at(root: &Path, input: &Path) -> Result<PathBuf> {
    if input.is_file() {
        return Ok(input.to_owned());
    }
    let id = input.to_str().context("invalid animation ID")?;
    valid_id(id)?;
    let folder = root.join(id);
    let manifest: Manifest = serde_json::from_slice(
        &std::fs::read(folder.join("manifest.json"))
            .context("animation ID not found in library")?,
    )?;
    ensure!(
        manifest.version == 1 && manifest.id == id,
        "invalid animation manifest"
    );
    // Manifest sources are local filenames, never absolute paths or parent traversals.
    ensure!(
        Path::new(&manifest.source).components().count() == 1
            && matches!(
                Path::new(&manifest.source).components().next(),
                Some(std::path::Component::Normal(_))
            ),
        "animation source must be a filename"
    );
    Ok(folder.join(manifest.source))
}

/// Resolves and decodes a selected animation through registered motion support.
///
/// # Errors
/// Reports missing input, unavailable support or invalid motion content.
pub(crate) fn load(input: &Path) -> Result<Clip> {
    let path = resolve_at(&root()?, input)?;
    let bytes = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
    decode(&path, &bytes)
}

/// Decodes supplied motion bytes with the provider selected for the input identity.
///
/// # Errors
/// Rejects unsupported or malformed animation data.
pub(crate) fn decode(path: &Path, bytes: &[u8]) -> Result<Clip> {
    if let Some(clip) = crate::app::content::providers::motion(path, bytes)? {
        return Ok(clip);
    }
    if let Some(buffer) = crate::app::content::providers::animation_source(path, bytes)? {
        bail!(
            "{}: Unity plugin decoded {} source curves; skeletal playback requires {:?}. General source-clip evaluation is unavailable; the optional development worker only evaluates its bundled demo clips. No animation was substituted",
            buffer.name,
            buffer.channels.len(),
            buffer.requirements
        );
    }
    match path
        .extension()
        .and_then(|x| x.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("unitypackage") => bail!(
            "Unity package import is not implemented: archive assets, GUID links and avatar dependencies must be resolved before evaluating clips"
        ),
        Some("vmd" | "vpd") => bail!(
            "MMD motion recognized by extension: bone mapping, interpolation and MMD constraints are not implemented"
        ),
        _ => bail!(
            "unsupported animation format; currently playable: .vrma (Unity and MMD adapters are pending)"
        ),
    }
}

/// Validates and imports an animation into a named library collection.
///
/// # Errors
/// Reports invalid identifiers, source decoding failure or destination I/O errors.
pub(crate) fn import_at(root: &Path, source: &Path, id: &str) -> Result<Manifest> {
    valid_id(id)?;
    // Validate before writing anything; unsupported sources never become playable entries.
    let bytes = std::fs::read(source).context("reading import source")?;
    let clip = decode(source, &bytes)?;
    let manifest = Manifest {
        version: 1,
        id: id.to_owned(),
        source: "source.vrma".to_owned(),
        format: "vrma-1.0".to_owned(),
        duration_seconds: clip.duration,
        humanoid_tracks: clip.tracks.len(),
    };
    std::fs::create_dir_all(root)?;
    let destination = root.join(id);
    // Reserving the directory prevents concurrent imports from replacing an existing ID.
    std::fs::create_dir(&destination)
        .context("animation ID already exists or library is not writable")?;
    let result = (|| -> Result<()> {
        std::fs::write(destination.join(&manifest.source), bytes)?;
        let json = serde_json::to_vec_pretty(&manifest)?;
        std::fs::write(destination.join("manifest.json.tmp"), json)?;
        std::fs::rename(
            destination.join("manifest.json.tmp"),
            destination.join("manifest.json"),
        )?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = std::fs::remove_dir_all(&destination);
        return Err(error);
    }
    Ok(manifest)
}

/// Commands run before desktop/GPU initialization, also on machines without Wayland.
pub(crate) fn command() -> Result<bool> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.first().and_then(|x| x.to_str()) {
        Some("--check-live-motion") => {
            ensure!(args.len() == 2, "usage: --check-live-motion MODEL.vrm");
            let provider =
                crate::app::content::providers::default_live_motion(Path::new(&args[1]))?
                    .context("no built-in Unity worker installed")?;
            let mut total = std::time::Duration::ZERO;
            let mut maximum = std::time::Duration::ZERO;
            let mut count = 0;
            for frame in 0..120 {
                let seconds = frame as f32 / 60.0;
                let started = std::time::Instant::now();
                let pose = provider.sample(companion_plugin_api::motion::MotionSample {
                    idle_time: seconds,
                    walk_time: seconds % provider.walk_duration(),
                    blend: if frame < 40 {
                        0.0
                    } else if frame < 80 {
                        0.5
                    } else {
                        1.0
                    },
                    direction: if frame % 2 == 0 { 1.0 } else { -1.0 },
                    foot_ik: true,
                })?;
                // Exercise host-side binding as well as the provider's validation.
                for joint in &pose {
                    let _: serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName =
                        serde_json::from_value(serde_json::Value::String(joint.bone.clone()))?;
                }
                count += pose.len();
                let elapsed = started.elapsed();
                total += elapsed;
                maximum = maximum.max(elapsed);
            }
            println!(
                "{}",
                serde_json::json!({"provider":"org.desktop-companion.unity", "frames":120,
                "joint_samples":count,"mean_ms":total.as_secs_f64()*1000.0/120.0,"max_ms":maximum.as_secs_f64()*1000.0})
            );
        }
        Some("--decode-animation") => {
            ensure!(
                args.len() == 2 || args.len() == 3,
                "usage: --decode-animation FILE.anim [SECONDS]"
            );
            let path = Path::new(&args[1]);
            let limits = companion_plugin_api::DecodeLimits::default();
            use std::io::Read;
            let file = std::fs::File::open(path).context("opening source animation")?;
            let mut bytes = Vec::new();
            file.take(limits.bytes as u64 + 1).read_to_end(&mut bytes)?;
            let buffer = crate::app::content::providers::animation_source(path, &bytes)?
                .context("no registered decoder for this source")?;
            let time = if args.len() == 3 {
                args[2]
                    .to_str()
                    .context("invalid sample time")?
                    .parse::<f32>()?
            } else {
                0.0
            };
            let values = buffer.sample_clamped(time)?;
            let channels:Vec<_>=buffer.channels.iter().zip(values).map(|(channel,value)| serde_json::json!({
                "path":channel.path,"target":channel.target,"property":channel.property,"keys":channel.keys.len(),"value":value,"source_wrap":channel.source_wrap
            })).collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "name":buffer.name,"duration":buffer.duration(),"looping":buffer.looping,
                    "evaluation_requirements":buffer.requirements,"playback_supported":false,
                    "sampling":"clip time with explicitly clamped curve bounds","sample_time":time,"channels":channels
                }))?
            );
        }
        Some("--check-mate-reference") => {
            ensure!(
                args.len() == 3,
                "usage: --check-mate-reference FILE MODEL.vrm"
            );
            let model = Path::new(&args[2]);
            let reference =
                crate::app::animation::mate::Reference::load(Path::new(&args[1]), model)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&reference.compare_fk(model)?)?
            );
        }
        Some("--set-walk-animation") => {
            ensure!(args.len() == 2, "usage: --set-walk-animation FILE_OR_ID");
            let input = Path::new(&args[1]);
            load(input)?;
            let value = if input.is_file() {
                input
                    .canonicalize()?
                    .to_str()
                    .context("animation path must be UTF-8")?
                    .to_owned()
            } else {
                args[1].to_str().context("invalid animation ID")?.to_owned()
            };
            let selected = Selection {
                version: 1,
                idle: None,
                walk: Some(value),
                mate_reference: None,
            };
            crate::app::preferences::Store::user()?.set("animation.selection", &selected)?;
            println!("Walk selection saved; restart the companion to apply it");
        }
        Some("--list-packages") => {
            ensure!(args.len() == 1, "usage: --list-packages");
            println!(
                "{}",
                serde_json::to_string_pretty(&crate::app::content::providers::descriptors()?)?
            );
        }
        Some("--import-animation") => {
            ensure!(args.len() == 3, "usage: --import-animation FILE ID");
            let manifest = import_at(
                &root()?,
                Path::new(&args[1]),
                args[2].to_str().context("invalid ID")?,
            )?;
            println!("{}", serde_json::to_string_pretty(&manifest)?);
        }
        Some("--list-animations") => {
            ensure!(args.len() == 1, "usage: --list-animations");
            let root = root()?;
            println!("Library: {}", root.display());
            if root.exists() {
                let mut folders: Vec<_> =
                    std::fs::read_dir(&root)?.collect::<std::io::Result<_>>()?;
                folders.sort_by_key(|entry| entry.file_name());
                for folder in folders {
                    let path = folder.path().join("manifest.json");
                    if path.is_file() {
                        let manifest: Manifest = serde_json::from_slice(&std::fs::read(&path)?)
                            .with_context(|| format!("invalid manifest {}", path.display()))?;
                        println!(
                            "{}\t{}\t{:.3}s",
                            manifest.id, manifest.format, manifest.duration_seconds
                        );
                    }
                }
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn library_round_trip_and_rejections() -> Result<()> {
        let fixture: serde_json::Value = serde_json::from_str(include_str!("tests/motions.json"))?;
        for id in fixture["invalid_ids"].as_array().unwrap() {
            assert!(valid_id(id.as_str().unwrap()).is_err());
        }
        let root =
            std::env::temp_dir().join(format!("companion-motion-test-{}", std::process::id()));
        std::fs::create_dir(&root)?;
        let outcome = (|| -> Result<()> {
            let source = root.join("input.vrma");
            std::fs::write(
                &source,
                include_bytes!("../../../assets/workshop/animations/idle.vrma"),
            )?;
            let library = root.join("library");
            import_at(&library, &source, "idle")?;
            assert!(import_at(&library, &source, "idle").is_err());
            let path = resolve_at(&library, Path::new("idle"))?;
            assert_eq!(std::fs::read(&path)?, std::fs::read(source)?);
            assert!(decode(&path, &std::fs::read(path.clone())?).is_ok());
            for case in fixture["unsupported"].as_array().unwrap() {
                let error = decode(
                    Path::new(case["file"].as_str().unwrap()),
                    case["contents"].as_str().unwrap().as_bytes(),
                )
                .err()
                .unwrap();
                assert!(error.to_string().contains(case["error"].as_str().unwrap()));
            }
            Ok(())
        })();
        std::fs::remove_dir_all(root)?;
        outcome
    }
}
