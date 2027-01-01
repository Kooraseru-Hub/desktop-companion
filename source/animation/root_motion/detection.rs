use super::analysis::{Analysis, FPS};
use bevy::math::{Quat, Vec3};

pub(crate) fn median(mut values: Vec<f32>) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let even = values.len().is_multiple_of(2);
    let middle = values.len() / 2;
    let (lower, value, _) = values.select_nth_unstable_by(middle, f32::total_cmp);
    if even {
        (*value
            + lower
                .iter()
                .copied()
                .max_by(f32::total_cmp)
                .unwrap_or(*value))
            * 0.5
    } else {
        *value
    }
}

#[derive(Clone, Copy)]
pub(super) struct Boundary {
    pub after: Vec3,
    pub expected: Vec3,
    pub before_heading: Quat,
    pub after_heading: Quat,
    pub expected_heading: Quat,
    pub position: bool,
    pub rotation: bool,
    pub camera: bool,
    pub confident: bool,
}

fn angle(rotation: Quat) -> f32 {
    let v = rotation * Vec3::Z;
    v.x.atan2(v.z)
}

pub(super) fn inspect(analysis: &Analysis, index: usize, camera: bool) -> Boundary {
    let mut movement = Vec::new();
    let mut heading = Vec::new();
    let mut preceding_movement = Vec::new();
    let mut preceding_heading = Vec::new();
    for sample in index.saturating_sub(4).max(1)..(index + 5).min(analysis.times.len()) {
        if sample != index {
            let dt = analysis.times[sample] - analysis.times[sample - 1];
            if dt > 0.0001 {
                let velocity = (analysis.roots[sample] - analysis.roots[sample - 1]) / dt;
                let spin =
                    angle(analysis.headings[sample] * analysis.headings[sample - 1].inverse()) / dt;
                movement.push(velocity);
                heading.push(spin);
                if sample < index {
                    preceding_movement.push(velocity);
                    preceding_heading.push(spin);
                }
            }
        }
    }
    // Continue the velocity entering the cut in its own coordinate frame.
    // Following samples can belong to a differently oriented shot, so use
    // them to score the outlier without averaging incompatible directions.
    let continuation = if preceding_movement.len() >= 2 {
        &preceding_movement
    } else {
        &movement
    };
    let expected_velocity = Vec3::new(
        median(continuation.iter().map(|v| v.x).collect()),
        median(continuation.iter().map(|v| v.y).collect()),
        median(continuation.iter().map(|v| v.z).collect()),
    );
    let expected_spin = median(if preceding_heading.len() >= 2 {
        preceding_heading
    } else {
        heading.clone()
    });
    let dt = analysis.times[index] - analysis.times[index - 1];
    let before_heading = analysis.headings[index - 1];
    let after_heading = analysis.headings[index];
    let expected_heading = Quat::from_rotation_y(expected_spin * dt) * before_heading;
    let translation = analysis.roots[index] - analysis.roots[index - 1];
    let residual = translation - expected_velocity * dt;
    let spin_residual = angle(after_heading * expected_heading.inverse()).abs();
    let surroundings = median(movement.iter().map(|v| v.length()).collect()) * dt;
    let surrounding_turn = median(heading.into_iter().map(f32::abs).collect()) * dt;
    // Thresholds are rates in canonical body heights and radians per second.
    // A paired cut relaxes the minimum, while the local outlier guard catches
    // continuous high-speed movement and prevents a camera-only correction.
    let factor = if camera { 2.5 } else { 4.0 };
    let rate_floor = if camera { 5.5 } else { 11.0 };
    let turn_floor = if camera { 9.0 } else { 19.0 };
    let width = super::analysis::ROOT_UNIT;
    let horizontal = Vec3::new(residual.x, 0.0, residual.z).length();
    let horizontal_neighbor = median(movement.iter().map(|v| v.x.hypot(v.z)).collect()) * dt;
    let position_floor = (width * rate_floor * dt).max(factor * horizontal_neighbor);
    // Short airborne motion can be sharp at takeoff and landing. Treat a
    // vertical-only cut as a relocation only when the new level persists.
    let before_level = &analysis.roots[index.saturating_sub(10)..index];
    let after_level = &analysis.roots[index..(index + 10).min(analysis.roots.len())];
    let level_change = (median(after_level.iter().map(|p| p.y).collect())
        - median(before_level.iter().map(|p| p.y).collect()))
    .abs();
    let vertical_floor = width * if camera { 12.0 } else { 17.0 } * dt;
    let position = horizontal > position_floor
        || (residual.y.abs() > vertical_floor.max(factor * surroundings)
            && before_level.len() >= 6
            && after_level.len() >= 6
            && level_change > residual.y.abs() * 0.65);
    let rotation = spin_residual > (turn_floor * dt).max(factor * surrounding_turn);
    let confident = (0.5 / FPS..=1.5 / FPS).contains(&dt) && movement.len() >= 2;
    Boundary {
        after: analysis.hips[index],
        expected: analysis.hips[index - 1] + expected_velocity * dt,
        before_heading,
        after_heading,
        expected_heading,
        position,
        rotation,
        camera,
        confident,
    }
}

pub(super) fn shortest_yaw(rotation: Quat) -> f32 {
    angle(rotation)
}
