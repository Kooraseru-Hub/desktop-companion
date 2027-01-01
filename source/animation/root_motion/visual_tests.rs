//! Opt-in render verification using a caller-provided local model and VMD clips.

use super::resolve;
use crate::{
    app::{
        animation::{Clip, Playback},
        content::providers,
        preferences::Store,
        rendering::{ActorPlayback, SharedWorldRenderer},
    },
    management::{
        ActivePerformer, CameraProjection, EmoteCameraSettings, LightingTechnology,
        RootMotionSettings, RootPosition, RootRotation,
    },
};
use bevy::{
    prelude::{On, Transform, Vec3, Visibility},
    render::{
        RenderApp,
        render_resource::PipelineCache,
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
};
use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Fixture {
    model: PathBuf,
    output: PathBuf,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    camera: String,
    motions: Vec<PathBuf>,
    seconds: f32,
    #[serde(default)]
    compare_cameras: bool,
}

#[test]
#[ignore = "requires a GPU and a local VMD fixture in DC_ROOT_VISUAL_FIXTURE"]
fn renders_imported_vmd_root_cuts() -> anyhow::Result<()> {
    let fixture: Fixture =
        serde_json::from_slice(&std::fs::read(std::env::var("DC_ROOT_VISUAL_FIXTURE")?)?)?;
    std::fs::create_dir_all(&fixture.output)?;
    let store = Store::open(&fixture.output.join("probe.sqlite"))?;
    let extent = (900, 480);
    let mut renderer = SharedWorldRenderer::new(extent, 1.0, None)?;
    renderer.set_projection(CameraProjection::Orthographic, extent);
    let settings = RootMotionSettings {
        position: Some(RootPosition::CorrectDiscontinuities),
        rotation: RootRotation::CorrectDiscontinuities,
        ..Default::default()
    };
    for case in fixture.cases {
        let performers: Vec<_> = case
            .motions
            .iter()
            .enumerate()
            .map(|(i, motion)| ActivePerformer {
                character_id: format!("{i}"),
                slot_id: Some(format!("{i}")),
                slot_label: None,
                motion_path: motion.to_string_lossy().into_owned(),
                timing_offset_ms: 0,
                pre_start: Default::default(),
                offset_x: (i as f32 - (case.motions.len() - 1) as f32 / 2.0) * 1.15,
                offset_y: 0.0,
                offset_z: 0.0,
                yaw_degrees: 0.0,
            })
            .collect();
        let corrections = resolve(&settings, &performers, Some(&case.camera), false, false);
        anyhow::ensure!(
            !corrections.curves.is_empty(),
            "{} contains no usable root corrections",
            case.name
        );

        let mut actors = Vec::new();
        for performer in &performers {
            let model = crate::app::model::inspect(&fixture.model)?;
            let handle = renderer.spawn_actor(
                model,
                None,
                false,
                LightingTechnology::Auto,
                &Default::default(),
            )?;
            let mut transform = renderer
                .app
                .world_mut()
                .get_mut::<Transform>(handle.root)
                .unwrap();
            transform.translation = Vec3::new(performer.offset_x, -0.68, 0.0);
            transform.scale = Vec3::splat(0.72);
            renderer
                .app
                .world_mut()
                .entity_mut(handle.root)
                .insert(Visibility::Inherited);
            let motion = Arc::new(providers::motion_asset(
                Path::new(&performer.motion_path),
                &store,
            )?);
            actors.push((handle.root, motion));
        }
        // VRM scenes load asynchronously. Wait for animation to initialize each rig
        // before capturing the first pose.
        let loaded = Instant::now();
        loop {
            renderer.app.update();
            if actors.iter().all(|(root, _)| {
                renderer
                    .app
                    .world()
                    .get::<ActorPlayback>(*root)
                    .is_some_and(|actor| actor.0.rig_ready())
            }) {
                break;
            }
            anyhow::ensure!(
                loaded.elapsed() < Duration::from_secs(30),
                "models did not load"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        // Match the renderer capture path's allowance for extraction, uploads,
        // and first-time shader compilation after the rig becomes available.
        let warming = Instant::now();
        let mut settled = 0;
        while settled < 25 {
            renderer.app.update();
            let render_world = renderer.app.sub_app(RenderApp).world();
            if render_world
                .resource::<PipelineCache>()
                .waiting_pipelines()
                .next()
                .is_none()
            {
                settled += 1;
            } else {
                settled = 0;
            }
            anyhow::ensure!(
                warming.elapsed() < Duration::from_secs(35),
                "render pipelines did not settle"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let cut = case.seconds;
        let times = [cut - 1.0 / 30.0, cut - 1.0 / 60.0, cut, cut + 1.0 / 15.0];
        let set_pose = |renderer: &mut SharedWorldRenderer, corrected, seconds| {
            for ((root, clip), performer) in actors.iter().zip(&performers) {
                let mut actor = renderer
                    .app
                    .world_mut()
                    .get_mut::<ActorPlayback>(*root)
                    .unwrap();
                let playback: &mut Playback = &mut actor.0;
                playback.dancing = true;
                playback.managed_idle = Some((Arc::<Clip>::clone(clip), seconds));
                playback.desktop_root = corrections
                    .curves
                    .get(&performer.character_id)
                    .filter(|_| corrected)
                    .map(|curve| (curve.clone(), seconds, 0));
                playback.reset_root_dynamics();
            }
        };
        // Frame both paths from the same fixed camera so an authored jump
        // stays visible even when it would carry the actor off the desktop.
        let mut left = f32::INFINITY;
        let mut right = f32::NEG_INFINITY;
        for corrected in [false, true] {
            for time in times {
                set_pose(&mut renderer, corrected, time);
                renderer.app.update();
                let world = renderer.app.world();
                for (root, _) in &actors {
                    let x = world.get::<Transform>(*root).unwrap().translation.x
                        + world
                            .get::<ActorPlayback>(*root)
                            .unwrap()
                            .0
                            .dance_root_offset
                            .x;
                    left = left.min(x);
                    right = right.max(x);
                }
            }
        }
        let half_height = ((right - left + 2.2) * extent.1 as f32 / extent.0 as f32 * 0.5).max(1.1);
        renderer.set_camera_pose(
            Vec3::new((left + right) * 0.5, 0.15, 40.0),
            bevy::math::Quat::IDENTITY,
            half_height,
            false,
            extent,
        );
        for (label, corrected) in [("original", false), ("corrected", true)] {
            for (frame, seconds) in times.into_iter().enumerate() {
                set_pose(&mut renderer, corrected, seconds);
                // Apply the new pose before requesting the render readback.
                renderer.app.update();
                renderer.app.update();
                let image = capture_pose(&mut renderer, &case.name, true)?;
                image.save(
                    fixture
                        .output
                        .join(format!("{}-{label}-{frame}.png", case.name)),
                )?;
            }
        }
        if case.compare_cameras {
            let track = crate::app::emotes::load_camera_track_cached(&case.camera)
                .ok_or_else(|| anyhow::anyhow!("cannot load {}", case.camera))?;
            let offsets = super::desktop_formation(&performers);
            let held = [cut, cut + 1.0 / 30.0];
            for (label, authored) in [("desktop", false), ("authored", true)] {
                for (frame, time) in held.into_iter().enumerate() {
                    set_pose(&mut renderer, !authored, time);
                    for (((root, _), performer), offset) in
                        actors.iter().zip(&performers).zip(&offsets)
                    {
                        let world = renderer.app.world_mut();
                        let mut transform = world.get_mut::<Transform>(*root).unwrap();
                        transform.translation = if authored {
                            super::authored_origin(&performer.motion_path).unwrap()
                        } else {
                            *offset + Vec3::NEG_Y * 1.9
                        };
                        transform.scale = Vec3::ONE;
                        let mut actor = world.get_mut::<ActorPlayback>(*root).unwrap();
                        actor.0.emote_hold = true;
                        actor.0.vmd_stage_travel = Some(1.0);
                    }
                    if authored {
                        renderer.set_authored_emote_camera(
                            track.sample(time.into()),
                            EmoteCameraSettings::default(),
                            extent,
                        );
                    } else {
                        renderer.reset_camera_pose(
                            CameraProjection::Perspective,
                            extent,
                            Some(12.0),
                        );
                    }
                    for _ in 0..3 {
                        renderer.app.update();
                    }
                    let image = capture_pose(&mut renderer, &case.name, !authored)?;
                    // A paused pose must remain identical even as the renderer clock advances.
                    for (root, _) in &actors {
                        renderer
                            .app
                            .world_mut()
                            .get_mut::<ActorPlayback>(*root)
                            .unwrap()
                            .0
                            .seconds += 0.25;
                    }
                    let repeated = capture_pose(&mut renderer, &case.name, !authored)?;
                    anyhow::ensure!(
                        image == repeated,
                        "{} moved while paused in {label}",
                        case.name
                    );
                    image.save(
                        fixture
                            .output
                            .join(format!("{}-{label}-hold-{frame}.png", case.name)),
                    )?;
                }
            }
        }
        for (entity, _) in actors {
            renderer.app.world_mut().despawn(entity);
        }
    }
    Ok(())
}

fn capture_pose(
    renderer: &mut SharedWorldRenderer,
    case_name: &str,
    require_visible: bool,
) -> anyhow::Result<image::RgbaImage> {
    let start = Instant::now();
    let result = 'capture: loop {
        let capture = Arc::new(Mutex::new(None));
        let sink = capture.clone();
        let target = renderer.diagnostics_target().unwrap();
        renderer
            .app
            .world_mut()
            .spawn(Screenshot::image(target))
            .observe(move |event: On<ScreenshotCaptured>| {
                *sink.lock().unwrap() = Some(event.image.clone());
            });
        loop {
            renderer.app.update();
            anyhow::ensure!(
                start.elapsed() < Duration::from_secs(30),
                "no actors rendered in {}",
                case_name
            );
            if let Some(image) = capture.lock().unwrap().take() {
                let image = image.try_into_dynamic()?.to_rgba8();
                if !require_visible || image.pixels().any(|pixel| pixel[3] > 0) {
                    break 'capture image;
                }
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    Ok(result)
}
