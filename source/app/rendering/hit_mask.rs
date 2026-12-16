//! Small, character-only alpha captures for native pointer hit testing.

use super::{AvatarCamera, Renderer};
use bevy::{
    camera::RenderTarget,
    prelude::{
        Assets, Camera, Camera3d, ClearColorConfig, Color, Entity, Image, Msaa, On, Projection,
        ResMut, Resource, Transform, With,
    },
    render::{
        render_resource::TextureFormat,
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
};
use image::RgbaImage;
use std::time::{Duration, Instant};

pub(super) const DEBUG_LAYER: usize = 1;

const WIDTH: u32 = 144;
const HEIGHT: u32 = 168;
const INTERVAL: Duration = Duration::from_millis(67);
const TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Default, Resource)]
struct HitCapture {
    pending: Option<(Entity, Instant)>,
    next: Option<Instant>,
    result: Option<RgbaImage>,
    failed: bool,
    camera: Option<Entity>,
}

impl Renderer {
    // Activate the second camera only when scheduling a new asynchronous readback.
    pub(crate) fn update_hit_capture(&mut self, enabled: bool, now: Instant) {
        let enabled = enabled && self.ready();
        let world = self.app.world_mut();
        world.init_resource::<HitCapture>();
        world.resource_scope::<HitCapture, _>(|world, mut capture| {
            if let Some(camera) = capture.camera {
                world.get_mut::<Camera>(camera).unwrap().is_active = false;
            }
            if capture
                .pending
                .is_some_and(|(_, started)| now - started >= TIMEOUT)
            {
                capture.pending = None;
                capture.result = None;
                capture.failed = true;
                eprintln!(
                    "Character silhouette capture timed out; the overlay remains click-through"
                );
            }
            if !enabled
                || capture.failed
                || capture.pending.is_some()
                || capture.next.is_some_and(|next| now < next)
            {
                return;
            }
            let target = {
                let camera = match capture.camera {
                    Some(camera) => camera,
                    None => {
                        let Some((transform, projection)) = world
                            .query_filtered::<(&Transform, &Projection), With<AvatarCamera>>()
                            .iter(world)
                            .next()
                            .map(|(transform, projection)| (*transform, projection.clone()))
                        else {
                            return;
                        };
                        let target =
                            world
                                .resource_mut::<Assets<Image>>()
                                .add(Image::new_target_texture(
                                    WIDTH,
                                    HEIGHT,
                                    TextureFormat::Rgba8UnormSrgb,
                                    None,
                                ));
                        let camera = world
                            .spawn((
                                Camera3d::default(),
                                Camera {
                                    order: -1,
                                    clear_color: ClearColorConfig::Custom(Color::NONE),
                                    ..Default::default()
                                },
                                RenderTarget::Image(target.into()),
                                projection,
                                transform,
                                bevy::core_pipeline::tonemapping::Tonemapping::None,
                                bevy::core_pipeline::tonemapping::DebandDither::Disabled,
                                Msaa::Off,
                            ))
                            .id();
                        capture.camera = Some(camera);
                        camera
                    }
                };
                world.get_mut::<Camera>(camera).unwrap().is_active = true;
                let RenderTarget::Image(target) = world.get::<RenderTarget>(camera).unwrap() else {
                    unreachable!("the hit capture camera targets an image");
                };
                target.handle.clone()
            };
            let request = world
                .spawn(Screenshot::image(target))
                .observe(
                    |event: On<ScreenshotCaptured>, mut capture: ResMut<HitCapture>| {
                        if !capture
                            .pending
                            .is_some_and(|(entity, _)| entity == event.entity)
                        {
                            return;
                        }
                        capture.pending = None;
                        match event.image.clone().try_into_dynamic() {
                            Ok(image) => {
                                let image = image.into_rgba8();
                                capture.result = Some(if image.dimensions() == (WIDTH, HEIGHT) {
                                    image
                                } else {
                                    image::imageops::resize(
                                        &image,
                                        WIDTH,
                                        HEIGHT,
                                        image::imageops::FilterType::Triangle,
                                    )
                                });
                            }
                            Err(error) => {
                                capture.result = None;
                                capture.failed = true;
                                eprintln!("Could not read character silhouette: {error}");
                            }
                        }
                    },
                )
                .id();
            capture.pending = Some((request, now));
            capture.next = Some(now + INTERVAL);
        });
    }

    pub(crate) fn take_hit_capture(&mut self) -> (Option<RgbaImage>, bool) {
        let mut capture = self.app.world_mut().resource_mut::<HitCapture>();
        (capture.result.take(), capture.failed)
    }
}
