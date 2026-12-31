//! Private, durable evidence store shared by independent local clients.
use crate::diagnostics::{self as api, *};
use crate::hosts::implementation::diagnostics as transport;
use base64::Engine;
use image::ImageEncoder;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, DirBuilder, File, OpenOptions},
    io::{Read, Seek, SeekFrom},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::PathBuf,
    time::Duration,
};

const MAX_IMAGE: u64 = 4 * 1024 * 1024;
const MAX_STORE: u64 = 512 * 1024 * 1024;
const RETENTION: Duration = Duration::from_secs(24 * 60 * 60);

fn internal(error: impl std::fmt::Display) -> Fault {
    Fault::new(Code::InternalError, error.to_string())
}

fn store() -> api::Result<(PathBuf, File)> {
    let path = transport::root().map_err(internal)?.join("artifacts");
    match DirBuilder::new().mode(0o700).create(&path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(internal(error)),
    }
    if !fs::symlink_metadata(&path).map_err(internal)?.is_dir() {
        return Err(Fault::new(
            Code::InternalError,
            "Artifact store is not a directory",
        ));
    }
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path.join("lock"))
        .map_err(internal)?;
    lock.lock().map_err(internal)?;
    Ok((path, lock))
}

pub(crate) fn save(sample: Sample, image: bevy::image::Image) -> api::Result<CaptureResult> {
    let image = image
        .try_into_dynamic()
        .map_err(|error| Fault::new(Code::CaptureFailed, error.to_string()))?;
    save_pixels(sample, image, CaptureSource::RendererOutput, "unmatched")
}

pub(crate) fn save_pixels(
    sample: Sample,
    image: image::DynamicImage,
    source: CaptureSource,
    correlation: &str,
) -> api::Result<CaptureResult> {
    let image = if image.width() > 1280 || image.height() > 720 {
        image.thumbnail(1280, 720)
    } else {
        image
    };
    let pixels = image.into_rgba8();
    let (width, height) = pixels.dimensions();
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut bytes)
        .write_image(&pixels, width, height, image::ExtendedColorType::Rgba8)
        .map_err(|error| Fault::new(Code::CaptureFailed, error.to_string()))?;
    let size_bytes = bytes.len() as u64;
    if size_bytes > MAX_IMAGE {
        return Err(Fault::new(
            Code::QuotaExceeded,
            "PNG exceeds the per-image quota",
        ));
    }
    let (path, _lock) = store()?;
    let mut total = 0;
    for entry in fs::read_dir(&path).map_err(internal)? {
        let entry = entry.map_err(internal)?;
        if !entry.file_type().map_err(internal)?.is_dir()
            || !entry.file_name().to_string_lossy().starts_with("image-")
        {
            continue;
        }
        if entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|time| time.elapsed().ok())
            .is_some_and(|age| age >= RETENTION)
        {
            fs::remove_dir_all(entry.path()).map_err(internal)?;
        } else if let Ok(metadata) = fs::metadata(entry.path().join("image.png")) {
            total += metadata.len();
        }
    }
    if total + size_bytes > MAX_STORE {
        return Err(Fault::new(Code::QuotaExceeded, "Evidence storage is full"));
    }
    let directory = tempfile::Builder::new()
        .prefix("image-")
        .tempdir_in(path)
        .map_err(internal)?;
    fs::write(directory.path().join("image.png"), &bytes).map_err(internal)?;
    let id = directory
        .path()
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| Fault::new(Code::InternalError, "Invalid artifact ID"))?
        .to_owned();
    let artifact = Artifact {
        id,
        sha256: format!("{:x}", Sha256::digest(&bytes)),
        mime_type: "image/png".into(),
        size_bytes,
        width,
        height,
        source,
        correlation: correlation.into(),
        sample,
    };
    fs::write(
        directory.path().join("artifact.json"),
        serde_json::to_vec(&artifact).map_err(internal)?,
    )
    .map_err(internal)?;
    let _ = directory.keep();
    Ok(CaptureResult { artifact })
}

pub(crate) fn read(args: ArtifactRead) -> api::Result<ArtifactChunk> {
    if !(1..=256 * 1024).contains(&args.max_bytes)
        || !args.artifact_id.starts_with("image-")
        || args.artifact_id.len() > 64
        || !args
            .artifact_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return Err(Fault::new(
            Code::InvalidRequest,
            "Invalid artifact ID or chunk size",
        ));
    }
    let (path, _lock) = store()?;
    let directory = path.join(&args.artifact_id);
    let expired = fs::symlink_metadata(&directory)
        .ok()
        .filter(|metadata| metadata.is_dir())
        .and_then(|metadata| metadata.modified().ok())
        .and_then(|time| time.elapsed().ok())
        .is_none_or(|age| age >= RETENTION);
    if expired {
        return Err(Fault::new(
            Code::ArtifactExpired,
            "Artifact expired or does not exist",
        ));
    }
    let mut file = File::open(directory.join("image.png")).map_err(internal)?;
    let size = file.metadata().map_err(internal)?.len();
    if args.offset > size {
        return Err(Fault::new(
            Code::InvalidRequest,
            "Artifact offset beyond end of file",
        ));
    }
    file.seek(SeekFrom::Start(args.offset)).map_err(internal)?;
    let mut bytes = Vec::new();
    file.take(args.max_bytes.into())
        .read_to_end(&mut bytes)
        .map_err(internal)?;
    Ok(ArtifactChunk {
        offset: args.offset,
        eof: args.offset + bytes.len() as u64 == size,
        data_base64: base64::engine::general_purpose::STANDARD.encode(&bytes),
    })
}
