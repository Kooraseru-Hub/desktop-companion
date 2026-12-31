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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) canonical: Option<CanonicalLink>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) audio: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CanonicalLink {
    file: String,
    source_sha256: String,
    canonical_sha256: String,
}

fn manifest_for_source(path: &Path) -> Option<Manifest> {
    let manifest = path.parent()?.join("manifest.json");
    if std::fs::metadata(&manifest).ok()?.len() > 16 * 1024 {
        return None;
    }
    let manifest: Manifest = serde_json::from_slice(&std::fs::read(manifest).ok()?).ok()?;
    (manifest.version == 1 && path.file_name()?.to_str()? == manifest.source).then_some(manifest)
}

pub(crate) fn display_name(path: &Path) -> Option<String> {
    let manifest = manifest_for_source(path)?;
    Some(
        manifest
            .display_name
            .unwrap_or_else(|| manifest.id.replace(['-', '_'], " ")),
    )
}

/// Discovers the built-in support poses used when a playlist has no saved choices.
pub(crate) fn support_poses(sitting: bool) -> crate::management::Playlist {
    fn visit(root: &Path, sitting: bool, clips: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(root) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                visit(&path, sitting, clips);
            } else if kind.is_file()
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("vrma"))
                && let Some(name) = path.file_stem().and_then(|stem| stem.to_str())
            {
                let name = name.to_ascii_uppercase();
                if (sitting && name.contains("SIT")) || (!sitting && name.contains("LAY")) {
                    clips.push(path.to_string_lossy().into_owned());
                }
            }
        }
    }
    let mut clips = Vec::new();
    if let Ok(root) = root() {
        let mate = root.join("MateEngine");
        visit(&mate.join("PET_SITTING"), sitting, &mut clips);
        if sitting {
            visit(&mate.join("PET_IDLE/ME_02/HUSBANDO"), true, &mut clips);
        }
    }
    clips.sort();
    crate::management::Playlist {
        weights: vec![1; clips.len()],
        clips,
        names: Vec::new(),
    }
}

pub(crate) fn duration_seconds(path: &Path) -> Option<f32> {
    manifest_for_source(path).map(|m| m.duration_seconds)
}

/// An MMD body motion may have a facial motion beside it with this exact name.
pub(crate) fn facial_companion(path: &Path) -> Option<PathBuf> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("vmd"))
    {
        return None;
    }
    let name = path.file_name()?.to_str()?;
    if name.to_ascii_lowercase().starts_with("facial_") {
        return None;
    }
    let companion = path.with_file_name(format!("FACIAL_{name}"));
    let metadata = std::fs::metadata(&companion).ok()?;
    (metadata.is_file() && metadata.len() <= crate::app::animation::canonical::MAX_FILE)
        .then_some(companion)
}

pub(crate) fn audio_path(path: &Path) -> Option<PathBuf> {
    if let Some(manifest) = manifest_for_source(path) {
        let audio = manifest.audio?;
        let relative = Path::new(&audio);
        if !matches!(
            relative.components().next(),
            Some(std::path::Component::Normal(_))
        ) || relative.components().count() != 1
        {
            return None;
        }
        let resolved = path.parent()?.join(relative);
        return resolved.is_file().then_some(resolved);
    }
    find_sibling_audio(path)
}

pub(crate) fn set_audio(motion_source: &Path, audio_source: Option<&Path>) -> Result<()> {
    let folder = motion_source
        .parent()
        .context("Missing motion library folder")?;
    let manifest_file = folder.join("manifest.json");
    let mut manifest =
        manifest_for_source(motion_source).context("Animation manifest is missing or invalid")?;
    if let Some(old) = manifest.audio.take() {
        let old_path = folder.join(&old);
        if old_path.is_file() {
            let _ = std::fs::remove_file(old_path);
        }
    }
    if let Some(src) = audio_source {
        let ext = src
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .filter(|ext| matches!(ext.as_str(), "wav" | "mp3" | "ogg" | "flac"))
            .context("Unsupported audio format (use .wav, .mp3, .ogg, or .flac)")?;
        let filename = format!("audio.{ext}");
        std::fs::copy(src, folder.join(&filename)).context("Copying audio file")?;
        manifest.audio = Some(filename);
    }
    let json = serde_json::to_vec_pretty(&manifest)?;
    std::fs::write(folder.join("manifest.json.tmp"), json)?;
    std::fs::rename(folder.join("manifest.json.tmp"), manifest_file)?;
    Ok(())
}

fn find_sibling_audio(motion_source: &Path) -> Option<PathBuf> {
    let dir = motion_source.parent()?;
    let entries = std::fs::read_dir(dir).ok()?;
    let mut candidates: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| {
                        matches!(
                            ext.to_ascii_lowercase().as_str(),
                            "wav" | "mp3" | "ogg" | "flac"
                        )
                    })
                && std::fs::metadata(path).is_ok_and(|meta| meta.len() <= 128 * 1024 * 1024)
        })
        .collect();
    candidates.sort();
    candidates.into_iter().next()
}

pub(crate) fn linked_canonical(
    path: &Path,
    source_sha256: &str,
) -> Result<Option<crate::app::animation::canonical::Motion>> {
    use sha2::{Digest, Sha256};
    let Some(link) = manifest_for_source(path).and_then(|manifest| manifest.canonical) else {
        return Ok(None);
    };
    if link.source_sha256 != source_sha256 {
        return Ok(None);
    }
    let relative = Path::new(&link.file);
    ensure!(
        matches!(
            relative.components().next(),
            Some(std::path::Component::Normal(_))
        ) && relative.components().count() == 1
            && relative.extension().is_some_and(|ext| ext == "dcmotion"),
        "Invalid library animation link"
    );
    let file = path
        .parent()
        .context("No library directory")?
        .join(relative);
    ensure!(
        std::fs::metadata(&file)?.len() <= crate::app::animation::canonical::MAX_FILE,
        "Linked animation exceeds the size limit"
    );
    let bytes = std::fs::read(&file)?;
    ensure!(
        format!("{:x}", Sha256::digest(&bytes)) == link.canonical_sha256,
        "Linked animation checksum mismatch"
    );
    Ok(Some(crate::app::animation::canonical::Motion::decode(
        &bytes,
    )?))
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
    let store = crate::app::preferences::Store::user()?;
    crate::app::content::providers::motion_asset(&path.canonicalize()?, &store)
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
        Some("vpd") => {
            bail!("MMD pose (.vpd) import is not implemented yet; .vmd motion files are supported")
        }
        _ => bail!("unsupported animation format; currently playable: .vrma, .vmd"),
    }
}

/// Validates and imports an animation into a named library collection.
///
/// # Errors
/// Reports invalid identifiers, source decoding failure or destination I/O errors.
pub(crate) fn import_at(root: &Path, source: &Path, id: &str) -> Result<Manifest> {
    valid_id(id)?;
    // Validate before writing anything; unsupported sources never become playable entries.
    use crate::app::animation::canonical::{self, Motion};
    use sha2::{Digest, Sha256};
    ensure!(
        std::fs::metadata(source)?.len() <= canonical::MAX_FILE,
        "Animation exceeds the import limit"
    );
    let bytes = std::fs::read(source).context("reading import source")?;
    let name = source
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| id.to_owned());
    let canonical_input = source
        .extension()
        .is_some_and(|value| value.eq_ignore_ascii_case("dcmotion"));
    let (clip, compiled) = if canonical_input {
        (Motion::decode(&bytes)?.into_clip(), None)
    } else {
        let clip = decode(source, &bytes)?;
        let compiled = Motion::compile(name.clone(), &clip, None)?.encode()?;
        (clip, Some(compiled))
    };
    let is_vmd = source
        .extension()
        .is_some_and(|value| value.eq_ignore_ascii_case("vmd"));
    let sibling_facial = facial_companion(source);
    let sibling_audio = find_sibling_audio(source);
    let audio_filename = sibling_audio.as_ref().and_then(|audio| {
        let ext = audio.extension()?.to_str()?.to_ascii_lowercase();
        Some(format!("audio.{ext}"))
    });
    let manifest = Manifest {
        version: 1,
        id: id.to_owned(),
        source: if canonical_input {
            "source.dcmotion"
        } else if is_vmd {
            "source.vmd"
        } else {
            "source.vrma"
        }
        .into(),
        format: if canonical_input {
            "dcmotion-1"
        } else if is_vmd {
            "vmd-2.0"
        } else {
            "vrma-1.0"
        }
        .into(),
        duration_seconds: clip.duration,
        humanoid_tracks: clip.tracks.len(),
        display_name: Some(name),
        canonical: compiled.as_ref().map(|compiled| CanonicalLink {
            file: "compiled.dcmotion".into(),
            source_sha256: format!("{:x}", Sha256::digest(&bytes)),
            canonical_sha256: format!("{:x}", Sha256::digest(compiled)),
        }),
        audio: audio_filename.clone(),
    };
    std::fs::create_dir_all(root)?;
    let destination = root.join(id);
    // Reserving the directory prevents concurrent imports from replacing an existing ID.
    std::fs::create_dir(&destination)
        .context("animation ID already exists or library is not writable")?;
    let result = (|| -> Result<()> {
        std::fs::write(destination.join(&manifest.source), bytes)?;
        if let Some(compiled) = compiled {
            std::fs::write(destination.join("compiled.dcmotion"), compiled)?;
        }
        if let (Some(audio_src), Some(audio_dst)) = (&sibling_audio, &audio_filename) {
            std::fs::copy(audio_src, destination.join(audio_dst))?;
        }
        if let Some(facial) = &sibling_facial {
            std::fs::copy(facial, destination.join("FACIAL_source.vmd"))?;
        }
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
        Some("--compile-motion-reference" | "--compare-motion-reference") => {
            ensure!(
                args.len() == 5,
                "usage: --compile-motion-reference MODEL POSES MOTION OUTPUT | --compare-motion-reference MODEL POSES MOTION ASSET"
            );
            let model = Path::new(&args[1]);
            let reference =
                crate::app::animation::mate::Reference::read(Path::new(&args[2]), model)?;
            let name = args[3].to_str().context("Invalid reference motion name")?;
            let path = Path::new(&args[4]);
            if args[0] == "--compile-motion-reference" {
                ensure!(
                    path.extension()
                        .is_some_and(|extension| extension == "dcmotion"),
                    "Output must be a .dcmotion file"
                );
                let motion = reference.compile_motion(model, name, 0.0)?;
                let file = std::fs::OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(path)?;
                std::io::Write::write_all(&mut &file, &motion.encode()?)?;
            } else {
                let clip = load(path)?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&reference.compare_motion(model, name, &clip)?)?
                );
            }
        }
        Some("--compile-animation") => {
            ensure!(
                (3..=4).contains(&args.len()),
                "usage: --compile-animation INPUT OUTPUT [AUTHORED_HEADING_DEGREES]"
            );
            let input = Path::new(&args[1]);
            let output = Path::new(&args[2]);
            ensure!(
                output
                    .extension()
                    .is_some_and(|extension| extension == "dcmotion"),
                "Output must be a .dcmotion file"
            );
            let heading = args
                .get(3)
                .map(|value| value.to_string_lossy().parse::<f32>())
                .transpose()?;
            ensure!(
                std::fs::metadata(input)?.len() <= crate::app::animation::canonical::MAX_FILE,
                "Animation exceeds the import limit"
            );
            let source = decode(input, &std::fs::read(input)?)?;
            let name = input
                .file_stem()
                .context("Animation filename is missing")?
                .to_string_lossy()
                .into_owned();
            let motion = crate::app::animation::canonical::Motion::compile(name, &source, heading)?;
            let file = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(output)?;
            std::io::Write::write_all(&mut &file, &motion.encode()?)?;
        }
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
    fn vmd_import_copies_its_explicitly_named_facial_companion() -> Result<()> {
        let root =
            std::env::temp_dir().join(format!("companion-facial-import-{}", std::process::id()));
        std::fs::create_dir_all(&root)?;
        let source = root.join("dance.vmd");
        let facial = root.join("FACIAL_dance.vmd");
        let mut bytes = b"Vocaloid Motion Data 0002\0\0\0\0\0".to_vec();
        bytes.resize(50, 0);
        bytes.extend_from_slice(&1u32.to_le_bytes());
        let mut bone = [0u8; 111];
        bone[..4].copy_from_slice(b"Bone");
        bone[43..47].copy_from_slice(&1.0_f32.to_le_bytes());
        bytes.extend_from_slice(&bone);
        bytes.extend_from_slice(&[0u8; 16]);
        std::fs::write(&source, &bytes)?;
        std::fs::write(&facial, &bytes)?;
        let outcome = (|| -> Result<()> {
            assert_eq!(facial_companion(&source), Some(facial.clone()));
            assert!(facial_companion(&facial).is_none());
            let library = root.join("library");
            import_at(&library, &source, "dance")?;
            let imported = resolve_at(&library, Path::new("dance"))?;
            let copied =
                facial_companion(&imported).context("missing imported facial companion")?;
            assert_eq!(std::fs::read(copied)?, bytes);
            Ok(())
        })();
        std::fs::remove_dir_all(root)?;
        outcome
    }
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
                include_bytes!("../../../content/workshop/animations/idle.vrma"),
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
