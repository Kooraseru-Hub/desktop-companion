use bevy::math::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

pub(super) const FPS: f32 = 30.0;
pub(super) const ROOT_UNIT: f32 = companion_pmx::vmd::CANONICAL_HIPS_HEIGHT;
const ANALYSIS_REVISION: u32 = 1;

/// A cheap revision for in-process caches. Metadata and content changes must
/// invalidate both successful reads and prior failures.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct FileRevision {
    size: u64,
    modified: Option<std::time::SystemTime>,
    #[cfg(unix)]
    changed: (i64, i64, u64),
}

pub(crate) fn file_revision(path: &Path) -> Option<FileRevision> {
    let metadata = path.metadata().ok().filter(|m| m.is_file())?;
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    Some(FileRevision {
        size: metadata.len(),
        modified: metadata.modified().ok(),
        #[cfg(unix)]
        changed: (metadata.ctime(), metadata.ctime_nsec(), metadata.ino()),
    })
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Analysis {
    pub revision: String,
    pub times: Vec<f32>,
    pub roots: Vec<Vec3>,
    pub hips: Vec<Vec3>,
    pub headings: Vec<Quat>,
}

pub(super) fn heading(rotation: Quat) -> Quat {
    let forward = rotation * Vec3::Z;
    let right = rotation * Vec3::X;
    let yaw = if forward.x.hypot(forward.z) > 0.01 {
        forward.x.atan2(forward.z)
    } else {
        (-right.z).atan2(right.x)
    };
    Quat::from_rotation_y(yaw)
}

pub(super) fn analyze(path: &Path, stamp: Option<&FileRevision>) -> Option<Arc<Analysis>> {
    let stamp = stamp?;
    type Entry = (FileRevision, Option<Arc<Analysis>>);
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Entry>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some((_, analysis)) = cache
        .lock()
        .ok()
        .and_then(|cache| cache.get(path).filter(|(key, _)| key == stamp).cloned())
    {
        return analysis;
    }
    let result = compile_analysis(path, stamp).map(Arc::new);
    if let Ok(mut cache) = cache.lock() {
        if cache.len() >= 64 {
            cache.clear();
        }
        cache.insert(path.to_owned(), (stamp.clone(), result.clone()));
    }
    result
}

fn compile_analysis(path: &Path, stamp: &FileRevision) -> Option<Analysis> {
    if !crate::app::emotes::is_vmd_path(path)
        || stamp.size > crate::app::animation::canonical::MAX_FILE
    {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let revision = format!("{:x}", Sha256::digest(&bytes));
    let cache_path = crate::app::preferences::root().ok().map(|root| {
        root.join("motion-cache")
            .join(format!("root-{ANALYSIS_REVISION}"))
            .join(format!("{revision}.json"))
    });
    if let Some(cached) = cache_path
        .as_ref()
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice::<Analysis>(&bytes).ok())
        .filter(|record| record.revision == revision && record.valid())
    {
        return Some(cached);
    }

    let motion = companion_pmx::vmd::sample_vmd_motion(&bytes).ok()?;
    let record = Analysis {
        revision,
        times: motion.times,
        roots: motion.root_positions.into_iter().map(Vec3::from).collect(),
        hips: motion
            .hips_offsets
            .into_iter()
            .map(|offset| Vec3::from(offset) * ROOT_UNIT)
            .collect(),
        headings: motion
            .root_rotations
            .into_iter()
            .map(|q| heading(Quat::from_array(q)))
            .collect(),
    };
    if !record.valid() {
        return None;
    }
    if let Some(path) = cache_path
        && let Some(directory) = path.parent()
        && std::fs::create_dir_all(directory).is_ok()
        && let Ok(bytes) = serde_json::to_vec(&record)
    {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let temporary =
            path.with_extension(format!("{}.{}.tmp", std::process::id(), stamp.as_nanos()));
        if std::fs::write(&temporary, bytes).is_ok() {
            let _ = std::fs::rename(&temporary, path);
        }
        let _ = std::fs::remove_file(temporary);
    }
    Some(record)
}

impl Analysis {
    fn valid(&self) -> bool {
        let count = self.times.len();
        count > 1
            && self.roots.len() == count
            && self.hips.len() == count
            && self.headings.len() == count
            && self
                .times
                .windows(2)
                .all(|pair| pair[0].is_finite() && pair[0] < pair[1] && pair[1].is_finite())
            && self
                .roots
                .iter()
                .chain(&self.hips)
                .all(|point| point.is_finite())
            && self
                .headings
                .iter()
                .all(|rotation| rotation.is_finite() && rotation.is_normalized())
    }
}
