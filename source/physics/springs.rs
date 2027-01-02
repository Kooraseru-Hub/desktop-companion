//! Fixed-tick spring integration and bounded swept capsule contact detection.

use crate::scene::{
    ColliderCapsule, SpringChainState, SpringNodeInput, SpringParams, SweptContact,
};
use glam::Vec3;

/// Computes the closest Euclidean distance between line segments `a0..a1` and `b0..b1`.
pub fn closest_segment_distance(a0: Vec3, a1: Vec3, b0: Vec3, b1: Vec3) -> f32 {
    let d1 = a1 - a0;
    let d2 = b1 - b0;
    let r = a0 - b0;
    let a = d1.dot(d1);
    let e = d2.dot(d2);
    let f = d2.dot(r);

    let (s, t) = if a <= 1.0e-10 && e <= 1.0e-10 {
        (0.0, 0.0)
    } else if a <= 1.0e-10 {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = d1.dot(r);
        if e <= 1.0e-10 {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let mut s = if denom.abs() > 1.0e-10 {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
            (s, t)
        }
    };

    let p1 = a0 + d1 * s;
    let p2 = b0 + d2 * t;
    p1.distance(p2)
}

/// Checks whether a moving bone segment crosses a capsule between `prev` and `next` ticks.
///
/// Uses bounded uniform substepping (up to `samples` steps) so thin fast
/// crossings missed by an end-of-tick point check are detected deterministically.
pub fn swept_capsule_crossing(
    prev_root: Vec3,
    prev_tail: Vec3,
    next_root: Vec3,
    next_tail: Vec3,
    bone_radius: f32,
    collider: &ColliderCapsule,
    samples: u32,
) -> Option<SweptContact> {
    let steps = samples.clamp(1, 16);
    let threshold = bone_radius.max(0.0) + collider.radius.max(0.0);
    let mut earliest: Option<f32> = None;
    let mut max_penetration = 0.0f32;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let root = prev_root.lerp(next_root, t);
        let tail = prev_tail.lerp(next_tail, t);
        let dist = closest_segment_distance(root, tail, collider.start, collider.end);
        let pen = threshold - dist;
        if pen > 0.0 {
            earliest.get_or_insert(t);
            max_penetration = max_penetration.max(pen);
        }
    }
    earliest.map(|time_of_impact| SweptContact {
        time_of_impact,
        max_penetration_m: max_penetration,
        collider_node: collider.node.clone(),
        collider_actor: collider.actor.clone(),
    })
}

/// Advances one Verlet spring tail by exactly one fixed simulation tick.
///
/// Preserves bone segment length and momentum across continuous cuts while
/// projecting out of overlapping capsules along the swept interval.
pub fn step_spring_tail(
    state: &mut SpringChainState,
    input: SpringNodeInput,
    params: SpringParams,
    fixed_dt: f32,
    colliders: &[ColliderCapsule],
) -> Vec<SweptContact> {
    let dt = fixed_dt.max(1.0e-5);
    let length = input.length.max(1.0e-5);
    let rest_dir = (input.rest_tail - input.root)
        .try_normalize()
        .unwrap_or(Vec3::NEG_Y);

    let prev_tail = state.current_tail;
    let inertia =
        (state.current_tail - state.previous_tail) * (1.0 - params.damping.clamp(0.0, 1.0));
    let stiffness = rest_dir * (params.stiffness.max(0.0) * dt);
    let gravity =
        params.gravity_direction.normalize_or_zero() * (params.gravity_power.max(0.0) * dt * dt);

    let mut next_tail = state.current_tail + inertia + stiffness + gravity;
    // Enforce bone length invariant before and after contact resolution.
    let mut dir = (next_tail - input.root).try_normalize().unwrap_or(rest_dir);
    next_tail = input.root + dir * length;

    let mut contacts = Vec::new();
    for collider in colliders {
        if let Some(hit) = swept_capsule_crossing(
            input.root,
            prev_tail,
            input.root,
            next_tail,
            params.radius,
            collider,
            8,
        ) {
            let threshold = params.radius.max(0.0) + collider.radius.max(0.0);
            let seg = next_tail - input.root;
            let mid = input.root + seg * 0.5;
            let col_mid = collider.start.lerp(collider.end, 0.5);
            let push_dir = (mid - col_mid)
                .try_normalize()
                .or_else(|| seg.cross(collider.end - collider.start).try_normalize())
                .unwrap_or(Vec3::Z);
            next_tail += push_dir * hit.max_penetration_m.min(threshold * 2.0);
            dir = (next_tail - input.root).try_normalize().unwrap_or(rest_dir);
            next_tail = input.root + dir * length;
            contacts.push(hit);
        }
    }

    state.previous_tail = prev_tail;
    state.current_tail = next_tail;
    contacts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::ActorId;

    #[test]
    fn swept_check_catches_crossing_missed_by_endpoints() {
        let collider = ColliderCapsule {
            actor: ActorId("a".into()),
            node: "thigh".into(),
            group: Some("body".into()),
            start: Vec3::new(0.0, -0.5, 0.0),
            end: Vec3::new(0.0, 0.5, 0.0),
            radius: 0.05,
            allowed_overlap: false,
        };
        // Endpoints sit far on opposite sides of the collider, crossing at t = 0.5.
        let prev_root = Vec3::new(-0.3, 0.0, 0.0);
        let prev_tail = Vec3::new(-0.3, -0.2, 0.0);
        let next_root = Vec3::new(0.3, 0.0, 0.0);
        let next_tail = Vec3::new(0.3, -0.2, 0.0);
        assert!(closest_segment_distance(prev_root, prev_tail, collider.start, collider.end) > 0.2);
        assert!(closest_segment_distance(next_root, next_tail, collider.start, collider.end) > 0.2);

        let hit = swept_capsule_crossing(
            prev_root, prev_tail, next_root, next_tail, 0.02, &collider, 8,
        )
        .expect("swept check must catch mid-step crossing");
        assert!((hit.time_of_impact - 0.5).abs() <= 0.15);
        assert!(hit.max_penetration_m > 0.05);
    }

    #[test]
    fn fixed_step_spring_preserves_length_and_is_deterministic() {
        let input = SpringNodeInput {
            root: Vec3::ZERO,
            rest_tail: Vec3::new(0.0, -0.3, 0.0),
            length: 0.3,
        };
        let params = SpringParams::default();
        let mut a = SpringChainState::at_rest(Vec3::new(0.15, -0.26, 0.0));
        let mut b = a;
        for _ in 0..60 {
            step_spring_tail(&mut a, input, params, 1.0 / 60.0, &[]);
            step_spring_tail(&mut b, input, params, 1.0 / 60.0, &[]);
        }
        assert_eq!(a.current_tail, b.current_tail);
        assert!((a.current_tail.length() - 0.3).abs() < 1.0e-5);
    }

    #[test]
    fn spring_trajectory_matches_across_30_60_144_hz_and_stall() {
        use crate::clock::FixedStepClock;

        let input = SpringNodeInput {
            root: Vec3::ZERO,
            rest_tail: Vec3::new(0.0, -0.3, 0.0),
            length: 0.3,
        };
        let params = SpringParams::default();
        let run_rate = |frame_dts: &[f64]| -> (u64, Vec3) {
            let mut clock = FixedStepClock::default();
            let mut state = SpringChainState::at_rest(Vec3::new(0.15, -0.26, 0.0));
            for &dt in frame_dts {
                let outcome = clock.advance(dt);
                for _ in 0..outcome.ticks {
                    step_spring_tail(&mut state, input, params, outcome.fixed_dt, &[]);
                }
            }
            (clock.tick_index(), state.current_tail)
        };
        let hz30: Vec<f64> = vec![1.0 / 30.0; 30];
        let hz60: Vec<f64> = vec![1.0 / 60.0; 60];
        let hz144: Vec<f64> = vec![1.0 / 144.0; 144];
        let (t30, p30) = run_rate(&hz30);
        let (t60, p60) = run_rate(&hz60);
        let (t144, p144) = run_rate(&hz144);
        assert_eq!(t30, 60);
        assert_eq!(t60, 60);
        assert_eq!(t144, 60);
        assert!((p30 - p60).length() < 1.0e-5);
        assert!((p144 - p60).length() < 1.0e-5);

        // Verify a 100 ms stall stays bounded and matches the same 6-tick step count.
        let (ts, ps) = run_rate(&[0.1]);
        assert_eq!(ts, 6);
        let (tref, pref) = run_rate(&[1.0 / 60.0; 6]);
        assert_eq!(tref, 6);
        assert!((ps - pref).length() < 1.0e-5);
    }
}
