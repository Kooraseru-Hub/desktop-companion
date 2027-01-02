//! Broad phase and segment contacts for secondary-motion bones.

use bevy::math::Vec3;
use std::collections::{HashMap, HashSet};

#[derive(Clone)]
pub(crate) struct Collider {
    pub node: String,
    pub group: Option<String>,
    pub start: Vec3,
    pub end: Vec3,
    pub radius: f32,
}

pub(super) struct CollisionIndex {
    pub colliders: Vec<Collider>,
    cell_size: f32,
    cells: HashMap<(i32, i32, i32), Vec<usize>>,
    large: Vec<usize>,
}

impl CollisionIndex {
    pub fn new(colliders: Vec<Collider>, cell_size: f32) -> Self {
        let mut index = Self {
            colliders,
            cell_size: cell_size.clamp(0.05, 0.5),
            cells: HashMap::new(),
            large: Vec::new(),
        };
        for (id, collider) in index.colliders.iter().enumerate() {
            // Group size is bounded to 2x; allow room for the moving bone too.
            let padding = collider.radius * 2.0 + 0.05;
            let min = collider.start.min(collider.end) - Vec3::splat(padding);
            let max = collider.start.max(collider.end) + Vec3::splat(padding);
            if let Some((min, max)) = cells_in_box(min, max, index.cell_size) {
                for x in min.0..=max.0 {
                    for y in min.1..=max.1 {
                        for z in min.2..=max.2 {
                            index.cells.entry((x, y, z)).or_default().push(id);
                        }
                    }
                }
            } else {
                index.large.push(id);
            }
        }
        index
    }

    pub fn candidates(&self, start: Vec3, end: Vec3, radius: f32) -> Vec<usize> {
        let min = start.min(end) - Vec3::splat(radius);
        let max = start.max(end) + Vec3::splat(radius);
        let Some((min, max)) = cells_in_box(min, max, self.cell_size) else {
            return (0..self.colliders.len()).collect();
        };
        let mut found: HashSet<usize> = self.large.iter().copied().collect();
        for x in min.0..=max.0 {
            for y in min.1..=max.1 {
                for z in min.2..=max.2 {
                    if let Some(entries) = self.cells.get(&(x, y, z)) {
                        found.extend(entries.iter().copied());
                    }
                }
            }
        }
        let mut found: Vec<_> = found.into_iter().collect();
        found.sort_unstable();
        found
    }
}

#[allow(clippy::type_complexity)]
fn cells_in_box(min: Vec3, max: Vec3, size: f32) -> Option<((i32, i32, i32), (i32, i32, i32))> {
    if !min.is_finite() || !max.is_finite() {
        return None;
    }
    let cell = |value: f32| (value / size).floor() as i32;
    let min = (cell(min.x), cell(min.y), cell(min.z));
    let max = (cell(max.x), cell(max.y), cell(max.z));
    let count = (i64::from(max.0) - i64::from(min.0) + 1)
        .saturating_mul(i64::from(max.1) - i64::from(min.1) + 1)
        .saturating_mul(i64::from(max.2) - i64::from(min.2) + 1);
    (count > 0 && count <= 512).then_some((min, max))
}

/// Pushes the moving segment away from a capsule while preserving its length.
/// Returns `None` if the segments do not overlap.
pub(super) fn project(start: Vec3, end: Vec3, collider: &Collider, radius: f32) -> Option<Vec3> {
    let u = end - start;
    let v = collider.end - collider.start;
    let w = start - collider.start;
    let a = u.dot(u);
    let c = v.dot(v);
    if a < 1.0e-10 {
        return None;
    }
    let b = u.dot(v);
    let d = u.dot(w);
    let e = v.dot(w);
    let denominator = a * c - b * b;
    let mut along = if denominator.abs() > 1.0e-10 {
        ((b * e - c * d) / denominator).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut other = if c > 1.0e-10 {
        ((b * along + e) / c).clamp(0.0, 1.0)
    } else {
        0.0
    };
    along = ((b * other - d) / a).clamp(0.0, 1.0);
    if c > 1.0e-10 {
        other = ((b * along + e) / c).clamp(0.0, 1.0);
    }
    // A fixed root embedded in a collider cannot be separated by rotating its
    // tip. Trying to resolve that contact can flip entire clothing panels.
    if along < 0.1 {
        return None;
    }
    let on_bone = start + u * along;
    let on_collider = collider.start + v * other;
    let delta = on_bone - on_collider;
    let distance = delta.length();
    if distance >= radius {
        return None;
    }
    let normal = delta
        .try_normalize()
        .or_else(|| u.cross(v).try_normalize())
        .or_else(|| u.cross(Vec3::Y).try_normalize())
        .or_else(|| u.cross(Vec3::X).try_normalize())?;
    let shift = ((radius - distance) / along.max(0.1)).min(a.sqrt() * 2.0);
    let direction = (end + normal * shift - start).try_normalize()?;
    Some(start + direction * a.sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broad_phase_finds_long_and_nearby_capsules_without_returning_distant_ones() {
        let collider = |node: &str, a, b| Collider {
            node: node.into(),
            group: None,
            start: a,
            end: b,
            radius: 0.02,
        };
        let index = CollisionIndex::new(
            vec![
                collider("near", Vec3::ZERO, Vec3::X),
                collider("far", Vec3::splat(10.0), Vec3::splat(10.01)),
                collider("long", Vec3::splat(-10.0), Vec3::splat(10.0)),
            ],
            0.1,
        );
        let found = index.candidates(Vec3::ZERO, Vec3::Y * 0.2, 0.01);
        assert!(found.contains(&0));
        assert!(!found.contains(&1));
        assert!(found.contains(&2));
    }

    #[test]
    fn crossing_bones_are_projected_and_length_is_preserved() {
        let collider = Collider {
            node: "other".into(),
            group: None,
            start: Vec3::new(0.5, -1.0, 0.0),
            end: Vec3::new(0.5, 1.0, 0.0),
            radius: 0.1,
        };
        let end = project(Vec3::ZERO, Vec3::X, &collider, 0.1).unwrap();
        assert!((end.length() - 1.0).abs() < 1.0e-5);
        assert!(end.z.abs() > 0.01);
    }
}
