//! Read-only CPU physics validation oracle (A5.4 foundation).
//!
//! Reports pairwise overlaps and swept crossings in millimeters without
//! mutating any committed pose or simulation state.

use crate::scene::ColliderCapsule;
use crate::springs::closest_segment_distance;
use serde::{Deserialize, Serialize};

/// One detected overlap between two non-excluded capsules.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct ContactReport {
    pub first_actor: String,
    pub first_node: String,
    pub second_actor: String,
    pub second_node: String,
    pub penetration_mm: f32,
}

/// Summary of a read-only scene validation pass.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct ValidationReport {
    pub checked_pairs: u64,
    pub ignored_allowed_overlaps: u64,
    pub contacts: Vec<ContactReport>,
    pub max_penetration_mm: f32,
}

/// Evaluates all collider pairs without modifying scene state.
///
/// Intentional, rest or layered overlaps marked with `allowed_overlap` are
/// counted separately rather than reported as defects.
pub fn validate_scene(capsules: &[ColliderCapsule]) -> ValidationReport {
    let mut report = ValidationReport::default();
    for i in 0..capsules.len() {
        for j in (i + 1)..capsules.len() {
            let a = &capsules[i];
            let b = &capsules[j];
            if a.actor == b.actor && a.node == b.node {
                continue;
            }
            if a.allowed_overlap || b.allowed_overlap {
                report.ignored_allowed_overlaps += 1;
                continue;
            }
            report.checked_pairs += 1;
            let dist = closest_segment_distance(a.start, a.end, b.start, b.end);
            let threshold = a.radius.max(0.0) + b.radius.max(0.0);
            let pen_mm = (threshold - dist) * 1000.0;
            if pen_mm > 0.0 {
                report.max_penetration_mm = report.max_penetration_mm.max(pen_mm);
                report.contacts.push(ContactReport {
                    first_actor: a.actor.0.clone(),
                    first_node: a.node.clone(),
                    second_actor: b.actor.0.clone(),
                    second_node: b.node.clone(),
                    penetration_mm: pen_mm,
                });
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::ActorId;
    use glam::Vec3;

    #[test]
    fn oracle_reports_penetration_in_mm_and_skips_allowed_overlaps() {
        let cap = |actor: &str, node: &str, x: f32, allowed: bool| ColliderCapsule {
            actor: ActorId(actor.into()),
            node: node.into(),
            group: None,
            start: Vec3::new(x, 0.0, 0.0),
            end: Vec3::new(x, 0.3, 0.0),
            radius: 0.05,
            allowed_overlap: allowed,
        };
        let report = validate_scene(&[
            cap("a", "skirt", 0.0, false),
            cap("b", "hand", 0.06, false),
            cap("a", "hair_rest", 0.01, true),
        ]);
        assert_eq!(report.checked_pairs, 1);
        assert_eq!(report.ignored_allowed_overlaps, 2);
        assert_eq!(report.contacts.len(), 1);
        assert!((report.contacts[0].penetration_mm - 40.0).abs() < 0.01);
        assert!((report.max_penetration_mm - 40.0).abs() < 0.01);
    }
}
