//! Desktop root-motion analysis and correction. Authored tracks remain immutable.

mod analysis;
mod detection;
mod evaluation;
mod resolution;

pub(crate) use analysis::{FileRevision, file_revision};
pub(crate) use detection::median;
pub(crate) use evaluation::RootCurve;
pub(crate) use resolution::{Resolution, resolve};

#[cfg(all(test, target_os = "linux"))]
mod visual_tests;

/// Group origin in the same VMD basis as cut resolution. Keep Y tied to
/// the desktop floor: imported hip samples already carry vertical motion.
pub(crate) fn desktop_formation(
    performers: &[crate::management::ActivePerformer],
) -> Vec<bevy::math::Vec3> {
    use bevy::math::Vec3;
    let distinct = performers
        .windows(2)
        .any(|pair| pair[0].motion_path != pair[1].motion_path);
    let authored = distinct
        .then(|| {
            performers
                .iter()
                .map(|performer| authored_origin(&performer.motion_path))
                .collect::<Option<Vec<_>>>()
        })
        .flatten();
    let mut points = authored.unwrap_or_else(|| {
        let offsets: Vec<_> = performers
            .iter()
            .map(|p| Vec3::new(p.offset_x, 0.0, p.offset_z))
            .collect();
        if offsets
            .windows(2)
            .any(|pair| pair[0].distance_squared(pair[1]) > 0.0001)
        {
            offsets
        } else {
            (0..performers.len()).map(|i| Vec3::X * i as f32).collect()
        }
    });
    if !points.is_empty() {
        let center = points.iter().copied().sum::<Vec3>() / points.len() as f32;
        for point in &mut points {
            *point = Vec3::new(point.x - center.x, 0.0, point.z - center.z);
        }
    }
    points
}

/// Absolute horizontal placement before the VMD's hip travel is applied.
pub(crate) fn authored_origin(motion: &str) -> Option<bevy::math::Vec3> {
    let path = std::path::Path::new(motion);
    let stamp = file_revision(path);
    let origin = analysis::analyze(path, stamp.as_ref())?.roots[0];
    Some(bevy::math::Vec3::new(origin.x, 0.0, origin.z))
}
