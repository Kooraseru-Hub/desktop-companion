//! Shared renderer lifecycle, scene preparation and bounded capture.

#[cfg(target_os = "linux")]
mod hit_mask;
mod native_cache;
pub(crate) mod native_model;
pub(crate) mod skin;

use crate::app::model::Model;
use anyhow::{Context, Result, bail, ensure};
use bevy::ecs::schedule::IntoScheduleConfigs;
use bevy::{
    asset::{AssetMetaCheck, LoadState},
    camera::RenderTarget,
    color::{ColorToPacked, LinearRgba, Srgba},
    core_pipeline::tonemapping::{DebandDither, Tonemapping},
    mesh::{
        Mesh,
        skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    },
    prelude::{
        App, AssetPlugin, AssetServer, Assets, Camera, Camera3d, ClearColor, ClearColorConfig,
        Color, Commands, DefaultPlugins, DirectionalLight, EulerRot, Handle, Image, Mesh3d, Msaa,
        On, PerspectiveProjection, PluginGroup, Projection, Quat, Query, Res, ResMut, Resource,
        Startup, Transform, Update, Vec3, WindowPlugin, default,
    },
    render::{
        render_resource::PipelineCache,
        render_resource::TextureFormat,
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
    window::ExitCondition,
};
use bevy_shader_mtoon::MtoonSun;
use bevy_vrm::{VrmPlugin, instance::VrmInstance, loader::Vrm};
use image::RgbaImage;
use std::time::{Duration, Instant};

pub(crate) const WIDTH: u32 = 480;
pub(crate) const HEIGHT: u32 = 560;
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(crate) const MAX_TARGET_DIMENSION: u32 = 4096;

#[derive(bevy::prelude::Component)]
struct AvatarCamera;

#[derive(Resource)]
struct Capture {
    image: Option<Handle<Image>>,
    model: Handle<Vrm>,
    native: bool,
    result: Option<Result<RgbaImage, String>>,
    requested: bool,
    ready_frames: u32,
    pipelines_ready: bool,
    enabled: bool,
    streaming: bool,
    in_flight: usize,
    size: (u32, u32),
}

/// Owns the Bevy scene, GPU target and bounded capture lifecycle for one prepared avatar.
pub(crate) struct Renderer {
    pub(crate) app: App,
    pub(crate) animated: bool,
    pub(crate) vertical: f32,
    camera_x: f32,
    /// Image-space rest floor, used to anchor scaling at the soles rather than texture padding.
    #[cfg(target_os = "linux")]
    pub(crate) floor_fraction: f32,
    #[cfg(target_os = "linux")]
    pub(crate) body_width_fraction: f32,
}

impl Renderer {
    /// Creates an avatar renderer using the configured diagnostic reference when selected.
    ///
    /// # Errors
    /// Reports invalid reference binding, model loading or renderer initialization failure.
    pub(crate) fn new(
        model: Model,
        clip: Option<crate::app::animation::Clip>,
        foot_ik: bool,
    ) -> Result<Self> {
        let reference = crate::app::content::motions::selection()?
            .mate_reference
            .map(|path| {
                crate::app::animation::mate::Reference::load(
                    std::path::Path::new(&path),
                    &model.path,
                )
            })
            .transpose()?;
        Self::with_reference(model, clip, foot_ik, reference)
    }

    /// Creates a renderer with an explicit optional original-rig recording.
    ///
    /// # Errors
    /// Reports unusable model geometry, provider setup or renderer initialization failure.
    pub(crate) fn with_reference(
        model: Model,
        clip: Option<crate::app::animation::Clip>,
        foot_ik: bool,
        reference: Option<crate::app::animation::mate::Reference>,
    ) -> Result<Self> {
        Self::with_lighting(
            model,
            clip,
            foot_ik,
            reference,
            crate::management::LightingTechnology::Auto,
        )
    }

    /// Creates a renderer with explicit lighting technology and optional original-rig recording.
    ///
    /// # Errors
    /// Reports unusable model geometry, provider setup or renderer initialization failure.
    pub(crate) fn with_lighting(
        model: Model,
        clip: Option<crate::app::animation::Clip>,
        foot_ik: bool,
        reference: Option<crate::app::animation::mate::Reference>,
        lighting: crate::management::LightingTechnology,
    ) -> Result<Self> {
        // Reserve room for animated poses beyond the rest-pose bounds.
        let vertical =
            (model.extent.y * 1.28).max(model.extent.x * HEIGHT as f32 / WIDTH as f32 * 1.28);
        let gpu = bevy::render::settings::WgpuSettings::default();
        #[cfg(target_os = "windows")]
        let gpu = bevy::render::settings::WgpuSettings {
            // Prefer the native Windows backend. Adreno's Vulkan storage-binding
            // limit is too small for some VRM morph buffers. Keep explicit user overrides.
            backends: Some(wgpu::Backends::from_env().unwrap_or(wgpu::Backends::DX12)),
            ..gpu
        };
        let mut app = App::new();
        app.insert_resource(ClearColor(Color::NONE))
            .add_plugins(
                DefaultPlugins
                    .set(bevy::render::RenderPlugin {
                        render_creation: gpu.into(),
                        ..default()
                    })
                    .set(AssetPlugin {
                        file_path: model
                            .path
                            .parent()
                            .context("model has no parent directory")?
                            .to_str()
                            .context("model directory is not UTF-8")?
                            .to_owned(),
                        meta_check: AssetMetaCheck::Never,
                        ..default()
                    })
                    .set(WindowPlugin {
                        primary_window: None,
                        exit_condition: ExitCondition::DontExit,
                        ..default()
                    })
                    .disable::<bevy::render::pipelined_rendering::PipelinedRenderingPlugin>()
                    .disable::<bevy::app::TerminalCtrlCHandlerPlugin>(),
            )
            // Deliberately omit VrmPlugins: its SpringBonePlugin would animate the rest pose.
            .add_plugins(VrmPlugin)
            .register_type::<bevy_vrm::spring_bones::SpringBones>()
            .register_type::<bevy_vrm::spring_bones::SpringBoneLogicState>()
            .insert_resource(Capture {
                image: None,
                model: Handle::default(),
                native: false,
                result: None,
                requested: false,
                ready_frames: 0,
                pipelines_ready: false,
                enabled: false,
                streaming: false,
                in_flight: 0,
                size: (WIDTH, HEIGHT),
            })
            .insert_resource(bevy::render::error_handler::RenderErrorHandler(
                |error, world, _| {
                    world.resource_mut::<Capture>().result =
                        Some(Err(format!("GPU rendering failed: {}", error.description)));
                    bevy::render::error_handler::RenderErrorPolicy::StopRendering
                },
            ));
        let live = if clip.as_ref().is_some_and(|clip| clip.demo) && reference.is_none() {
            crate::app::content::providers::default_live_motion(&model.path)?
        } else {
            None
        };
        let animated = clip.is_some();
        let mut playback = crate::app::animation::Playback::new(clip, foot_ik);
        playback.reference = reference;
        playback.live = live;
        if playback.live.is_some() {
            eprintln!("Built-in Unity live animation provider enabled");
        }
        if playback.reference.is_some() {
            eprintln!("Mate original-rig local poses enabled; VRMA retargeting bypassed");
        }
        {
            let mut store = app
                .world_mut()
                .resource_mut::<bevy::gizmos::config::GizmoConfigStore>();
            let (config, _) = store.config_mut::<bevy::gizmos::config::DefaultGizmoConfigGroup>();
            config.depth_bias = -1.0;
            config.line.width = 2.0;
            #[cfg(target_os = "linux")]
            {
                config.render_layers =
                    bevy::camera::visibility::RenderLayers::layer(hit_mask::DEBUG_LAYER);
            }
        }
        let native = model.path.extension().is_some_and(|ext| {
            ["pmx", "vca", "vcax"]
                .iter()
                .any(|candidate| ext.eq_ignore_ascii_case(candidate))
        });
        let mut look = crate::app::animation::look::Look::default();
        look.rest_forward = if native { Vec3::Z } else { Vec3::NEG_Z };
        app.insert_resource(playback)
            .insert_resource(look)
            .add_systems(
                Update,
                (
                    crate::app::animation::look::restore,
                    crate::app::animation::animate,
                    crate::app::animation::look::update,
                    crate::app::animation::collect_debug,
                    crate::app::animation::draw_ik,
                    crate::app::animation::look::draw_debug,
                )
                    .chain(),
            );
        if native {
            let mut cached = Some(native_model::load_prepared(&model.path)?);
            app.world_mut().resource_mut::<Capture>().native = true;
            app.add_systems(Startup, move |world: &mut bevy::prelude::World| {
                if let Some(cached) = cached.take()
                    && let Err(error) = native_cache::spawn_cached(world, cached, lighting)
                {
                    world.resource_mut::<Capture>().result =
                        Some(Err(format!("Loading native model: {error:#}")));
                }
            });
        } else if lighting == crate::management::LightingTechnology::Unlit {
            app.add_systems(Update, apply_vrm_unlit);
        }
        let model_name = model
            .path
            .file_name()
            .context("model has no file name")?
            .to_str()
            .context("model filename is not UTF-8")?
            .to_owned();
        app.add_systems(
            Startup,
            move |mut commands: Commands,
                  mut images: ResMut<Assets<Image>>,
                  assets: Res<AssetServer>,
                  mut capture: ResMut<Capture>| {
                let target = images.add(Image::new_target_texture(
                    capture.size.0,
                    capture.size.1,
                    TextureFormat::Rgba8UnormSrgb,
                    None,
                ));
                capture.image = Some(target.clone());
                // Preparation needs CPU geometry; uploading the original skins
                // would allocate a second, unused set of large morph buffers.
                if !native {
                    capture.model = assets
                        .load_builder()
                        .with_settings(|settings: &mut bevy::gltf::GltfLoaderSettings| {
                            settings.load_meshes = bevy::asset::RenderAssetUsages::MAIN_WORLD;
                        })
                        .load(model_name.clone());
                    commands.spawn((
                        VrmInstance(capture.model.clone()),
                        Transform::from_rotation(Quat::from_rotation_y(std::f32::consts::PI)),
                    ));
                }
                let center = if native {
                    model.center
                } else {
                    Quat::from_rotation_y(std::f32::consts::PI) * model.center
                };
                let layers = bevy::camera::visibility::RenderLayers::default();
                #[cfg(target_os = "linux")]
                let layers = layers.with(hit_mask::DEBUG_LAYER);
                let fov = 35.0_f32.to_radians();
                let distance = (vertical * 0.5) / (fov * 0.5).tan();
                commands.spawn((
                    AvatarCamera,
                    layers,
                    Camera3d::default(),
                    Camera {
                        clear_color: ClearColorConfig::Custom(Color::NONE),
                        ..default()
                    },
                    RenderTarget::Image(target.into()),
                    Projection::Perspective(PerspectiveProjection {
                        fov,
                        near: 0.05,
                        far: (distance + model.extent.length() * 4.0).max(20.0),
                        ..default()
                    }),
                    Transform::from_translation(center + Vec3::Z * distance)
                        .looking_at(center, Vec3::Y),
                    Tonemapping::None,
                    DebandDither::Disabled,
                    Msaa::Sample4,
                ));
                commands.spawn((
                    DirectionalLight {
                        illuminance: 10_000.0,
                        shadow_maps_enabled: false,
                        ..default()
                    },
                    Transform::from_rotation(Quat::from_euler(EulerRot::XYZ, -0.35, -0.35, 0.0)),
                    MtoonSun,
                ));
            },
        )
        .add_systems(Update, request_capture)
        .add_systems(bevy::prelude::PostUpdate, prepare_skins);
        while app.plugins_state() == bevy::app::PluginsState::Adding {
            bevy::tasks::tick_global_task_pools_on_main_thread();
            std::thread::sleep(Duration::from_millis(10));
        }
        app.finish();
        app.cleanup();
        if let Some(adapter) = app
            .world()
            .get_resource::<bevy::render::renderer::RenderAdapterInfo>()
        {
            eprintln!("Renderer: {} ({:?})", adapter.name, adapter.backend);
        }
        Ok(Self {
            app,
            animated,
            vertical,
            camera_x: 0.0,
            #[cfg(target_os = "linux")]
            floor_fraction: 0.5 + model.extent.y / (2.0 * vertical),
            #[cfg(target_os = "linux")]
            body_width_fraction: model.extent.x / (vertical * WIDTH as f32 / HEIGHT as f32),
        })
    }

    /// Switches native model materials in-place without restarting the renderer; returns false for VRM.
    pub(crate) fn set_lighting(&mut self, lighting: crate::management::LightingTechnology) -> bool {
        if !self.app.world().resource::<Capture>().native {
            return false;
        }
        native_model::set_lighting(self.app.world_mut(), lighting);
        true
    }

    /// Updates the model-space gaze target; absence releases tracking through its transition.
    pub(crate) fn look_at(&mut self, point: Option<[f32; 2]>) {
        let head = self
            .app
            .world_mut()
            .query::<(
                bevy::prelude::Entity,
                &serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName,
            )>()
            .iter(self.app.world())
            .find_map(|(e, b)| {
                (*b == serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName::Head).then_some(e)
            });
        let depth = head.map_or(0.65, |e| {
            crate::app::animation::position(self.app.world(), e).z + 0.65
        });
        let target = point.and_then(|p| {
            self.app
                .world_mut()
                .query_filtered::<&Transform, bevy::prelude::With<AvatarCamera>>()
                .iter(self.app.world())
                .next()
                .map(|camera| {
                    Vec3::new(
                        camera.translation.x + p[0] * self.vertical * 480.0 / 560.0 * 0.5,
                        camera.translation.y - p[1] * self.vertical * 0.5,
                        // Orthographic cursor rays have no depth. Place the interaction
                        // plane near the avatar, rather than at the distant camera.
                        depth,
                    )
                })
        });
        let mut look = self
            .app
            .world_mut()
            .resource_mut::<crate::app::animation::look::Look>();
        look.target = target;
    }

    /// Supplies the navigation snapshot without transferring world-placement ownership to a provider.
    pub(crate) fn locomotion(&mut self, travel: crate::app::animation::Travel) {
        let x = travel.x;
        self.app
            .world_mut()
            .resource_mut::<crate::app::animation::Playback>()
            .travel = Some(travel);
        self.set_camera_x(x);
    }

    /// Shifts the avatar camera horizontally to follow desktop window placement.
    pub(crate) fn set_camera_x(&mut self, x: f32) {
        let world = self.app.world_mut();
        let delta = x - self.camera_x;
        let mut applied = false;
        for mut transform in world
            .query_filtered::<&mut Transform, bevy::prelude::With<Camera3d>>()
            .iter_mut(world)
        {
            transform.translation.x += delta;
            applied = true;
        }
        if applied {
            self.camera_x = x;
        }
    }

    /// Advances the scene to the requested animation time and observes loading/capture errors.
    ///
    /// # Errors
    /// Reports failed asset loading, provider evaluation or GPU capture.
    pub(crate) fn update(&mut self, seconds: f32) -> Result<()> {
        let cache = self
            .app
            .sub_app(bevy::render::RenderApp)
            .world()
            .resource::<PipelineCache>();
        for pipeline in cache.pipelines() {
            if let bevy::render::render_resource::CachedPipelineState::Err(error) = &pipeline.state
            {
                match error {
                    bevy::shader::ShaderCacheError::ShaderNotLoaded(_)
                    | bevy::shader::ShaderCacheError::ShaderImportNotYetAvailable => {}
                    _ => bail!("render pipeline failed: {error}"),
                }
            }
        }
        let ready = cache.waiting_pipelines().next().is_none();
        self.app
            .world_mut()
            .resource_mut::<Capture>()
            .pipelines_ready = ready;
        self.app
            .world_mut()
            .resource_mut::<crate::app::animation::Playback>()
            .seconds = seconds;
        self.app.update();
        if let Some(error) = &self
            .app
            .world()
            .resource::<crate::app::animation::Playback>()
            .error
        {
            bail!("{error}");
        }
        if let Some(Err(error)) = &self.app.world().resource::<Capture>().result {
            bail!("{error}");
        }
        Ok(())
    }

    /// Returns the current maximum IK target residual in model-space units.
    pub(crate) fn max_foot_error(&self) -> f32 {
        self.app
            .world()
            .resource::<crate::app::animation::Playback>()
            .max_error()
    }

    /// Reports whether scene preparation has accumulated the required warmup frames.
    pub(crate) fn ready(&self) -> bool {
        self.app.world().resource::<Capture>().ready_frames >= 20
    }

    /// Returns the prepared GPU target view when available; ownership remains with the renderer.
    #[cfg(target_os = "linux")]
    pub(crate) fn source_view(&self) -> Option<bevy::render::render_resource::TextureView> {
        let handle = self.app.world().resource::<Capture>().image.as_ref()?;
        self.app
            .sub_app(bevy::render::RenderApp)
            .world()
            .resource::<bevy::render::render_asset::RenderAssets<bevy::render::texture::GpuImage>>()
            .get(handle)
            .map(|image| image.texture_view.clone())
    }

    /// Requests a new readback and discards the previous capture result.
    pub(crate) fn request_capture(&mut self) {
        let mut capture = self.app.world_mut().resource_mut::<Capture>();
        capture.enabled = true;
        capture.requested = false;
        capture.result = None;
    }

    /// Enables bounded ongoing readbacks for native Windows presentation.
    #[cfg(target_os = "windows")]
    pub(crate) fn stream_frames(&mut self) {
        let mut capture = self.app.world_mut().resource_mut::<Capture>();
        capture.enabled = true;
        capture.streaming = true;
    }

    /// Resizes the GPU target and resets warmup before subsequent presentation.
    ///
    /// # Errors
    /// Rejects dimensions outside the supported range or a missing prepared target.
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    pub(crate) fn resize_target(&mut self, width: u32, height: u32) -> Result<()> {
        ensure!(
            (1..=MAX_TARGET_DIMENSION).contains(&width) && (1..=MAX_TARGET_DIMENSION).contains(&height),
            "invalid render dimensions"
        );
        let mut capture = self.app.world_mut().resource_mut::<Capture>();
        if capture.size == (width, height) {
            return Ok(());
        }
        capture.size = (width, height);
        capture.ready_frames = 0;
        let handle = capture.image.clone();
        if let Some(handle) = handle {
            self.app
                .world_mut()
                .resource_mut::<Assets<Image>>()
                .get_mut(&handle)
                .context("missing avatar render target")?
                .resize(bevy::render::render_resource::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                });
        }
        Ok(())
    }

    /// Consumes the latest completed readback, preserving its failure as a result.
    pub(crate) fn take_capture(&mut self) -> Option<Result<RgbaImage, String>> {
        self.app.world_mut().resource_mut::<Capture>().result.take()
    }
}

/// Renders a bounded headless avatar capture at the requested animation time.
///
/// # Errors
/// Reports model loading, provider evaluation, rendering or readback failure.
pub(crate) fn avatar(
    model: Model,
    clip: Option<crate::app::animation::Clip>,
    foot_ik: bool,
    seconds: f32,
    preview_walk: bool,
    preview_direction: Option<f32>,
    walk_clip: Option<crate::app::clip::Clip>,
) -> Result<RgbaImage> {
    let mut renderer = Renderer::new(model, clip, foot_ik)?;
    if let Some(walk_clip) = walk_clip {
        renderer
            .app
            .world_mut()
            .resource_mut::<crate::app::animation::Playback>()
            .walk_clip = walk_clip;
    }
    if preview_walk {
        let playback = renderer
            .app
            .world()
            .resource::<crate::app::animation::Playback>();
        let duration = playback.walk_duration();
        renderer.locomotion(crate::app::animation::Travel {
            blend: 1.0,
            cycle: (seconds / duration).rem_euclid(1.0),
            direction: preview_direction.unwrap_or(1.0),
            yaw: preview_direction.map_or(0.0, |direction| direction * std::f32::consts::FRAC_PI_2),
            ..Default::default()
        });
    }
    renderer.request_capture();
    let started = Instant::now();
    loop {
        renderer.update(seconds)?;
        if let Some(image) = renderer.take_capture() {
            let image = image.map_err(anyhow::Error::msg)?;
            ensure!(
                image.pixels().any(|p| p[3] != 0),
                "renderer produced an empty image"
            );
            ensure!(
                image.pixels().any(|p| p[3] == 0),
                "renderer produced an opaque background"
            );
            eprintln!(
                "Captured {}×{} at animation time {seconds:.3}s",
                image.width(),
                image.height()
            );
            return Ok(image);
        }
        ensure!(
            started.elapsed() < Duration::from_secs(90),
            "avatar rendering timed out"
        );
        std::thread::sleep(Duration::from_millis(16));
    }
}

fn request_capture(
    mut commands: Commands,
    mut capture: ResMut<Capture>,
    server: Res<AssetServer>,
    meshes: Query<&Mesh3d>,
) {
    if let Some(LoadState::Failed(error)) = server.get_load_state(capture.model.id()) {
        capture.result = Some(Err(format!("VRM load failed: {error}")));
        return;
    }
    if (!capture.native && !server.is_loaded_with_dependencies(capture.model.id()))
        || meshes.is_empty()
        || !capture.pipelines_ready
    {
        capture.ready_frames = 0;
        return;
    }
    // Allow extraction, GPU uploads and newly queued material pipelines to settle.
    capture.ready_frames = capture.ready_frames.saturating_add(1).min(20);
    // Keep a small pipeline occupied instead of waiting multiple render ticks
    // for each individual readback. The newest completed frame wins.
    if capture.ready_frames < 20
        || !capture.enabled
        || (!capture.streaming && capture.requested)
        || capture.in_flight >= 3
    {
        return;
    }
    let Some(target) = &capture.image else {
        return;
    };
    commands.spawn(Screenshot::image(target.clone())).observe(
        |event: On<ScreenshotCaptured>, mut capture: ResMut<Capture>| {
            capture.in_flight = capture.in_flight.saturating_sub(1);
            let converted = event
                .image
                .clone()
                .try_into_dynamic()
                .map(|image| {
                    let mut pixels = image.to_rgba8();
                    for pixel in pixels.pixels_mut() {
                        pixel.0 = straight_pixel(pixel.0);
                    }
                    pixels
                })
                .map_err(|error| format!("GPU readback conversion failed: {error}"));
            if converted.is_err() || !matches!(capture.result.as_ref(), Some(Err(_))) {
                capture.result = Some(converted);
            }
        },
    );
    capture.requested = true;
    capture.in_flight += 1;
}

fn apply_vrm_unlit(
    mut commands: Commands,
    mtoon_entities: Query<(
        bevy::prelude::Entity,
        &bevy::prelude::MeshMaterial3d<bevy_shader_mtoon::MtoonMaterial>,
    )>,
    mtoons: Res<Assets<bevy_shader_mtoon::MtoonMaterial>>,
    mut standards: ResMut<Assets<bevy::pbr::StandardMaterial>>,
) {
    for (entity, handle) in &mtoon_entities {
        let Some(mtoon) = mtoons.get(&handle.0) else {
            continue;
        };
        let replacement = standards.add(bevy::pbr::StandardMaterial {
            base_color: mtoon.base_color,
            base_color_texture: mtoon.base_color_texture.clone(),
            emissive_texture: mtoon.emissive_texture.clone(),
            alpha_mode: mtoon.alpha_mode,
            cull_mode: (!mtoon.double_sided).then_some(bevy::render::render_resource::Face::Back),
            unlit: true,
            ..Default::default()
        });
        commands
            .entity(entity)
            .remove::<bevy::prelude::MeshMaterial3d<bevy_shader_mtoon::MtoonMaterial>>()
            .insert(bevy::prelude::MeshMaterial3d(replacement));
    }
}

#[derive(bevy::prelude::Component)]
struct SkinReady;

type SkinSource<'a> = (
    bevy::prelude::Entity,
    &'a mut Mesh3d,
    Option<&'a mut SkinnedMesh>,
    Option<&'a bevy_shader_mtoon::OutlineSync>,
);

fn prepare_skins(
    mut commands: Commands,
    mut skins: Query<SkinSource<'_>, bevy::prelude::Without<SkinReady>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut bindposes: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut capture: ResMut<Capture>,
) {
    for (entity, mut mesh_handle, skin, outline) in &mut skins {
        // MToon's outline system reads vertex attributes on subsequent updates.
        // Its sources must retain MAIN_WORLD data even after GPU extraction.
        let usage = if outline.is_some() {
            bevy::asset::RenderAssetUsages::MAIN_WORLD
                | bevy::asset::RenderAssetUsages::RENDER_WORLD
        } else {
            bevy::asset::RenderAssetUsages::RENDER_WORLD
        };
        let Some(mut skin) = skin.filter(|skin| skin.joints.len() > 256) else {
            // Rigid meshes and already-small skins use their original geometry.
            let Some(mut mesh) = meshes.get_mut(&mesh_handle.0) else {
                continue;
            };
            mesh.asset_usage = usage;
            commands.entity(entity).insert(SkinReady);
            continue;
        };
        let (Some(mesh), Some(poses)) = (
            meshes.get(&mesh_handle.0),
            bindposes.get(&skin.inverse_bindposes),
        ) else {
            continue;
        };
        match crate::app::rendering::skin::compact(mesh, &skin, poses) {
            Ok(mut compact) => {
                // Skin indices/bounds are finalized before extraction. Animation
                // updates bones. Only CPU consumers such as MToon outline
                // generation require the geometry to survive GPU extraction.
                compact.mesh.asset_usage = usage;
                eprintln!(
                    "Compacted skin: {} -> {} referenced joints (geometry and weights unchanged)",
                    skin.joints.len(),
                    compact.joints.len()
                );
                mesh_handle.0 = meshes.add(compact.mesh);
                skin.joints = compact.joints;
                skin.inverse_bindposes =
                    bindposes.add(SkinnedMeshInverseBindposes::from(compact.bindposes));
                commands.entity(entity).insert(SkinReady);
            }
            Err(error) => {
                capture.result = Some(Err(format!("preparing skin: {error:#}")));
            }
        }
    }
}

/// MSAA resolves coverage against transparent black in linear space. PNG/image
/// pixels need straight alpha; the Wayland host then premultiplies encoded RGB
/// for wl_shm. Dividing encoded sRGB directly would produce bright edge fringes.
fn straight_pixel(pixel: [u8; 4]) -> [u8; 4] {
    if pixel[3] == 0 {
        return [0; 4];
    }
    if pixel[3] == 255 {
        return pixel;
    }
    let mut linear = LinearRgba::from(Srgba::from_u8_array(pixel));
    linear.red /= linear.alpha;
    linear.green /= linear.alpha;
    linear.blue /= linear.alpha;
    Srgba::from(linear).to_u8_array()
}

#[cfg(test)]
mod tests {
    #[derive(serde::Deserialize)]
    struct Case {
        resolved: [u8; 4],
        straight: [u8; 4],
    }
    #[test]
    fn resolved_msaa_edges_preserve_color_at_partial_coverage() {
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("tests/resolve.json")).expect("valid MSAA fixtures");
        for case in cases {
            assert_eq!(super::straight_pixel(case.resolved), case.straight);
        }
    }
}

#[cfg(test)]
mod preparation_tests {
    use super::*;
    use bevy::{
        asset::RenderAssetUsages,
        math::Mat4,
        mesh::{PrimitiveTopology, morph::MorphAttributes},
    };
    use serde::Deserialize;
    #[derive(Deserialize)]
    struct Fixture {
        positions: Vec<[f32; 3]>,
        weights: Vec<[f32; 4]>,
        morph_position: [f32; 3],
        cases: Vec<Case>,
    }
    #[derive(Deserialize)]
    struct Case {
        joints: usize,
        indices: [u16; 4],
        replacement: bool,
    }

    #[test]
    fn preparation_preserves_cpu_geometry_only_for_outline_sources() {
        let fixture: Fixture =
            serde_json::from_str(include_str!("tests/mesh-preparation.json")).unwrap();
        for case in &fixture.cases {
            for outline in [false, true] {
                let mut app = App::new();
                app.init_resource::<Assets<Mesh>>()
                    .init_resource::<Assets<SkinnedMeshInverseBindposes>>()
                    .insert_resource(Capture {
                        image: None,
                        model: Handle::default(),
                        native: false,
                        result: None,
                        requested: false,
                        ready_frames: 0,
                        pipelines_ready: false,
                        enabled: false,
                        streaming: false,
                        in_flight: 0,
                        size: (WIDTH, HEIGHT),
                    })
                    .add_systems(Update, prepare_skins);
                let mut mesh = Mesh::new(
                    PrimitiveTopology::TriangleList,
                    RenderAssetUsages::MAIN_WORLD,
                );
                mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, fixture.positions.clone());
                mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, fixture.weights.clone());
                mesh.insert_attribute(
                    Mesh::ATTRIBUTE_JOINT_INDEX,
                    bevy::mesh::VertexAttributeValues::Uint16x4(vec![case.indices]),
                );
                mesh.set_morph_targets(vec![MorphAttributes::new(
                    Vec3::from_array(fixture.morph_position),
                    Vec3::ZERO,
                    Vec3::ZERO,
                )]);
                let original = app.world_mut().resource_mut::<Assets<Mesh>>().add(mesh);
                let entity = app.world_mut().spawn(Mesh3d(original.clone())).id();
                if outline {
                    app.world_mut()
                        .entity_mut(entity)
                        .insert(bevy_shader_mtoon::OutlineSync);
                }
                if case.joints > 0 {
                    let joints = (0..case.joints)
                        .map(|_| app.world_mut().spawn_empty().id())
                        .collect();
                    let bindposes = app
                        .world_mut()
                        .resource_mut::<Assets<SkinnedMeshInverseBindposes>>()
                        .add(SkinnedMeshInverseBindposes::from(vec![
                            Mat4::IDENTITY;
                            case.joints
                        ]));
                    app.world_mut().entity_mut(entity).insert(SkinnedMesh {
                        joints,
                        inverse_bindposes: bindposes,
                    });
                }
                app.update();
                let world = app.world_mut();
                assert!(world.resource::<Capture>().result.is_none());
                let drawn = world.entity(entity).get::<Mesh3d>().unwrap().0.clone();
                assert_eq!(drawn.id() != original.id(), case.replacement);
                let mut meshes = world.resource_mut::<Assets<Mesh>>();
                if case.replacement {
                    assert_eq!(
                        meshes.get(&original).unwrap().asset_usage,
                        RenderAssetUsages::MAIN_WORLD,
                        "an original replaced mesh must never allocate unused GPU buffers"
                    );
                }
                let mut mesh = meshes.get_mut(&drawn).unwrap();
                assert_eq!(
                    mesh.asset_usage,
                    if outline {
                        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD
                    } else {
                        RenderAssetUsages::RENDER_WORLD
                    }
                );
                if outline {
                    assert!(mesh.attribute(Mesh::ATTRIBUTE_POSITION).is_some());
                    assert_eq!(
                        mesh.morph_targets().unwrap()[0].position,
                        Vec3::from_array(fixture.morph_position)
                    );
                } else {
                    let gpu = mesh.take_gpu_data().unwrap();
                    assert!(
                        mesh.try_morph_targets().is_err(),
                        "ordinary meshes release CPU geometry on extraction"
                    );
                    assert_eq!(
                        gpu.morph_targets().unwrap()[0].position,
                        Vec3::from_array(fixture.morph_position)
                    );
                }
            }
        }
    }
}

/// Deterministic visual regression recording using explicit GPU readbacks.
pub(crate) fn record_motion(
    model: Model,
    clip: Option<crate::app::animation::Clip>,
    directory: &std::path::Path,
) -> Result<()> {
    std::fs::create_dir_all(directory)?;
    let mut renderer = Renderer::new(model, clip, false)?;
    let mut walk = crate::app::navigation::Walk::default();
    let playback = renderer
        .app
        .world()
        .resource::<crate::app::animation::Playback>();
    let duration = playback.walk_duration();
    walk.configure_motion(560.0 / renderer.vertical, duration);
    let mut trace = Vec::new();
    for frame in 0..180 {
        let time = frame as f32 / 30.0;
        walk.advance(1.0 / 30.0, 4.0);
        renderer.request_capture();
        let started = Instant::now();
        loop {
            renderer.locomotion(crate::app::animation::Travel::from(&walk));
            renderer.update(time)?;
            if let Some(image) = renderer.take_capture() {
                image
                    .map_err(anyhow::Error::msg)?
                    .save(directory.join(format!("{frame:04}.png")))?;
                break;
            }
            ensure!(
                started.elapsed() < Duration::from_secs(90),
                "recording frame timed out"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        trace.push(serde_json::json!({"frame":frame,"time":time,"x":walk.x,"yaw":walk.yaw,"blend":walk.blend,"cycle":walk.cycle,"phase":walk.phase_name()}));
    }
    std::fs::write(
        directory.join("trace.json"),
        serde_json::to_vec_pretty(&trace)?,
    )?;
    Ok(())
}
