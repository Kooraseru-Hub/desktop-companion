use bevy::math::Vec3;

/// Analytic two-bone solution. Unreachable targets clamp to the limb's physical
/// reach; the pole selects the bend plane and handles an initially straight leg.
pub(crate) fn knee(root: Vec3, target: Vec3, pole: Vec3, upper: f32, lower: f32) -> Option<Vec3> {
    if !root.is_finite()
        || !target.is_finite()
        || !pole.is_finite()
        || !upper.is_finite()
        || !lower.is_finite()
        || upper <= 0.0
        || lower <= 0.0
    {
        return None;
    }
    let delta = target - root;
    let direction = delta.try_normalize()?;
    let distance = delta.length().clamp(
        (upper - lower).abs() + 0.00001,
        (upper + lower - 0.00001).max((upper - lower).abs() + 0.00001),
    );
    let along = (upper * upper - lower * lower + distance * distance) / (2.0 * distance);
    let bend = (pole - root) - direction * (pole - root).dot(direction);
    let bend = bend
        .try_normalize()
        .unwrap_or_else(|| direction.any_orthonormal_vector());
    Some(root + direction * along + bend * (upper * upper - along * along).max(0.0).sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(serde::Deserialize)]
    struct Case {
        root: [f32; 3],
        target: [f32; 3],
        pole: [f32; 3],
        upper: f32,
        lower: f32,
        reachable: bool,
    }
    #[test]
    fn analytic_limb_preserves_lengths_and_handles_unreachable_and_collinear_targets() {
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("tests/ik.json")).expect("IK fixtures");
        for case in cases {
            let root = Vec3::from_array(case.root);
            let target = Vec3::from_array(case.target);
            let knee = knee(
                root,
                target,
                Vec3::from_array(case.pole),
                case.upper,
                case.lower,
            )
            .expect("finite knee solution");
            assert!(knee.is_finite());
            assert!((knee.distance(root) - case.upper).abs() < 0.00001);
            if case.reachable {
                assert!((knee.distance(target) - case.lower).abs() < 0.00001);
            }
        }
    }
}
