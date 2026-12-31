use super::*;
use crate::management::PreStartBehavior;

fn synthetic(points: &[Vec3], yaw: &[f32]) -> Arc<Analysis> {
    Arc::new(Analysis {
        revision: "synthetic".into(),
        times: (0..points.len()).map(|i| i as f32 / FPS).collect(),
        roots: points.to_vec(),
        hips: points.to_vec(),
        headings: yaw
            .iter()
            .map(|degrees| Quat::from_rotation_y(degrees.to_radians()))
            .collect(),
    })
}

fn performer(id: &str, offset_x: f32) -> ActivePerformer {
    ActivePerformer {
        character_id: id.to_owned(),
        slot_id: Some(id.to_owned()),
        slot_label: None,
        motion_path: String::new(),
        timing_offset_ms: 0,
        pre_start: PreStartBehavior::HoldFirstPose,
        offset_x,
        offset_y: 0.0,
        offset_z: 0.0,
        yaw_degrees: 0.0,
    }
}

fn bind<'a>(performer: &'a ActivePerformer, analysis: Arc<Analysis>) -> Binding<'a> {
    Binding {
        performer,
        role: ReviewRole {
            role: performer.character_id.clone(),
            revision: analysis.revision.clone(),
            label: performer.character_id.clone(),
            duration: *analysis.times.last().unwrap(),
            offset_ms: performer.timing_offset_ms,
        },
        space: Rigid {
            rotation: Quat::IDENTITY,
            translation: Vec3::X * performer.offset_x,
        },
        analysis,
        segments: Vec::new(),
    }
}

fn event(
    binding: usize,
    frame: usize,
    boundary: Boundary,
    position: bool,
    rotation: bool,
) -> Candidate {
    Candidate {
        binding,
        boundary,
        row: ReviewRow {
            role: String::new(),
            label: String::new(),
            revision: String::new(),
            frame: frame as u32,
            seconds: 0.0,
            position,
            rotation,
            displacement: [0.0; 3],
            degrees: 0.0,
            source: "motion",
            enabled: true,
            grouped: false,
            stale: false,
        },
    }
}

#[test]
fn translation_correction_keeps_surrounding_travel_even_between_samples() {
    let points = (0..12)
        .map(|i| Vec3::X * (i as f32 * 0.05 + if i >= 5 { 2.0 } else { 0.0 }))
        .collect::<Vec<_>>();
    let analysis = synthetic(&points, &[0.0; 12]);
    let boundary = inspect(&analysis, 5, false);
    assert!(boundary.position && boundary.confident);
    let actor = performer("solo", 0.0);
    let mut bindings = [bind(&actor, analysis.clone())];
    let mut events = [event(0, 5, boundary, true, false)];
    let settings = RootMotionSettings {
        position: Some(RootPosition::CorrectDiscontinuities),
        ..Default::default()
    };
    apply_event(&settings, &mut bindings, &mut events);
    let curve = RootCurve {
        analysis,
        segments: std::mem::take(&mut bindings[0].segments),
        fixed_orientation: false,
    };
    let sample = |frame: f32| {
        curve.sample(
            frame / FPS,
            |t, _, delta| points[(t * FPS).round() as usize] + delta,
            Vec3::lerp,
        )
    };
    assert!(!curve.has_remaining_jump(4.0 / FPS, 5.5 / FPS));
    assert!((sample(4.5).x - 0.225).abs() < 0.001);
    assert!((sample(6.0).x - 0.300).abs() < 0.001);
    assert!(
        (sample(4.5).x - 0.225).abs() < 0.001,
        "backward seeks are deterministic"
    );
}

#[test]
fn camera_cut_does_not_modify_continuous_motion_or_wrapped_heading() {
    let points = (0..12)
        .map(|i| Vec3::new(i as f32 * 0.14, (i as f32 * 0.2).sin() * 0.4, 0.0))
        .collect::<Vec<_>>();
    let heading = (0..12)
        .map(|i| (170.0 + i as f32 * 5.0 + 180.0).rem_euclid(360.0) - 180.0)
        .collect::<Vec<_>>();
    let analysis = synthetic(&points, &heading);
    for i in 2..10 {
        let boundary = inspect(&analysis, i, true);
        assert!(!boundary.position && !boundary.rotation);
    }
}

#[test]
fn heading_correction_rotates_travel_about_the_authored_landing_point() {
    let points = (0..12)
        .map(|i| {
            if i < 5 {
                Vec3::ZERO
            } else {
                Vec3::X * (2.0 + (i - 5) as f32 * 0.1)
            }
        })
        .collect::<Vec<_>>();
    let mut yaw = [0.0; 12];
    yaw[5..].fill(90.0);
    let analysis = synthetic(&points, &yaw);
    let boundary = inspect(&analysis, 5, true);
    assert!(boundary.rotation);
    let actor = performer("solo", 0.0);
    let mut bindings = [bind(&actor, analysis)];
    let mut events = [event(0, 5, boundary, true, true)];
    let settings = RootMotionSettings {
        rotation: RootRotation::CorrectDiscontinuities,
        ..Default::default()
    };
    apply_event(&settings, &mut bindings, &mut events);
    let correction = bindings[0].segments[0].1;
    assert!(correction.point(points[5]).distance(points[5]) < 0.001);
    assert!(
        correction
            .point(points[6])
            .distance(points[5] + Vec3::Z * 0.1)
            < 0.001
    );
}

#[test]
fn shared_cut_rebases_as_a_rigid_group_and_can_be_split_by_an_override() {
    let actor_a = performer("a", -1.0);
    let actor_b = performer("b", 1.0);
    let before = [Vec3::NEG_X, Vec3::X];
    let jump = Rigid {
        rotation: Quat::from_rotation_y(1.57),
        translation: Vec3::new(2.0, 0.0, 3.0),
    };
    let actors = [&actor_a, &actor_b];
    let mut bindings = Vec::new();
    let mut events = Vec::new();
    for i in 0..2 {
        let local_after = jump.point(before[i]) - before[i];
        let mut points = [Vec3::ZERO; 12];
        points[5..].fill(local_after);
        let mut headings = [0.0; 12];
        headings[5..].fill(90.0);
        let analysis = synthetic(&points, &headings);
        events.push(event(i, 5, inspect(&analysis, 5, true), true, true));
        bindings.push(bind(actors[i], analysis));
    }
    let settings = RootMotionSettings {
        position: Some(RootPosition::CorrectDiscontinuities),
        rotation: RootRotation::CorrectDiscontinuities,
        ..Default::default()
    };
    apply_event(&settings, &mut bindings, &mut events);
    assert!(events.iter().all(|event| event.row.grouped));
    for binding in &bindings {
        assert!(
            binding.segments[0]
                .1
                .point(binding.analysis.hips[5])
                .length()
                < 0.01
        );
    }
    for binding in &mut bindings {
        binding.segments.clear();
    }
    events[0].row.enabled = false;
    events[1].row.grouped = false;
    apply_event(&settings, &mut bindings, &mut events);
    assert!(bindings[0].segments.is_empty());
    assert_eq!(bindings[1].segments.len(), 1);
    assert!(!events[1].row.grouped);
}

#[test]
fn legacy_axis_locks_and_new_in_place_have_distinct_vertical_behavior() {
    let mut settings = RootMotionSettings {
        preserve_movement: false,
        ..Default::default()
    };
    assert_eq!(settings.axis_locks(), [true, true, true]);
    settings.position = Some(RootPosition::InPlace);
    assert_eq!(settings.axis_locks(), [true, false, true]);
    settings.lock_y = true;
    assert_eq!(settings.axis_locks(), [true, true, true]);
}
