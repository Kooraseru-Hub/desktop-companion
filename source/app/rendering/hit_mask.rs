//! Small, character-only alpha captures for native pointer hit testing.

use super::{AvatarCamera, Renderer, SharedWorldRenderer};
use bevy::{
    camera::{RenderTarget, visibility::RenderLayers},
    prelude::{
        Assets, Camera, Camera3d, Children, Mesh3d, ClearColorConfig, Color, Entity, GlobalTransform, Image, Msaa, On, Projection,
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
const INTERACTIVE_LAYER: usize = 2;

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
    size: (u32, u32),
    geometry_revision: u64,
}

impl Renderer {
    // Activate the second camera only when scheduling a new asynchronous readback.
    pub(crate) fn update_hit_capture(&mut self, enabled: bool, now: Instant, width_ratio: f32) {
        let enabled = enabled && self.ready();
        let width = WIDTH as f32 * width_ratio;
        let scale = (1024.0 / width).min(1.0);
        update_hit_capture_world(self.app.world_mut(), enabled, now, (
            (width * scale).round() as u32,
            (HEIGHT as f32 * scale).round().max(1.0) as u32,
        ), RenderLayers::default());
    }

    pub(crate) fn take_hit_capture(&mut self) -> (Option<RgbaImage>, bool) {
        let mut capture = self.app.world_mut().resource_mut::<HitCapture>();
        (capture.result.take(), capture.failed)
    }
}

impl SharedWorldRenderer {
    pub(crate) fn hit_camera(&mut self) -> Option<(Camera, GlobalTransform)> {
        let world = self.app.world_mut();
        world.query_filtered::<(&Camera, &GlobalTransform), With<AvatarCamera>>()
            .iter(world)
            .next()
            .map(|(camera, transform)| (camera.clone(), *transform))
    }

    pub(crate) fn set_actor_hit_capture(&mut self, root: Entity, interactive: bool) {
        let world = self.app.world_mut();
        let mut descendants = vec![root];
        while let Some(entity) = descendants.pop() {
            if let Some(children) = world.get::<Children>(entity) {
                descendants.extend(children.iter());
            }
            if world.get::<Mesh3d>(entity).is_none() {
                continue;
            }
            let layers = world.get::<RenderLayers>(entity).cloned().unwrap_or_default();
            if layers.iter().any(|layer| layer == INTERACTIVE_LAYER) != interactive {
                let layers = if interactive {
                    layers.with(INTERACTIVE_LAYER)
                } else {
                    layers.without(INTERACTIVE_LAYER)
                };
                world.entity_mut(entity).insert(layers);
            }
        }
    }


    pub(crate) fn update_hit_capture(
        &mut self,
        enabled: bool,
        now: Instant,
        invalidate: bool,
        extent: (u32, u32),
    ) {
        if invalidate
            && let Some(mut capture) = self.app.world_mut().get_resource_mut::<HitCapture>()
        {
            capture.result = None;
            capture.geometry_revision = capture.geometry_revision.wrapping_add(1);
        }
        let mask_size = super::world_target_size(extent.0, extent.1, 320.0 / extent.0.max(extent.1).max(1) as f32);
        update_hit_capture_world(self.app.world_mut(), enabled, now, mask_size, RenderLayers::layer(INTERACTIVE_LAYER));
    }

    pub(crate) fn hit_mask(&self) -> Option<&RgbaImage> {
        self.app
            .world()
            .get_resource::<HitCapture>()
            .and_then(|capture| capture.result.as_ref())
    }
}

fn update_hit_capture_world(
    world: &mut bevy::prelude::World,
    enabled: bool,
    now: Instant,
    (mask_w, mask_h): (u32, u32),
    layers: RenderLayers,
) {
        world.init_resource::<HitCapture>();
        world.resource_scope::<HitCapture, _>(|world, mut capture| {
            if capture.size != (mask_w, mask_h) {
                if let Some((request, _)) = capture.pending.take() {
                    world.despawn(request);
                }
                if let Some(camera) = capture.camera.take() {
                    if let Some(RenderTarget::Image(target)) = world.get::<RenderTarget>(camera) {
                        let id = target.handle.id();
                        world.resource_mut::<Assets<Image>>().remove(id);
                    }
                    world.despawn(camera);
                }
                capture.result = None;
                capture.next = None;
                capture.size = (mask_w, mask_h);
            }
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
                let Some((transform, projection)) = world
                    .query_filtered::<(&Transform, &Projection), With<AvatarCamera>>()
                    .iter(world)
                    .next()
                    .map(|(transform, projection)| (*transform, projection.clone()))
                else {
                    return;
                };
                let camera = match capture.camera {
                    Some(camera) => {
                        world.entity_mut(camera).insert((transform, projection));
                        camera
                    }
                    None => {
                        let target =
                            world
                                .resource_mut::<Assets<Image>>()
                                .add(Image::new_target_texture(
                                    mask_w,
                                    mask_h,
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
                                layers,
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
            let geometry_revision = capture.geometry_revision;
            let request = world
                .spawn(Screenshot::image(target))
                .observe(
                    move |event: On<ScreenshotCaptured>, mut capture: ResMut<HitCapture>| {
                        if !capture
                            .pending
                            .is_some_and(|(entity, _)| entity == event.entity)
                        {
                            return;
                        }
                        capture.pending = None;
                        if capture.geometry_revision != geometry_revision {
                            return;
                        }
                        match event.image.clone().try_into_dynamic() {
                            Ok(image) => {
                                let image = image.into_rgba8();
                                capture.result = Some(if image.dimensions() == (mask_w, mask_h) {
                                    image
                                } else {
                                    image::imageops::resize(
                                        &image,
                                        mask_w,
                                        mask_h,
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
