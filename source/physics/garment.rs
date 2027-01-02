//! Conditional low-resolution CPU XPBD garment panel pilot (A6.3).
//!
//! Disabled by default. Only promoted for a specific island when A6.1 and A5
//! controls leave a labelled recurring defect and topology passes validation.
//! Falls back to the accepted spring/rigid solution per island on failure.

use crate::scene::ColliderCapsule;
use crate::springs::closest_segment_distance;
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Explicit gate controlling the experimental XPBD garment pilot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct GarmentPilotPolicy {
    pub enabled: bool,
    pub substeps: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DistanceConstraint {
    pub a: usize,
    pub b: usize,
    pub rest_length: f32,
    /// Inverse stiffness in m/N (`0.0` = inextensible).
    pub compliance: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GarmentParticle {
    pub position: Vec3,
    pub prev_position: Vec3,
    pub inv_mass: f32,
    pub radius: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GarmentMetrics {
    pub max_stretch_ratio: f32,
    pub max_penetration_m: f32,
    pub contact_count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GarmentTopologyError {
    EmptyMesh,
    NoPinnedAnchor,
    InvalidConstraintEndpoint { index: usize },
    SelfConstraint { index: usize },
    DegenerateRestLength { index: usize },
}

/// Validates garment topology before enabling the XPBD pilot for an island.
/// Infeasible islands fall back cleanly to the accepted spring/rigid solution.
pub fn validate_garment_topology(
    particles: &[GarmentParticle],
    constraints: &[DistanceConstraint],
) -> Result<(), GarmentTopologyError> {
    if particles.is_empty() || constraints.is_empty() {
        return Err(GarmentTopologyError::EmptyMesh);
    }
    if !particles.iter().any(|p| p.inv_mass <= 0.0) {
        return Err(GarmentTopologyError::NoPinnedAnchor);
    }
    for (index, c) in constraints.iter().enumerate() {
        if c.a >= particles.len() || c.b >= particles.len() {
            return Err(GarmentTopologyError::InvalidConstraintEndpoint { index });
        }
        if c.a == c.b {
            return Err(GarmentTopologyError::SelfConstraint { index });
        }
        if !c.rest_length.is_finite() || c.rest_length <= 1.0e-5 {
            return Err(GarmentTopologyError::DegenerateRestLength { index });
        }
    }
    Ok(())
}

/// Solves one fixed tick of a low-resolution XPBD garment panel with pin vertices,
/// distance constraints, and capsule collision projection.
pub fn step_garment_xpbd(
    particles: &mut [GarmentParticle],
    constraints: &[DistanceConstraint],
    colliders: &[ColliderCapsule],
    gravity: Vec3,
    fixed_dt: f32,
    substeps: u32,
) -> GarmentMetrics {
    let steps = substeps.clamp(1, 8);
    let dt = fixed_dt.max(1.0e-5) / steps as f32;
    let dt2 = dt * dt;
    let mut metrics = GarmentMetrics::default();

    for _ in 0..steps {
        for p in particles.iter_mut() {
            if p.inv_mass <= 0.0 {
                continue;
            }
            let vel = (p.position - p.prev_position) * 0.99;
            p.prev_position = p.position;
            p.position += vel + gravity * dt2;
        }

        // XPBD distance projection.
        for c in constraints {
            if c.a >= particles.len() || c.b >= particles.len() || c.a == c.b {
                continue;
            }
            let wa = particles[c.a].inv_mass;
            let wb = particles[c.b].inv_mass;
            let w_sum = wa + wb;
            if w_sum <= 1.0e-8 {
                continue;
            }
            let delta = particles[c.b].position - particles[c.a].position;
            let dist = delta.length();
            if dist <= 1.0e-6 {
                continue;
            }
            let error = dist - c.rest_length.max(1.0e-5);
            let alpha = c.compliance.max(0.0) / dt2;
            let lambda = -error / (w_sum + alpha);
            let dir = delta / dist;
            let corr = dir * lambda;
            particles[c.a].position -= corr * wa;
            particles[c.b].position += corr * wb;
        }

        // Capsule projection keeping pinned vertices immutable.
        for p in particles.iter_mut() {
            if p.inv_mass <= 0.0 {
                continue;
            }
            for col in colliders {
                let threshold = p.radius.max(0.0) + col.radius.max(0.0);
                let dist = closest_segment_distance(p.position, p.position, col.start, col.end);
                if dist < threshold {
                    let seg = col.end - col.start;
                    let t = if seg.length_squared() > 1.0e-10 {
                        ((p.position - col.start).dot(seg) / seg.length_squared()).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let closest = col.start + seg * t;
                    let push_dir = (p.position - closest).try_normalize().unwrap_or(Vec3::Z);
                    p.position = closest + push_dir * threshold;
                    metrics.contact_count = metrics.contact_count.saturating_add(1);
                }
            }
        }
    }

    for c in constraints {
        if c.a < particles.len() && c.b < particles.len() && c.rest_length > 1.0e-5 {
            let ratio = particles[c.a].position.distance(particles[c.b].position) / c.rest_length;
            metrics.max_stretch_ratio = metrics.max_stretch_ratio.max(ratio);
        }
    }
    for p in particles.iter() {
        for col in colliders {
            let threshold = p.radius.max(0.0) + col.radius.max(0.0);
            let dist = closest_segment_distance(p.position, p.position, col.start, col.end);
            metrics.max_penetration_m = metrics.max_penetration_m.max((threshold - dist).max(0.0));
        }
    }
    metrics
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::ActorId;

    #[test]
    fn xpbd_garment_reduces_penetration_without_excess_stretch() {
        let mut particles = vec![
            GarmentParticle {
                position: Vec3::new(0.0, 0.5, 0.0),
                prev_position: Vec3::new(0.0, 0.5, 0.0),
                inv_mass: 0.0, // pinned waist
                radius: 0.01,
            },
            GarmentParticle {
                position: Vec3::new(0.0, 0.3, 0.0),
                prev_position: Vec3::new(0.0, 0.3, 0.0),
                inv_mass: 1.0,
                radius: 0.01,
            },
            GarmentParticle {
                position: Vec3::new(0.0, 0.1, 0.0),
                prev_position: Vec3::new(0.0, 0.1, 0.0),
                inv_mass: 1.0,
                radius: 0.01,
            },
        ];
        let constraints = vec![
            DistanceConstraint {
                a: 0,
                b: 1,
                rest_length: 0.2,
                compliance: 1.0e-5,
            },
            DistanceConstraint {
                a: 1,
                b: 2,
                rest_length: 0.2,
                compliance: 1.0e-5,
            },
        ];
        // Thigh capsule intersecting the lower skirt hem.
        let thigh = ColliderCapsule {
            actor: ActorId("a".into()),
            node: "thigh".into(),
            group: Some("body".into()),
            start: Vec3::new(0.0, 0.05, -0.02),
            end: Vec3::new(0.0, 0.35, -0.02),
            radius: 0.06,
            allowed_overlap: false,
        };
        let mut metrics = GarmentMetrics::default();
        for _ in 0..30 {
            metrics = step_garment_xpbd(
                &mut particles,
                &constraints,
                std::slice::from_ref(&thigh),
                Vec3::new(0.0, -9.81, 0.0),
                1.0 / 60.0,
                4,
            );
        }
        assert!(metrics.contact_count > 0);
        assert!(metrics.max_penetration_m < 0.002);
        assert!(metrics.max_stretch_ratio < 1.05);
        assert_eq!(particles[0].position, Vec3::new(0.0, 0.5, 0.0));
    }

    #[test]
    fn topology_validation_rejects_unpinned_and_degenerate_islands() {
        let free = vec![
            GarmentParticle {
                position: Vec3::ZERO,
                prev_position: Vec3::ZERO,
                inv_mass: 1.0,
                radius: 0.01,
            },
            GarmentParticle {
                position: Vec3::NEG_Y,
                prev_position: Vec3::NEG_Y,
                inv_mass: 1.0,
                radius: 0.01,
            },
        ];
        let edge = DistanceConstraint {
            a: 0,
            b: 1,
            rest_length: 0.2,
            compliance: 0.0,
        };
        assert_eq!(
            validate_garment_topology(&free, std::slice::from_ref(&edge)),
            Err(GarmentTopologyError::NoPinnedAnchor)
        );
        let mut pinned = free;
        pinned[0].inv_mass = 0.0;
        assert!(validate_garment_topology(&pinned, &[edge]).is_ok());
        let bad = DistanceConstraint {
            a: 0,
            b: 0,
            rest_length: 0.2,
            compliance: 0.0,
        };
        assert_eq!(
            validate_garment_topology(&pinned, &[bad]),
            Err(GarmentTopologyError::SelfConstraint { index: 0 })
        );
    }

    #[test]
    fn xpbd_beats_unconstrained_baseline_on_p95_penetration_and_above_5mm_gate() {
        let build = || {
            let particles = vec![
                GarmentParticle {
                    position: Vec3::new(0.0, 0.5, 0.0),
                    prev_position: Vec3::new(0.0, 0.5, 0.0),
                    inv_mass: 0.0,
                    radius: 0.01,
                },
                GarmentParticle {
                    position: Vec3::new(0.0, 0.3, 0.0),
                    prev_position: Vec3::new(0.0, 0.3, 0.0),
                    inv_mass: 1.0,
                    radius: 0.01,
                },
                GarmentParticle {
                    position: Vec3::new(0.0, 0.1, 0.0),
                    prev_position: Vec3::new(0.0, 0.1, 0.0),
                    inv_mass: 1.0,
                    radius: 0.01,
                },
            ];
            let constraints = vec![
                DistanceConstraint {
                    a: 0,
                    b: 1,
                    rest_length: 0.2,
                    compliance: 1.0e-5,
                },
                DistanceConstraint {
                    a: 1,
                    b: 2,
                    rest_length: 0.2,
                    compliance: 1.0e-5,
                },
            ];
            (particles, constraints)
        };
        let thigh = ColliderCapsule {
            actor: ActorId("a".into()),
            node: "thigh".into(),
            group: Some("body".into()),
            start: Vec3::new(0.0, 0.05, -0.02),
            end: Vec3::new(0.0, 0.35, -0.02),
            radius: 0.06,
            allowed_overlap: false,
        };
        let (mut base_p, base_c) = build();
        let (mut xpbd_p, xpbd_c) = build();
        let mut base_pens = Vec::new();
        let mut xpbd_pens = Vec::new();
        let mut base_over5 = 0u32;
        let mut xpbd_over5 = 0u32;

        for _ in 0..60 {
            step_garment_xpbd(
                &mut base_p,
                &base_c,
                &[],
                Vec3::new(0.0, -9.81, 0.0),
                1.0 / 60.0,
                4,
            );
            let mut max_base = 0.0f32;
            for p in &base_p {
                let d = closest_segment_distance(p.position, p.position, thigh.start, thigh.end);
                max_base = max_base.max((p.radius + thigh.radius - d).max(0.0));
            }
            if max_base > 0.005 {
                base_over5 += 1;
            }
            base_pens.push(max_base);

            let m = step_garment_xpbd(
                &mut xpbd_p,
                &xpbd_c,
                std::slice::from_ref(&thigh),
                Vec3::new(0.0, -9.81, 0.0),
                1.0 / 60.0,
                4,
            );
            if m.max_penetration_m > 0.005 {
                xpbd_over5 += 1;
            }
            xpbd_pens.push(m.max_penetration_m);
        }
        base_pens.sort_by(|a, b| a.total_cmp(b));
        xpbd_pens.sort_by(|a, b| a.total_cmp(b));
        let base_p95 = base_pens[56];
        let xpbd_p95 = xpbd_pens[56];
        assert!(base_p95 > 0.02);
        assert!(xpbd_p95 <= base_p95 * 0.5, "p95 {xpbd_p95} vs {base_p95}");
        assert!(
            xpbd_over5 * 2 <= base_over5,
            "over5 {xpbd_over5} vs {base_over5}"
        );
    }
}
