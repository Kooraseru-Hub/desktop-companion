//! Shared renderer lifecycle, scene preparation and bounded capture.

#[cfg(target_os = "linux")]
pub(crate) mod attachment;
#[cfg(target_os = "linux")]
mod hit_mask;
mod native_cache;
pub(crate) mod native_model;
pub(crate) mod physics_validation;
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
        Color, Commands, Component, DefaultPlugins, DirectionalLight, Entity, EulerRot,
        GlobalAmbientLight, Handle, Image, Mesh3d, Msaa, On, PerspectiveProjection, PluginGroup,
        PointLight, Projection, Quat, Query, Res, ResMut, Resource, Startup, Transform, Update,
        Vec3, WindowPlugin, With, default,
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
use std::collections::{BTreeMap, HashSet};
use std::time::{Duration, Instant};

pub(crate) const WIDTH: u32 = 480;
pub(crate) const HEIGHT: u32 = 560;

fn model_backends() -> wgpu::Backends {
    if let Some(env_backends) = wgpu::Backends::from_env() {
        return env_backends;
    }
    #[cfg(target_os = "windows")]
    {
        wgpu::Backends::DX12 | wgpu::Backends::VULKAN
    }
    #[cfg(target_os = "linux")]
    {
        wgpu::Backends::VULKAN
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        wgpu::Backends::all()
    }
}

fn backend_label(backend: wgpu::Backend) -> &'static str {
    match backend {
        wgpu::Backend::Vulkan => "vulkan",
        wgpu::Backend::Dx12 => "dx12",
        wgpu::Backend::Metal => "metal",
        wgpu::Backend::Gl => "gl",
        wgpu::Backend::BrowserWebGpu => "webgpu",
        wgpu::Backend::Noop => "noop",
    }
}

fn map_device_type(device_type: wgpu::DeviceType) -> crate::management::GraphicsDeviceType {
    match device_type {
        wgpu::DeviceType::DiscreteGpu => crate::management::GraphicsDeviceType::DiscreteGpu,
        wgpu::DeviceType::IntegratedGpu => crate::management::GraphicsDeviceType::IntegratedGpu,
        wgpu::DeviceType::VirtualGpu => crate::management::GraphicsDeviceType::VirtualGpu,
        wgpu::DeviceType::Cpu => crate::management::GraphicsDeviceType::Cpu,
        wgpu::DeviceType::Other => crate::management::GraphicsDeviceType::Other,
    }
}

fn adapter_id_for(
    backend: &str,
    vendor: u32,
    device: u32,
    pci_bus_id: &str,
    ordinal: usize,
) -> String {
    let bus = if pci_bus_id.is_empty() {
        "none"
    } else {
        pci_bus_id
    };
    format!("{backend}:{vendor:04x}:{device:04x}:{bus}:{ordinal}")
}

fn check_model_adapter_support(adapter: &wgpu::Adapter) -> (bool, Option<String>) {
    let limits = adapter.limits();
    if limits.max_texture_dimension_2d < MAX_TARGET_DIMENSION {
        return (
            false,
            Some(format!(
                "Max 2D texture size {} is below required {}",
                limits.max_texture_dimension_2d, MAX_TARGET_DIMENSION
            )),
        );
    }
    if limits.max_storage_buffers_per_shader_stage < 2 {
        return (
            false,
            Some("Adapter lacks required storage buffer bindings for rendering".to_owned()),
        );
    }
    (true, None)
}

fn create_model_wgpu_instance() -> wgpu::Instance {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = model_backends();
    wgpu::Instance::new(desc)
}

/// Enumerates all adapters visible to the model renderer backend with deterministic unique IDs.
pub(crate) fn enumerate_graphics_adapters() -> Vec<crate::management::GraphicsAdapterInfo> {
    let instance = create_model_wgpu_instance();
    let backends = model_backends();
    let adapters = bevy::tasks::block_on(instance.enumerate_adapters(backends));
    let mut ordinals: BTreeMap<(String, u32, u32, String), usize> = BTreeMap::new();
    let mut result = Vec::with_capacity(adapters.len());
    for adapter in adapters {
        let info = adapter.get_info();
        let backend = backend_label(info.backend).to_owned();
        let key = (
            backend.clone(),
            info.vendor,
            info.device,
            info.device_pci_bus_id.clone(),
        );
        let ordinal = *ordinals.entry(key).and_modify(|n| *n += 1).or_insert(0);
        let id = adapter_id_for(
            &backend,
            info.vendor,
            info.device,
            &info.device_pci_bus_id,
            ordinal,
        );
        let (supports_model_renderer, unusable_reason) = check_model_adapter_support(&adapter);
        result.push(crate::management::GraphicsAdapterInfo {
            id,
            name: info.name,
            vendor: info.vendor,
            device: info.device,
            pci_bus_id: info.device_pci_bus_id,
            device_type: map_device_type(info.device_type),
            backend,
            driver: info.driver,
            driver_info: info.driver_info,
            supports_model_renderer,
            unusable_reason,
        });
    }
    result
}

fn request_safe_device_for_adapter(
    adapter: &wgpu::Adapter,
    label: &'static str,
) -> std::result::Result<(wgpu::Device, wgpu::Queue), wgpu::RequestDeviceError> {
    let info = adapter.get_info();
    let mut features = adapter.features();
    // Stay strictly compliant with `unsafe_code = "forbid"` by excluding experimental features.
    features.remove(wgpu::Features::all_experimental_mask());
    if info.device_type == wgpu::DeviceType::DiscreteGpu {
        features.remove(wgpu::Features::MAPPABLE_PRIMARY_BUFFERS);
    }
    let descriptor = wgpu::DeviceDescriptor {
        label: Some(label),
        required_features: features,
        required_limits: adapter.limits(),
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
        memory_hints: wgpu::MemoryHints::default(),
        trace: wgpu::Trace::Off,
    };
    bevy::tasks::block_on(adapter.request_device(&descriptor))
}

/// Initializes Bevy 0.20's `RenderCreation::manual` targeting an exact adapter ID,
/// falling back gracefully without panicking if the requested adapter is unavailable
/// or fails device creation.
pub(crate) fn initialize_manual_render_creation(
    requested_id: Option<&str>,
) -> Result<(
    bevy::render::settings::RenderCreation,
    crate::management::ActiveGraphicsStatus,
)> {
    let requested = requested_id
        .map(str::trim)
        .filter(|id| !id.is_empty() && !id.eq_ignore_ascii_case("auto"))
        .map(str::to_owned);
    let instance = create_model_wgpu_instance();
    let backends = model_backends();
    let adapters = bevy::tasks::block_on(instance.enumerate_adapters(backends));

    let mut ordinals: BTreeMap<(String, u32, u32, String), usize> = BTreeMap::new();
    let mut identified: Vec<(String, wgpu::AdapterInfo, wgpu::Adapter)> =
        Vec::with_capacity(adapters.len());
    for adapter in adapters {
        let info = adapter.get_info();
        let backend = backend_label(info.backend).to_owned();
        let key = (
            backend.clone(),
            info.vendor,
            info.device,
            info.device_pci_bus_id.clone(),
        );
        let ordinal = *ordinals.entry(key).and_modify(|n| *n += 1).or_insert(0);
        let id = adapter_id_for(
            &backend,
            info.vendor,
            info.device,
            &info.device_pci_bus_id,
            ordinal,
        );
        identified.push((id, info, adapter));
    }

    let mut fallback_reason: Option<String> = None;
    let mut chosen: Option<(
        String,
        wgpu::AdapterInfo,
        wgpu::Adapter,
        wgpu::Device,
        wgpu::Queue,
    )> = None;

    if let Some(ref target_id) = requested {
        if let Some((id, info, adapter)) = identified.iter().find(|(id, _, _)| id == target_id) {
            let (supported, reason) = check_model_adapter_support(adapter);
            if !supported {
                fallback_reason = Some(format!(
                    "Requested adapter '{target_id}' is incompatible: {}",
                    reason.unwrap_or_else(|| "missing required capabilities".to_owned())
                ));
            } else {
                match request_safe_device_for_adapter(adapter, "desktop-companion model renderer") {
                    Ok((device, queue)) => {
                        chosen = Some((id.clone(), info.clone(), adapter.clone(), device, queue));
                    }
                    Err(err) => {
                        fallback_reason = Some(format!(
                            "Requested adapter '{}' failed device creation: {err}",
                            info.name
                        ));
                    }
                }
            }
        } else {
            fallback_reason = Some(format!(
                "Requested adapter '{target_id}' is not currently available"
            ));
        }
    }

    if chosen.is_none() {
        let default_adapter =
            bevy::tasks::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            }))
            .context("No usable GPU adapter found for model rendering")?;
        let default_info = default_adapter.get_info();
        let default_id = identified
            .iter()
            .find(|(_, info, _)| {
                info.backend == default_info.backend
                    && info.vendor == default_info.vendor
                    && info.device == default_info.device
                    && info.device_pci_bus_id == default_info.device_pci_bus_id
            })
            .map(|(id, _, _)| id.clone())
            .unwrap_or_else(|| {
                adapter_id_for(
                    backend_label(default_info.backend),
                    default_info.vendor,
                    default_info.device,
                    &default_info.device_pci_bus_id,
                    0,
                )
            });
        let (device, queue) =
            request_safe_device_for_adapter(&default_adapter, "desktop-companion model renderer")
                .context("Failed to create GPU device for model rendering")?;
        chosen = Some((default_id, default_info, default_adapter, device, queue));
    }

    let (active_id, active_info, adapter, device, queue) = chosen.expect("chosen adapter");
    let driver = if active_info.driver_info.is_empty() {
        active_info.driver.clone()
    } else if active_info.driver.is_empty() {
        active_info.driver_info.clone()
    } else {
        format!("{} ({})", active_info.driver, active_info.driver_info)
    };
    let status = crate::management::ActiveGraphicsStatus {
        requested_id: requested,
        active_id: Some(active_id),
        active_name: Some(active_info.name.clone()),
        active_backend: Some(backend_label(active_info.backend).to_owned()),
        active_driver: (!driver.is_empty()).then_some(driver),
        fallback_reason,
        verified: true,
    };
    let render_creation = bevy::render::settings::RenderCreation::manual(
        bevy::render::renderer::RenderDevice::from(device),
        bevy::render::renderer::RenderQueue::new(queue),
        bevy::render::renderer::RenderAdapterInfo::new(active_info),
        bevy::render::renderer::RenderAdapter::new(adapter),
        bevy::render::renderer::RenderInstance::new(instance),
    );
    Ok((render_creation, status))
}

#[derive(Clone)]
pub(crate) struct SharedGpu {
    device: bevy::render::renderer::RenderDevice,
    queue: bevy::render::renderer::RenderQueue,
    adapter_info: bevy::render::renderer::RenderAdapterInfo,
    adapter: bevy::render::renderer::RenderAdapter,
    instance: bevy::render::renderer::RenderInstance,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BackdropSample {
    pub color: [f32; 3],
    pub luminance: f32,
}

#[derive(Component)]
struct ManagedPointLight;

#[derive(Resource, Default)]
struct ModelCenter(Vec3);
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

#[derive(Component, Clone, Default)]
struct ManualBoneMappings {
    bindings: BTreeMap<u32, Option<String>>,
    applied: HashSet<u32>,
}

#[derive(Resource, Default)]
struct GlobalManualBoneMappings(ManualBoneMappings);

#[derive(Resource, Default)]
struct ManualMappingWorkPending(bool);

impl ManualBoneMappings {
    fn from_overrides(overrides: &BTreeMap<String, Option<String>>) -> Self {
        let bindings = overrides.iter().filter_map(|(node, target)| {
            let index = node.strip_prefix("n:")?.parse::<u32>().ok()?;
            if let Some(target) = target
                && humanoid_bone_for_mapping(target).is_none()
                && !chain_target_for_mapping(target).is_some()
            {
                eprintln!("Manual mapping {node} -> {target} is not a supported retarget target; named source tracks remain available.");
            }
            Some((index, target.clone()))
        }).collect();
        Self {
            bindings,
            applied: HashSet::new(),
        }
    }
}

fn humanoid_bone_for_mapping(
    mapping: &str,
) -> Option<serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName> {
    let companion_joints::JointId::Canonical(joint) =
        companion_joints::JointId::parse(mapping).ok()?
    else {
        return None;
    };
    let mut chars = joint.as_str().chars();
    let first = chars.next()?;
    let name = first.to_lowercase().collect::<String>() + chars.as_str();
    serde_json::from_value(serde_json::Value::String(name)).ok()
}

fn chain_target_for_mapping(mapping: &str) -> Option<String> {
    let joint = companion_joints::JointId::parse(mapping).ok()?;
    match &joint {
        companion_joints::JointId::Chain { base, .. }
            if companion_joints::JointId::is_standardized_chain_base(base) =>
        {
            Some(joint.to_string())
        }
        _ => None,
    }
}

fn is_descendant_of(world: &bevy::prelude::World, entity: Entity, root: Entity) -> bool {
    let mut current = entity;
    for _ in 0..4096 {
        if current == root {
            return true;
        }
        let Some(parent) = world.get::<bevy::prelude::ChildOf>(current) else {
            return false;
        };
        current = parent.parent();
    }
    false
}

fn apply_mapping_set(
    world: &mut bevy::prelude::World,
    scope: Option<Entity>,
    mappings: &mut ManualBoneMappings,
    nodes: &[(Entity, u32)],
) {
    if mappings.bindings.is_empty() {
        return;
    }
    for &(entity, index) in nodes {
        let Some(mapping) = mappings.bindings.get(&index).cloned() else {
            continue;
        };
        if mappings.applied.contains(&index)
            || scope.is_some_and(|root| !is_descendant_of(world, entity, root))
        {
            continue;
        }
        if mapping.is_none()
            || mapping.as_deref().is_some_and(|value| {
                humanoid_bone_for_mapping(value).is_some()
                    || chain_target_for_mapping(value).is_some()
            })
        {
            let mut node = world.entity_mut(entity);
            node.remove::<serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName>();
            node.remove::<crate::app::animation::MappedJointTarget>();
            if let Some(target) = mapping.as_deref().and_then(humanoid_bone_for_mapping) {
                node.insert(target);
            } else if let Some(target) = mapping.as_deref().and_then(chain_target_for_mapping) {
                node.insert(crate::app::animation::MappedJointTarget(target));
            }
        }
        mappings.applied.insert(index);
    }
}

fn apply_manual_mappings(world: &mut bevy::prelude::World) {
    if world
        .get_resource::<ManualMappingWorkPending>()
        .is_some_and(|pending| !pending.0)
    {
        return;
    }
    let indexed_nodes: Vec<_> = {
        let mut query = world.query::<(
            Entity,
            Option<&crate::app::animation::ModelNodeIndex>,
            Option<&bevy_vrm::extensions::GltfNodeIndex>,
        )>();
        query
            .iter(world)
            .filter_map(|(entity, native, gltf)| {
                native
                    .map(|index| (entity, index.0))
                    .or_else(|| gltf.map(|index| (entity, index.0 as u32)))
            })
            .collect()
    };

    if let Some(mut mappings) = world.remove_resource::<GlobalManualBoneMappings>() {
        apply_mapping_set(world, None, &mut mappings.0, &indexed_nodes);
        world.insert_resource(mappings);
    }

    let roots: Vec<_> = {
        let mut query = world.query_filtered::<Entity, bevy::prelude::With<WorldActorRoot>>();
        query.iter(world).collect()
    };
    for root in roots {
        let Some(mut mappings) = world.entity_mut(root).take::<ManualBoneMappings>() else {
            continue;
        };
        apply_mapping_set(world, Some(root), &mut mappings, &indexed_nodes);
        world.entity_mut(root).insert(mappings);
    }
    let global_pending = world
        .get_resource::<GlobalManualBoneMappings>()
        .is_some_and(|mappings| mappings.0.applied.len() < mappings.0.bindings.len());
    let actor_pending = {
        let mut query =
            world.query_filtered::<&ManualBoneMappings, bevy::prelude::With<WorldActorRoot>>();
        query
            .iter(world)
            .any(|mappings| mappings.applied.len() < mappings.bindings.len())
    };
    if let Some(mut pending) = world.get_resource_mut::<ManualMappingWorkPending>() {
        pending.0 = global_pending || actor_pending;
    }
}

#[cfg(test)]
mod manual_mapping_tests {
    use super::*;
    use serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName;

    #[test]
    fn canonical_targets_translate_to_renderer_humanoid_bones() {
        assert_eq!(humanoid_bone_for_mapping("Hips"), Some(HumanBoneName::Hips));
        assert_eq!(
            humanoid_bone_for_mapping("LeftHand"),
            Some(HumanBoneName::LeftHand)
        );
        assert_eq!(humanoid_bone_for_mapping("Tail.0"), None);
        assert_eq!(
            chain_target_for_mapping("Tail.0"),
            Some("Tail.0".to_owned())
        );
        assert_eq!(humanoid_bone_for_mapping("unknown"), None);
    }

    #[test]
    fn mappings_are_indexed_by_imported_node_identity() {
        let mappings = ManualBoneMappings::from_overrides(
            &[
                ("n:12".to_owned(), Some("Head".to_owned())),
                ("n:13".to_owned(), None),
                ("n:14".to_owned(), Some("Tail.0".to_owned())),
                ("bad".to_owned(), Some("Hips".to_owned())),
            ]
            .into_iter()
            .collect(),
        );
        assert_eq!(mappings.bindings.len(), 3);
        assert_eq!(mappings.bindings.get(&12), Some(&Some("Head".to_owned())));
        assert_eq!(mappings.bindings.get(&13), Some(&None));
        assert_eq!(mappings.bindings.get(&14), Some(&Some("Tail.0".to_owned())));
    }

    #[test]
    fn explicit_mapping_and_unmapping_apply_only_under_their_actor_root() {
        use bevy::prelude::{ChildOf, Name, World};

        let mut world = World::new();
        let first_root = world.spawn((WorldActorRoot, Name::new("first"))).id();
        let second_root = world.spawn((WorldActorRoot, Name::new("second"))).id();
        let first_hips = world
            .spawn((
                crate::app::animation::ModelNodeIndex(0),
                HumanBoneName::Head,
                ChildOf(first_root),
            ))
            .id();
        let second_hips = world
            .spawn((
                crate::app::animation::ModelNodeIndex(0),
                HumanBoneName::Head,
                ChildOf(second_root),
            ))
            .id();
        let explicit_unmap = world
            .spawn((
                crate::app::animation::ModelNodeIndex(1),
                HumanBoneName::Head,
                ChildOf(first_root),
            ))
            .id();
        let mapped_chain = world
            .spawn((
                crate::app::animation::ModelNodeIndex(2),
                ChildOf(first_root),
            ))
            .id();
        world
            .entity_mut(first_root)
            .insert(ManualBoneMappings::from_overrides(
                &[
                    ("n:0".to_owned(), Some("Hips".to_owned())),
                    ("n:1".to_owned(), None),
                    ("n:2".to_owned(), Some("Tail.0".to_owned())),
                ]
                .into_iter()
                .collect(),
            ));

        apply_manual_mappings(&mut world);

        assert_eq!(
            world.get::<HumanBoneName>(first_hips),
            Some(&HumanBoneName::Hips)
        );
        assert_eq!(
            world.get::<HumanBoneName>(second_hips),
            Some(&HumanBoneName::Head)
        );
        assert!(world.get::<HumanBoneName>(explicit_unmap).is_none());
        assert_eq!(
            world.get::<crate::app::animation::MappedJointTarget>(mapped_chain),
            Some(&crate::app::animation::MappedJointTarget(
                "Tail.0".to_owned()
            )),
        );
    }
}

#[cfg(test)]
mod gpu_selection_tests {
    use super::*;

    #[test]
    fn identical_gpus_get_distinct_deterministic_ids() {
        let first = adapter_id_for("vulkan", 0x10de, 0x1f15, "0000:01:00.0", 0);
        let second = adapter_id_for("vulkan", 0x10de, 0x1f15, "0000:02:00.0", 0);
        let same_bus_second = adapter_id_for("vulkan", 0x10de, 0x1f15, "", 1);
        let same_bus_first = adapter_id_for("vulkan", 0x10de, 0x1f15, "", 0);
        assert_ne!(first, second);
        assert_ne!(same_bus_first, same_bus_second);
        assert_eq!(first, "vulkan:10de:1f15:0000:01:00.0:0");
        assert_eq!(same_bus_second, "vulkan:10de:1f15:none:1");
    }
}

/// Owns the Bevy scene, GPU target and bounded capture lifecycle for one prepared avatar.
pub(crate) struct Renderer {
    pub(crate) app: App,
    pub(crate) animated: bool,
    pub(crate) vertical: f32,
    pub(crate) gpu_status: crate::management::ActiveGraphicsStatus,
    camera_x: f32,
    #[cfg(target_os = "linux")]
    camera_window_offset: (f32, f32),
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
        Self::with_lighting_and_gpu(model, clip, foot_ik, reference, lighting, None, None)
    }

    /// Creates a renderer optionally reusing an existing GPU device/queue/instance
    /// or selecting an exact adapter ID.
    pub(crate) fn with_lighting_and_gpu(
        model: Model,
        clip: Option<crate::app::animation::Clip>,
        foot_ik: bool,
        reference: Option<crate::app::animation::mate::Reference>,
        lighting: crate::management::LightingTechnology,
        shared_gpu: Option<SharedGpu>,
        model_gpu: Option<&str>,
    ) -> Result<Self> {
        let (vertical, floor_fraction) = framing_metrics(&model);
        let (render_creation, gpu_status) = if let Some(shared) = shared_gpu {
            let info = &*shared.adapter_info;
            let status = crate::management::ActiveGraphicsStatus {
                requested_id: model_gpu.map(str::to_owned),
                active_id: Some(adapter_id_for(
                    backend_label(info.backend),
                    info.vendor,
                    info.device,
                    &info.device_pci_bus_id,
                    0,
                )),
                active_name: Some(info.name.clone()),
                active_backend: Some(backend_label(info.backend).to_owned()),
                active_driver: (!info.driver.is_empty()).then(|| info.driver.clone()),
                fallback_reason: None,
                verified: true,
            };
            (
                bevy::render::settings::RenderCreation::manual(
                    shared.device,
                    shared.queue,
                    shared.adapter_info,
                    shared.adapter,
                    shared.instance,
                ),
                status,
            )
        } else {
            initialize_manual_render_creation(model_gpu)?
        };
        let mut app = App::new();
        app.insert_resource(ClearColor(Color::NONE))
            .insert_resource(GlobalManualBoneMappings::default())
            .insert_resource(ManualMappingWorkPending::default())
            .add_plugins(
                DefaultPlugins
                    .set(bevy::render::RenderPlugin {
                        render_creation,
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
        app.insert_resource(crate::app::animation::CalibrateArms)
            .insert_resource(playback)
            .insert_resource(look)
            .add_systems(
                Update,
                (
                    apply_manual_mappings,
                    crate::app::animation::animate_character_resources,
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
                commands.insert_resource(ModelCenter(center));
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
            gpu_status,
            camera_x: 0.0,
            #[cfg(target_os = "linux")]
            camera_window_offset: (0.0, 0.0),
            #[cfg(target_os = "linux")]
            floor_fraction,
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

    /// Updates scene lights (key sun, dynamic point lights, and ambient/backdrop tint) in-place.
    pub(crate) fn set_lighting_settings(
        &mut self,
        settings: &crate::management::LightingSettings,
        backdrop: Option<BackdropSample>,
    ) {
        let world = self.app.world_mut();
        let center = world
            .get_resource::<ModelCenter>()
            .map_or(Vec3::ZERO, |c| c.0);

        let mut sun_query =
            world.query_filtered::<(&mut DirectionalLight, &mut Transform), With<MtoonSun>>();
        for (mut light, mut transform) in sun_query.iter_mut(world) {
            light.illuminance = settings.sun_intensity.clamp(0.0, 100_000.0);
            light.color = Color::srgb(
                settings.sun_color[0].clamp(0.0, 1.0),
                settings.sun_color[1].clamp(0.0, 1.0),
                settings.sun_color[2].clamp(0.0, 1.0),
            );
            *transform = Transform::from_rotation(Quat::from_euler(
                EulerRot::XYZ,
                settings.sun_pitch.clamp(-1.55, 1.55),
                settings.sun_yaw,
                0.0,
            ));
        }

        let backdrop_active = settings.backdrop.enabled
            && settings.backdrop.source != crate::management::BackdropSource::Off
            && backdrop.is_some();
        let (amb_color, amb_brightness) = if let (true, Some(sample)) = (backdrop_active, backdrop)
        {
            let s = settings.backdrop.strength.clamp(0.0, 1.0);
            let r = 1.0 * (1.0 - s) + sample.color[0].clamp(0.0, 1.0) * s;
            let g = 1.0 * (1.0 - s) + sample.color[1].clamp(0.0, 1.0) * s;
            let b = 1.0 * (1.0 - s) + sample.color[2].clamp(0.0, 1.0) * s;
            let base = settings.ambient_strength.clamp(0.0, 2.0) * 800.0;
            let boost = sample.luminance.clamp(0.0, 1.0) * s * 600.0;
            (Color::srgb(r, g, b), base + boost)
        } else {
            (
                Color::WHITE,
                settings.ambient_strength.clamp(0.0, 2.0) * 800.0,
            )
        };
        world.insert_resource(GlobalAmbientLight {
            color: amb_color,
            brightness: amb_brightness,
            ..default()
        });

        let old_lights: Vec<Entity> = world
            .query_filtered::<Entity, With<ManagedPointLight>>()
            .iter(world)
            .collect();
        for entity in old_lights {
            world.despawn(entity);
        }

        for spec in settings.point_lights.iter().filter(|p| p.enabled).take(8) {
            world.spawn((
                PointLight {
                    color: Color::srgb(
                        spec.color[0].clamp(0.0, 1.0),
                        spec.color[1].clamp(0.0, 1.0),
                        spec.color[2].clamp(0.0, 1.0),
                    ),
                    intensity: spec.intensity.clamp(0.0, 500_000.0),
                    range: spec.range.clamp(0.2, 50.0),
                    shadow_maps_enabled: false,
                    ..default()
                },
                Transform::from_translation(center + Vec3::from_array(spec.position)),
                ManagedPointLight,
            ));
        }

        let mtoon_tint = if let (true, Some(sample)) = (backdrop_active, backdrop) {
            Some((sample.color, settings.backdrop.strength))
        } else {
            None
        };
        native_model::apply_mtoon_tint(world, mtoon_tint);
    }

    /// Applies saved manual mappings to this character's imported rig.
    pub(crate) fn set_manual_mapping_overrides(
        &mut self,
        overrides: &BTreeMap<String, Option<String>>,
    ) {
        let mappings = ManualBoneMappings::from_overrides(overrides);
        let pending = !mappings.bindings.is_empty();
        self.app
            .world_mut()
            .insert_resource(GlobalManualBoneMappings(mappings));
        if let Some(mut work) = self
            .app
            .world_mut()
            .get_resource_mut::<ManualMappingWorkPending>()
        {
            work.0 = pending;
        }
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

    /// Applies a model-space Y/Z displacement by moving the view in the opposite direction.
    #[cfg(target_os = "linux")]
    pub(crate) fn set_camera_window_offset(&mut self, y: f32, z: f32) {
        let dy = y - self.camera_window_offset.0;
        let dz = z - self.camera_window_offset.1;
        if dy == 0.0 && dz == 0.0 {
            return;
        }
        let world = self.app.world_mut();
        for mut transform in world
            .query_filtered::<&mut Transform, bevy::prelude::With<Camera3d>>()
            .iter_mut(world)
        {
            transform.translation -= Vec3::new(0.0, dy, dz);
        }
        self.camera_window_offset = (y, z);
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

    #[cfg(target_os = "linux")]
    pub(crate) fn diagnostics_target(&self) -> Option<Handle<Image>> {
        self.app.world().resource::<Capture>().image.clone()
    }

    /// Requests a new readback and discards the previous capture result.
    pub(crate) fn request_capture(&mut self) {
        let mut capture = self.app.world_mut().resource_mut::<Capture>();
        capture.enabled = true;
        capture.requested = false;
        capture.result = None;
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn set_desktop_fov(&mut self, degrees: Option<f32>) -> bool {
        let fov = valid_fov(degrees).unwrap_or(35.0).to_radians();
        let world = self.app.world_mut();
        let mut changed = false;
        let mut cameras = world.query_filtered::<&mut Projection, With<AvatarCamera>>();
        for mut projection in cameras.iter_mut(world) {
            if let Projection::Perspective(lens) = &mut *projection
                && lens.fov != fov
            {
                lens.fov = fov;
                changed = true;
            }
        }
        changed
    }

    /// Resizes the GPU target and resets warmup before subsequent presentation.
    ///
    /// # Errors
    /// Rejects dimensions outside the supported range or a missing prepared target.
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    pub(crate) fn resize_target(&mut self, width: u32, height: u32) -> Result<()> {
        ensure!(
            (1..=MAX_TARGET_DIMENSION).contains(&width)
                && (1..=MAX_TARGET_DIMENSION).contains(&height),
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
    mut capture: Option<ResMut<Capture>>,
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
                if let Some(cap) = capture.as_deref_mut() {
                    cap.result = Some(Err(format!("preparing skin: {error:#}")));
                } else {
                    eprintln!("preparing skin: {error:#}");
                }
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

pub(crate) fn framing_metrics(model: &Model) -> (f32, f32) {
    // Reserve generous room for animated poses, jumps, hats, and ears beyond rest-pose bounds.
    let vertical =
        (model.extent.y * 1.65).max(model.extent.x * HEIGHT as f32 / WIDTH as f32 * 1.55);
    let floor_fraction = 0.5 + model.extent.y / (2.0 * vertical);
    (vertical, floor_fraction)
}

fn emote_camera_pose(
    sample: crate::app::emotes::VmdCameraSample,
    scale: f32,
) -> (bevy::prelude::Vec3, bevy::prelude::Quat) {
    let rotation = bevy::prelude::Quat::from_xyzw(
        sample.rotation[0],
        sample.rotation[1],
        sample.rotation[2],
        sample.rotation[3],
    )
    .normalize();
    let scale = scale.clamp(0.0, 4.0);
    let position = if let (Some(target), Some(distance)) = (sample.target_m, sample.distance_m) {
        let target = bevy::prelude::Vec3::new(target[0], target[1], target[2]);
        target - rotation * bevy::prelude::Vec3::Z * (distance * scale)
    } else {
        let position = bevy::prelude::Vec3::new(
            sample.position_m[0],
            sample.position_m[1],
            sample.position_m[2],
        );
        position + rotation * bevy::prelude::Vec3::Z * (position.length() * (scale - 1.0))
    };
    (position, rotation)
}

pub(crate) const WORLD_PIXELS_PER_UNIT: f32 = 250.0;
pub(crate) const WORLD_CAMERA_Z: f32 = 40.0;

/// Convert the requested multiplier to the existing logical render-frame scale.
pub(crate) fn avatar_frame_scale(
    mode: crate::management::ScaleMode,
    multiplier: f32,
    framed_height_m: f32,
) -> f32 {
    use crate::management::ScaleMode;
    match mode {
        ScaleMode::FitToHeight => multiplier,
        ScaleMode::ModelScale if framed_height_m.is_finite() && framed_height_m > 0.0 => {
            (multiplier * (framed_height_m * (WORLD_PIXELS_PER_UNIT / HEIGHT as f32)))
                .clamp(1.0 / WIDTH as f32, 8192.0 / HEIGHT as f32)
        }
        ScaleMode::ModelScale => multiplier,
    }
}

#[cfg(test)]
#[test]
fn character_scaling_uses_one_pixel_density_for_imported_model_dimensions() {
    use crate::management::ScaleMode::{FitToHeight, ModelScale};

    let projected_height = |mode, multiplier, model_height| {
        let framed_height = model_height * 1.65;
        let frame = avatar_frame_scale(mode, multiplier, framed_height);
        HEIGHT as f32 * frame / framed_height * model_height
    };
    let fit_short = projected_height(FitToHeight, 1.0, 1.2);
    let fit_tall = projected_height(FitToHeight, 1.0, 1.8);
    assert!((fit_short - fit_tall).abs() < 0.001);
    let model_short = projected_height(ModelScale, 1.5, 1.2);
    let model_tall = projected_height(ModelScale, 1.5, 1.8);
    assert!((model_short - 1.2 * 1.5 * WORLD_PIXELS_PER_UNIT).abs() < 0.001);
    assert!((model_tall / model_short - 1.5).abs() < 0.001);
    assert_eq!(avatar_frame_scale(ModelScale, 1.25, f32::NAN), 1.25);
    assert!(avatar_frame_scale(ModelScale, 2.0, 1000.0) * HEIGHT as f32 <= 8192.0);
}

pub(crate) fn valid_fov(value: Option<f32>) -> Option<f32> {
    value
        .filter(|degrees| degrees.is_finite())
        .map(|degrees| degrees.clamp(1.0, 179.0))
}

fn desktop_perspective(extent: (u32, u32)) -> PerspectiveProjection {
    let world_h = extent.1.max(1) as f32 / WORLD_PIXELS_PER_UNIT;
    let world_w = extent.0.max(1) as f32 / WORLD_PIXELS_PER_UNIT;
    // Match orthographic pixel spacing at the desktop plane (Z = 0).
    PerspectiveProjection {
        fov: 2.0 * (world_h * 0.5 / WORLD_CAMERA_Z).atan(),
        aspect_ratio: world_w / world_h,
        near: 0.05,
        far: 100.0,
        ..Default::default()
    }
}

#[derive(Component)]
pub(crate) struct WorldActorRoot;

/// Native models without a humanoid anchor remain visible as static models.
#[derive(Component)]
struct StaticWorldActor;

#[derive(Component)]
pub(crate) struct ActorLook(pub(crate) crate::app::animation::look::Look);

/// Component wrapper: Playback itself is a unique Bevy resource in isolated renderers.
#[derive(Component)]
pub(crate) struct ActorPlayback(pub(crate) crate::app::animation::Playback);

impl std::ops::Deref for ActorPlayback {
    type Target = crate::app::animation::Playback;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for ActorPlayback {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

pub(crate) struct WorldActorHandle {
    pub(crate) root: Entity,
    pub(crate) model_center: Vec3,
    pub(crate) model_extent: Vec3,
    pub(crate) vertical: f32,
    pub(crate) floor_fraction: f32,
    pub(crate) native: bool,
}

#[derive(Resource)]
struct WorldRenderTarget {
    image: Handle<Image>,
}

#[derive(Resource)]
struct WorldRenderExtent(u32, u32);

#[cfg(target_os = "linux")]
#[derive(Resource, Default)]
struct AttachmentAnchorTrace(Option<bevy::prelude::Vec2>);

#[cfg(target_os = "linux")]
fn draw_attachment_anchor(trace: Res<AttachmentAnchorTrace>, mut gizmos: bevy::prelude::Gizmos) {
    if let Some(anchor) = trace.0 {
        let center = anchor.extend(WORLD_CAMERA_Z - 0.5);
        let radius = 5.0 / WORLD_PIXELS_PER_UNIT;
        let magenta = Color::srgb(1.0, 0.0, 1.0);
        gizmos.line(
            center - Vec3::X * radius,
            center + Vec3::X * radius,
            magenta,
        );
        gizmos.line(
            center - Vec3::Y * radius,
            center + Vec3::Y * radius,
            magenta,
        );
    }
}

/// One shared Bevy app and one orthographic camera for all desktop characters.
pub(crate) struct SharedWorldRenderer {
    pub(crate) app: App,
    pub(crate) gpu_status: crate::management::ActiveGraphicsStatus,
    #[cfg(target_os = "linux")]
    render_scale: f32,
}

fn world_target_size(width: u32, height: u32, scale: f32) -> (u32, u32) {
    let width = width.max(1) as f32;
    let height = height.max(1) as f32;
    let scale = scale.min(MAX_TARGET_DIMENSION as f32 / width.max(height));
    (
        (width * scale).round().max(1.0) as u32,
        (height * scale).round().max(1.0) as u32,
    )
}

impl SharedWorldRenderer {
    pub(crate) fn new(
        output_size: (u32, u32),
        render_scale: f32,
        model_gpu: Option<&str>,
    ) -> Result<Self> {
        let scale = render_scale.clamp(0.5, 1.5);

        let mut app = App::new();
        let (render_creation, gpu_status) = initialize_manual_render_creation(model_gpu)?;
        app.insert_resource(WorldRenderExtent(output_size.0, output_size.1))
            .insert_resource(ClearColor(Color::NONE))
            .insert_resource(crate::app::animation::CalibrateArms)
            .insert_resource(ManualMappingWorkPending::default())
            .add_plugins(
                DefaultPlugins
                    .set(bevy::render::RenderPlugin {
                        render_creation,
                        ..default()
                    })
                    .set(AssetPlugin {
                        file_path: "/".to_owned(),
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
            .add_plugins(VrmPlugin)
            .register_type::<bevy_vrm::spring_bones::SpringBones>()
            .register_type::<bevy_vrm::spring_bones::SpringBoneLogicState>()
            .add_systems(
                Update,
                (
                    apply_manual_mappings,
                    animate_world_actors,
                    prepare_skins,
                    draw_world_debug,
                )
                    .chain(),
            );

        #[cfg(target_os = "linux")]
        {
            attachment::install(&mut app);
            app.init_resource::<AttachmentAnchorTrace>()
                .add_systems(Update, draw_attachment_anchor);
        }

        app.add_systems(
            Startup,
            move |mut commands: Commands,
                  mut images: ResMut<Assets<Image>>,
                  extent: bevy::prelude::Res<WorldRenderExtent>| {
                let layers = bevy::camera::visibility::RenderLayers::default();
                #[cfg(target_os = "linux")]
                let layers = layers.with(hit_mask::DEBUG_LAYER);
                let (target_w, target_h) = world_target_size(extent.0, extent.1, scale);
                let target = images.add(Image::new_target_texture(
                    target_w,
                    target_h,
                    TextureFormat::Rgba8UnormSrgb,
                    None,
                ));
                commands.insert_resource(WorldRenderTarget {
                    image: target.clone(),
                });
                commands.spawn((
                    AvatarCamera,
                    layers,
                    Camera3d::default(),
                    Camera {
                        clear_color: ClearColorConfig::Custom(Color::NONE),
                        ..default()
                    },
                    RenderTarget::Image(target.into()),
                    Projection::Perspective(desktop_perspective((extent.0, extent.1))),
                    Transform::from_translation(Vec3::new(0.0, 0.0, WORLD_CAMERA_Z))
                        .looking_at(Vec3::ZERO, Vec3::Y),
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
        );
        while app.plugins_state() == bevy::app::PluginsState::Adding {
            bevy::tasks::tick_global_task_pools_on_main_thread();
            std::thread::sleep(Duration::from_millis(10));
        }
        app.finish();
        app.cleanup();
        #[cfg(target_os = "linux")]
        attachment::init(&mut app);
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
        Ok(Self {
            app,
            gpu_status,
            #[cfg(target_os = "linux")]
            render_scale: scale,
        })
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn set_attachment_anchor_trace(&mut self, anchor: Option<(f32, f32)>) {
        self.app
            .world_mut()
            .resource_mut::<AttachmentAnchorTrace>()
            .0 = anchor.map(|(x, y)| bevy::prelude::Vec2::new(x, y));
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn set_attachment_panes(
        &mut self,
        panes: Vec<(bevy::prelude::Entity, Option<attachment::ActorPane>)>,
        rectangles: &[[f32; 4]],
    ) -> Result<bool> {
        attachment::update(&mut self.app, panes, rectangles)
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn set_render_extent(&mut self, width: u32, height: u32) {
        use bevy::render::render_resource::Extent3d;

        let world = self.app.world_mut();
        if world
            .get_resource::<WorldRenderExtent>()
            .is_some_and(|extent| (extent.0, extent.1) == (width, height))
        {
            return;
        }
        world.insert_resource(WorldRenderExtent(width, height));
        let image = world
            .get_resource::<WorldRenderTarget>()
            .map(|target| target.image.clone());
        if let Some(handle) = image {
            let (width, height) = world_target_size(width, height, self.render_scale);
            let mut images = world.resource_mut::<Assets<Image>>();
            if let Some(mut image) = images.get_mut(&handle) {
                let size = Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                };
                if image.texture_descriptor.size != size {
                    image.resize(size);
                }
            }
        }
    }

    pub(crate) fn set_projection(
        &mut self,
        mode: crate::management::CameraProjection,
        extent: (u32, u32),
    ) {
        self.set_projection_with_fov(mode, extent, None);
    }

    fn set_projection_with_fov(
        &mut self,
        mode: crate::management::CameraProjection,
        extent: (u32, u32),
        degrees: Option<f32>,
    ) {
        let world_h = extent.1.max(1) as f32 / WORLD_PIXELS_PER_UNIT;
        let world_w = extent.0.max(1) as f32 / WORLD_PIXELS_PER_UNIT;
        let mut cameras = self
            .app
            .world_mut()
            .query_filtered::<&mut Projection, With<AvatarCamera>>();
        for mut projection in cameras.iter_mut(self.app.world_mut()) {
            match mode {
                crate::management::CameraProjection::Orthographic => {
                    if !matches!(&*projection, Projection::Orthographic(current)
                        if current.far == 100.0
                            && matches!(current.scaling_mode, bevy::camera::ScalingMode::Fixed { width, height }
                                if width == world_w && height == world_h))
                    {
                        *projection =
                            Projection::Orthographic(bevy::camera::OrthographicProjection {
                                near: 0.05,
                                far: 100.0,
                                scaling_mode: bevy::camera::ScalingMode::Fixed {
                                    width: world_w,
                                    height: world_h,
                                },
                                ..bevy::camera::OrthographicProjection::default_3d()
                            });
                    }
                }
                crate::management::CameraProjection::Perspective => {
                    let mut next = desktop_perspective(extent);
                    if let Some(fov) = valid_fov(degrees) {
                        next.fov = fov.to_radians();
                    }
                    if !matches!(&*projection, Projection::Perspective(current)
                        if current.fov == next.fov
                            && current.aspect_ratio == next.aspect_ratio
                            && current.near == next.near
                            && current.far == next.far)
                    {
                        *projection = Projection::Perspective(next);
                    }
                }
            }
        }
    }

    pub(crate) fn set_authored_emote_camera(
        &mut self,
        sample: crate::app::emotes::VmdCameraSample,
        settings: crate::management::EmoteCameraSettings,
        extent: (u32, u32),
    ) {
        let scale = settings
            .distance_scale
            .filter(|value| value.is_finite())
            .unwrap_or(1.0);
        let (position, rotation) = emote_camera_pose(sample, scale);
        let perspective = settings.projection.map_or_else(
            || sample.perspective.unwrap_or(true),
            |projection| projection == crate::management::CameraProjection::Perspective,
        );
        let base_fov = sample.effective_fov();
        let half_height = if perspective {
            let fov = settings
                .fov_deg
                .filter(|value| value.is_finite())
                .map_or(base_fov, |value| value.clamp(1.0, 179.0));
            (fov.to_radians() * 0.5).tan()
        } else {
            let view_height = settings
                .view_height
                .filter(|value| value.is_finite())
                .map_or_else(
                    || sample.orthographic_view_height(),
                    |value| value.clamp(0.1, 100.0),
                );
            view_height * 0.5
        };
        self.set_camera_pose(position, rotation, half_height, perspective, extent);
    }

    /// Applies an absolute pose from an active emote's VMD camera track.
    pub(crate) fn set_camera_pose(
        &mut self,
        position: Vec3,
        rotation: Quat,
        half_height: f32,
        perspective: bool,
        extent: (u32, u32),
    ) {
        let aspect = extent.0.max(1) as f32 / extent.1.max(1) as f32;
        let target_tf = Transform::from_translation(position).with_rotation(rotation.normalize());
        let mut cameras = self
            .app
            .world_mut()
            .query_filtered::<(&mut Transform, &mut Projection), With<AvatarCamera>>();
        for (mut transform, mut projection) in cameras.iter_mut(self.app.world_mut()) {
            *transform = target_tf;
            *projection = if !perspective {
                Projection::Orthographic(bevy::camera::OrthographicProjection {
                    near: 0.05,
                    far: 150.0,
                    scaling_mode: bevy::camera::ScalingMode::Fixed {
                        width: 2.0 * half_height * aspect,
                        height: 2.0 * half_height,
                    },
                    ..bevy::camera::OrthographicProjection::default_3d()
                })
            } else {
                Projection::Perspective(PerspectiveProjection {
                    fov: 2.0 * half_height.atan(),
                    aspect_ratio: aspect,
                    near: 0.05,
                    far: 150.0,
                    ..Default::default()
                })
            };
        }
    }

    pub(crate) fn reset_camera_pose(
        &mut self,
        mode: crate::management::CameraProjection,
        extent: (u32, u32),
        degrees: Option<f32>,
    ) {
        let world = self.app.world_mut();
        let neutral = Transform::from_xyz(0.0, 0.0, WORLD_CAMERA_Z);
        let mut cameras = world.query_filtered::<&mut Transform, With<AvatarCamera>>();
        for mut transform in cameras.iter_mut(world) {
            if *transform != neutral {
                *transform = neutral;
            }
        }
        self.set_projection_with_fov(mode, extent, degrees);
    }

    pub(crate) fn source_view(&self) -> Option<bevy::render::render_resource::TextureView> {
        let handle = &self.app.world().get_resource::<WorldRenderTarget>()?.image;
        self.app
            .sub_app(bevy::render::RenderApp)
            .world()
            .resource::<bevy::render::render_asset::RenderAssets<bevy::render::texture::GpuImage>>()
            .get(handle)
            .map(|image| image.texture_view.clone())
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn diagnostics_target(&self) -> Option<Handle<Image>> {
        Some(
            self.app
                .world()
                .get_resource::<WorldRenderTarget>()?
                .image
                .clone(),
        )
    }

    pub(crate) fn spawn_actor(
        &mut self,
        model: Model,
        clip: Option<crate::app::animation::Clip>,
        foot_ik: bool,
        lighting: crate::management::LightingTechnology,
        mapping_overrides: &BTreeMap<String, Option<String>>,
    ) -> Result<WorldActorHandle> {
        let (vertical, floor_fraction) = framing_metrics(&model);
        let native = model
            .path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("vca") || e.eq_ignore_ascii_case("pmx"));
        let playback = crate::app::animation::Playback::new(clip, foot_ik);
        let mut look = crate::app::animation::look::Look::default();
        look.rest_forward = if native { Vec3::Z } else { Vec3::NEG_Z };
        let mappings = ManualBoneMappings::from_overrides(mapping_overrides);
        let has_mappings = !mappings.bindings.is_empty();
        let root = self
            .app
            .world_mut()
            .spawn((
                WorldActorRoot,
                Transform::default(),
                bevy::prelude::Visibility::Hidden,
                ActorPlayback(playback),
                ActorLook(look),
                mappings,
            ))
            .id();
        if has_mappings
            && let Some(mut pending) = self
                .app
                .world_mut()
                .get_resource_mut::<ManualMappingWorkPending>()
        {
            pending.0 = true;
        }

        if native {
            let cached = native_model::load_prepared(&model.path)?;
            let has_hips = cached
                .humanoid
                .iter()
                .any(|(_, bone)| *bone == serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName::Hips);
            native_cache::spawn_cached_under(self.app.world_mut(), cached, lighting, Some(root))?;
            if !has_hips {
                self.app
                    .world_mut()
                    .entity_mut(root)
                    .insert(StaticWorldActor);
            }
        } else {
            let path_str = model
                .path
                .to_str()
                .context("model path is not UTF-8")?
                .trim_start_matches('/')
                .to_owned();
            let handle = self
                .app
                .world()
                .resource::<AssetServer>()
                .load_builder()
                .with_settings(|settings: &mut bevy::gltf::GltfLoaderSettings| {
                    settings.load_meshes = bevy::asset::RenderAssetUsages::MAIN_WORLD;
                })
                .load(path_str);
            self.app.world_mut().spawn((
                VrmInstance(handle),
                Transform::from_rotation(Quat::from_rotation_y(std::f32::consts::PI)),
                bevy::prelude::ChildOf(root),
            ));
        }

        Ok(WorldActorHandle {
            root,
            model_center: model.center,
            model_extent: model.extent,
            vertical,
            floor_fraction,
            native,
        })
    }

    pub(crate) fn set_actor_look_at(
        &mut self,
        handle: &WorldActorHandle,
        point: Option<[f32; 2]>,
        world_center: (f32, f32),
        world_scale: f32,
    ) {
        let world = self.app.world_mut();
        let mut head = None;
        let mut stack = vec![handle.root];
        while let Some(e) = stack.pop() {
            if world
                .get::<serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName>(e)
                .is_some_and(|b| *b == serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName::Head)
            {
                head = Some(e);
                break;
            }
            if let Some(children) = world.get::<bevy::prelude::Children>(e) {
                stack.extend(children.iter());
            }
        }
        let depth = head.map_or(0.65 * world_scale, |e| {
            crate::app::animation::position(world, e).z + 0.65 * world_scale
        });
        let target = point.map(|p| {
            Vec3::new(
                world_center.0
                    + p[0] * handle.vertical * world_scale * WIDTH as f32 / HEIGHT as f32 * 0.5,
                world_center.1 - p[1] * handle.vertical * world_scale * 0.5,
                depth,
            )
        });
        if let Some(mut look) = world.get_mut::<ActorLook>(handle.root) {
            look.0.target = target;
        }
    }

    pub(crate) fn despawn_actor(&mut self, handle: WorldActorHandle) {
        self.app.world_mut().despawn(handle.root);
    }

    pub(crate) fn set_actor_lighting(
        &mut self,
        handle: &WorldActorHandle,
        lighting: crate::management::LightingTechnology,
    ) -> bool {
        if !handle.native {
            return false;
        }
        native_model::set_lighting_under(self.app.world_mut(), lighting, Some(handle.root));
        true
    }

    pub(crate) fn set_scene_lighting(
        &mut self,
        settings: &crate::management::LightingSettings,
        backdrop: Option<BackdropSample>,
    ) {
        let world = self.app.world_mut();
        let mut sun_query =
            world.query_filtered::<(&mut DirectionalLight, &mut Transform), With<MtoonSun>>();
        for (mut light, mut transform) in sun_query.iter_mut(world) {
            light.illuminance = settings.sun_intensity.clamp(0.0, 100_000.0);
            light.color = Color::srgb(
                settings.sun_color[0].clamp(0.0, 1.0),
                settings.sun_color[1].clamp(0.0, 1.0),
                settings.sun_color[2].clamp(0.0, 1.0),
            );
            *transform = Transform::from_rotation(Quat::from_euler(
                EulerRot::XYZ,
                settings.sun_pitch.clamp(-1.55, 1.55),
                settings.sun_yaw,
                0.0,
            ));
        }

        let backdrop_active = settings.backdrop.enabled
            && settings.backdrop.source != crate::management::BackdropSource::Off
            && backdrop.is_some();
        let (amb_color, amb_brightness) = if let (true, Some(sample)) = (backdrop_active, backdrop)
        {
            let s = settings.backdrop.strength.clamp(0.0, 1.0);
            let r = 1.0 * (1.0 - s) + sample.color[0].clamp(0.0, 1.0) * s;
            let g = 1.0 * (1.0 - s) + sample.color[1].clamp(0.0, 1.0) * s;
            let b = 1.0 * (1.0 - s) + sample.color[2].clamp(0.0, 1.0) * s;
            let base = settings.ambient_strength.clamp(0.0, 2.0) * 800.0;
            let boost = sample.luminance.clamp(0.0, 1.0) * s * 600.0;
            (Color::srgb(r, g, b), base + boost)
        } else {
            (
                Color::WHITE,
                settings.ambient_strength.clamp(0.0, 2.0) * 800.0,
            )
        };
        world.insert_resource(GlobalAmbientLight {
            color: amb_color,
            brightness: amb_brightness,
            ..default()
        });
    }
}

const MAX_FOREIGN_COLLIDERS_PER_ACTOR: usize = 64;

fn animate_world_actors(world: &mut bevy::prelude::World) {
    let roots: Vec<Entity> = world
        .query_filtered::<Entity, With<WorldActorRoot>>()
        .iter(world)
        .collect();
    // A6.1: snapshot sibling actors' kinematic capsules for secondary-only foreign contacts.
    let mut actor_colliders = Vec::with_capacity(roots.len());
    if roots.len() > 1 {
        for &root in &roots {
            let capsules = world
                .get::<ActorPlayback>(root)
                .map(|p| p.extract_kinematic_colliders(world, root.to_bits()))
                .unwrap_or_default();
            actor_colliders.push((root, capsules));
        }
    }
    for root in roots {
        let static_model = world.get::<StaticWorldActor>(root).is_some();
        let root_pos = world
            .get::<Transform>(root)
            .map_or(Vec3::ZERO, |t| t.translation);
        let Some(mut playback) = world.entity_mut(root).take::<ActorPlayback>() else {
            continue;
        };
        if actor_colliders.len() > 1 {
            let mut candidates = Vec::new();
            for (other, capsules) in &actor_colliders {
                if *other != root {
                    candidates.extend_from_slice(capsules);
                }
            }
            if candidates.len() > MAX_FOREIGN_COLLIDERS_PER_ACTOR {
                candidates.sort_by(|a, b| {
                    let da = a.start.lerp(a.end, 0.5).distance_squared(root_pos);
                    let db = b.start.lerp(b.end, 0.5).distance_squared(root_pos);
                    da.total_cmp(&db)
                });
                candidates.truncate(MAX_FOREIGN_COLLIDERS_PER_ACTOR);
            }
            playback.foreign_colliders = candidates;
        } else {
            playback.foreign_colliders.clear();
        }
        let mut look = world.entity_mut(root).take::<ActorLook>();
        if let Some(look) = look.as_mut() {
            crate::app::animation::animate_character(world, &mut playback, &mut look.0, Some(root));
        } else {
            crate::app::animation::animate_playback(world, &mut playback, Some(root));
        }
        crate::app::animation::collect_playback_debug(world, &mut playback);
        if let Some(mut visibility) = world.get_mut::<bevy::prelude::Visibility>(root) {
            *visibility = if static_model || playback.rig_ready() {
                bevy::prelude::Visibility::Visible
            } else {
                bevy::prelude::Visibility::Hidden
            };
        }
        if let Ok(mut entity) = world.get_entity_mut(root) {
            entity.insert(playback);
            if let Some(look) = look {
                entity.insert(look);
            }
        }
    }
}

fn draw_world_debug(
    actors: Query<(&ActorPlayback, Option<&ActorLook>), With<WorldActorRoot>>,
    mut gizmos: bevy::prelude::Gizmos,
) {
    for (playback, look) in &actors {
        crate::app::animation::draw_playback_debug(playback, &mut gizmos);
        if let Some(look) = look {
            crate::app::animation::look::draw_look_debug(&look.0, &mut gizmos);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::prelude::{ChildOf, Visibility, World};
    use serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName as Bone;

    #[test]
    fn shared_actors_keep_independent_playback_and_bind_both_rigs() {
        let mut world = World::new();
        let mut roots = Vec::new();
        for x in [-2.0, 2.0] {
            let root = world
                .spawn((
                    WorldActorRoot,
                    Transform::from_xyz(x, -3.0, 0.0),
                    Visibility::Hidden,
                    ActorPlayback(crate::app::animation::Playback::new(
                        Some(crate::app::animation::Clip::bundled_idle().unwrap()),
                        false,
                    )),
                ))
                .id();
            let hips = world
                .spawn((
                    Bone::Hips,
                    Transform::from_xyz(0.0, 1.0, 0.0),
                    ChildOf(root),
                ))
                .id();
            world.spawn((
                Bone::LeftFoot,
                Transform::from_xyz(-0.1, -1.0, 0.0),
                ChildOf(hips),
            ));
            world.spawn((
                Bone::RightFoot,
                Transform::from_xyz(0.1, -1.0, 0.0),
                ChildOf(hips),
            ));
            roots.push(root);
        }
        world.get_mut::<ActorPlayback>(roots[0]).unwrap().seconds = 1.0;
        world.get_mut::<ActorPlayback>(roots[1]).unwrap().seconds = 2.0;
        animate_world_actors(&mut world);
        for (index, root) in roots.into_iter().enumerate() {
            let playback = world.get::<ActorPlayback>(root).unwrap();
            assert!(playback.rig_ready());
            assert_eq!(playback.seconds, (index + 1) as f32);
            assert_eq!(*world.get::<Visibility>(root).unwrap(), Visibility::Visible);
        }
    }

    #[test]
    fn native_model_without_hips_remains_visible() {
        let mut world = World::new();
        let root = world
            .spawn((
                WorldActorRoot,
                StaticWorldActor,
                Visibility::Hidden,
                ActorPlayback(crate::app::animation::Playback::new(None, false)),
            ))
            .id();
        animate_world_actors(&mut world);
        assert_eq!(*world.get::<Visibility>(root).unwrap(), Visibility::Visible);
    }

    #[test]
    fn shared_actors_cap_foreign_colliders_and_preserve_primary_pose() {
        let make_world = |actor_x_positions: &[f32]| {
            let mut world = World::new();
            let mut roots = Vec::new();
            let mut hips_entities = Vec::new();
            for &x in actor_x_positions {
                let root = world
                    .spawn((
                        WorldActorRoot,
                        Transform::from_xyz(x, 0.0, 0.0),
                        Visibility::Hidden,
                        ActorPlayback(crate::app::animation::Playback::new(
                            Some(crate::app::animation::Clip::bundled_idle().unwrap()),
                            false,
                        )),
                    ))
                    .id();
                let hips = world
                    .spawn((
                        Bone::Hips,
                        Transform::from_xyz(0.0, 1.0, 0.0),
                        ChildOf(root),
                    ))
                    .id();
                world.spawn((
                    Bone::LeftFoot,
                    Transform::from_xyz(-0.1, -1.0, 0.0),
                    ChildOf(hips),
                ));
                world.spawn((
                    Bone::RightFoot,
                    Transform::from_xyz(0.1, -1.0, 0.0),
                    ChildOf(hips),
                ));
                roots.push(root);
                hips_entities.push(hips);
            }
            (world, roots, hips_entities)
        };

        let (mut solo_world, solo_roots, solo_hips) = make_world(&[0.0]);
        animate_world_actors(&mut solo_world);
        assert_eq!(
            solo_world
                .get::<ActorPlayback>(solo_roots[0])
                .unwrap()
                .foreign_contact_count,
            0
        );
        let solo_hips_tf = *solo_world.get::<Transform>(solo_hips[0]).unwrap();

        let (mut duo_world, duo_roots, duo_hips) = make_world(&[0.0, 0.05]);
        animate_world_actors(&mut duo_world);
        let duo_hips_tf = *duo_world.get::<Transform>(duo_hips[0]).unwrap();
        assert_eq!(duo_hips_tf, solo_hips_tf);
        assert!(
            duo_world
                .get::<ActorPlayback>(duo_roots[0])
                .unwrap()
                .foreign_colliders
                .is_empty()
        );
    }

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

#[cfg(test)]
mod facial_render_probe {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires a GPU and CODEX_VISUAL_MODEL pointing to the native Marche model"]
    fn slow_managed_walk_plants_native_feet_at_both_renderer_scales() {
        use crate::app::animation::{Playback, Travel, animate_playback};
        use std::sync::Arc;

        let model_path = std::env::var("CODEX_VISUAL_MODEL").unwrap();
        let mut renderer = SharedWorldRenderer::new((960, 600), 1.0, None).unwrap();
        let mut individual_period = 0.0;
        for shared in [false, true] {
            let model = native_model::inspect(std::path::Path::new(&model_path)).unwrap();
            let actor = renderer
                .spawn_actor(
                    model,
                    None,
                    true,
                    crate::management::LightingTechnology::Auto,
                    &BTreeMap::new(),
                )
                .unwrap();
            let world = renderer.app.world_mut();
            let root = actor.root;
            let scope = shared.then_some(root);
            let ppm = 560.0 * 1.5 / actor.vertical;
            let scene_scale = if shared {
                ppm / WORLD_PIXELS_PER_UNIT
            } else {
                1.0
            };
            world.get_mut::<Transform>(root).unwrap().scale = Vec3::splat(scene_scale);
            let dt = 1.0 / 30.0;
            let speed = 50.0 / ppm;
            let mut playback = Playback::new(None, true);
            playback.managed_idle = Some((
                Arc::new(crate::app::animation::Clip::from_sampled_tracks(
                    1.0,
                    vec![0.0, 1.0],
                    vec![],
                )),
                0.0,
            ));
            playback.managed_walk = Some(Arc::new(Playback::bundled_walk()));
            playback.plant_pixels_per_meter = ppm / scene_scale;
            animate_playback(world, &mut playback, scope);
            assert_eq!(playback.stance_detected(), Some(true));
            let period = playback.walk_period(speed);
            if !shared {
                individual_period = period;
                assert!(
                    period > playback.walk_duration() * 5.0,
                    "Marche's cadence must match the configured slow desktop travel"
                );
            } else {
                assert!(
                    (period - individual_period).abs() < 0.001,
                    "render scale must not change the calibrated walking cadence"
                );
            }
            for direction in [-1.0, 1.0] {
                playback.clear_foot_plants();
                let before = playback.plant_report()[1].0;
                for frame in 0..(period * 2.0 / dt).ceil() as usize {
                    let t = frame as f32 * dt;
                    let x = direction * t * speed;
                    if shared {
                        world.get_mut::<Transform>(root).unwrap().translation.x = x * scene_scale;
                    }
                    playback.seconds += dt;
                    playback.travel = Some(Travel {
                        x: if shared { 0.0 } else { x },
                        yaw: direction * std::f32::consts::FRAC_PI_2,
                        blend: 1.0,
                        cycle: (t / period).fract(),
                        direction,
                        plant: true,
                        ..Default::default()
                    });
                    animate_playback(world, &mut playback, scope);
                }
                let (contacts, rms) = playback.plant_report()[1];
                assert!(
                    contacts - before >= 30,
                    "shared={shared} direction={direction}: too few planted samples"
                );
                assert!(
                    rms < 0.5,
                    "shared={shared} direction={direction}: {rms:.3}px foot drift"
                );
                eprintln!(
                    "shared={shared} direction={direction}: {period:.3}s cycle, {} planted samples, {rms:.4}px RMS",
                    contacts - before
                );
            }
            renderer.despawn_actor(actor);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires a GPU, CODEX_VISUAL_MODEL, and CODEX_REAL_DANCE"]
    fn dance_root_matches_authored_displacement_in_rendered_pose() {
        use crate::app::{
            animation::{Playback, Travel, position},
            clip::PoseValue,
        };
        use bevy::prelude::GlobalTransform;
        use serde_vrm::vrm1::vrmc_vrm::humanoid::HumanBoneName as Bone;
        use std::sync::Arc;

        let model_path = std::env::var("CODEX_VISUAL_MODEL").unwrap();
        let model = native_model::inspect(std::path::Path::new(&model_path)).unwrap();
        let dance_path = std::env::var("CODEX_REAL_DANCE").unwrap();
        let store = crate::app::preferences::Store::user().unwrap();
        let clip = Arc::new(
            crate::app::content::providers::motion_asset(std::path::Path::new(&dance_path), &store)
                .unwrap(),
        );
        let authored = |time| {
            clip.tracks
                .iter()
                .find_map(|track| match track.sample(time) {
                    PoseValue::Hips(value) => Some((value - clip.rest_hips) / clip.hips_height),
                    _ => None,
                })
                .unwrap()
        };
        assert!((authored(1.0).x - authored(2.0).x).abs() > 0.001);
        let shared = std::env::var_os("CODEX_VERIFY_SHARED_WORLD").is_some();
        let scale =
            std::env::var("CODEX_AVATAR_SCALE").map_or(1.0, |value| value.parse::<f32>().unwrap());
        let mut individual_renderer;
        let mut shared_renderer;
        let (app, actor) = if shared {
            shared_renderer = SharedWorldRenderer::new((1000, 600), 1.0, None).unwrap();
            let actor = shared_renderer
                .spawn_actor(
                    model,
                    None,
                    false,
                    crate::management::LightingTechnology::Auto,
                    &BTreeMap::new(),
                )
                .unwrap();
            let transform = Transform::from_xyz(-0.2, -0.8, 0.0).with_scale(Vec3::splat(scale));
            shared_renderer
                .app
                .world_mut()
                .entity_mut(actor.root)
                .insert(transform);
            (&mut shared_renderer.app, Some(actor.root))
        } else {
            individual_renderer = Renderer::with_reference(model, None, false, None).unwrap();
            individual_renderer
                .resize_target((1480.0 * scale) as u32, (560.0 * scale) as u32)
                .unwrap();
            (&mut individual_renderer.app, None)
        };
        // A zero-offset sample binds the real rig without advancing locomotion.
        let anchor = Arc::new(crate::app::animation::Clip::from_sampled_tracks(
            1.0,
            vec![0.0, 1.0],
            vec![],
        ));
        let set_dance = |app: &mut App, clip, time, lock_x| {
            let world = app.world_mut();
            let mut scoped;
            let mut unscoped;
            let playback: &mut Playback = if let Some(actor) = actor {
                scoped = world.get_mut::<ActorPlayback>(actor).unwrap();
                &mut scoped
            } else {
                unscoped = world.resource_mut::<Playback>();
                &mut unscoped
            };
            playback.dancing = true;
            playback.dance_locks = [lock_x, false, false];
            playback.travel = Some(Travel {
                yaw: 0.8,
                ..Default::default()
            });
            playback.managed_idle = Some((clip, time));
            playback.seconds += 1.0 / 30.0;
        };
        set_dance(app, anchor, 0.0, false);
        let started = std::time::Instant::now();
        let hips = loop {
            app.update();
            let world = app.world_mut();
            let hips = world
                .query::<(Entity, &Bone)>()
                .iter(world)
                .find_map(|(entity, bone)| (*bone == Bone::Hips).then_some(entity));
            let ready = if let Some(actor) = actor {
                world.get::<ActorPlayback>(actor).unwrap().rig_ready()
            } else {
                world.resource::<Playback>().rig_ready()
            };
            if ready {
                break hips.unwrap();
            }
            assert!(started.elapsed().as_secs() < 30, "Marche rig did not load");
        };
        let rest = position(app.world(), hips);
        let height = (rest.y - actor.map_or(0.0, |root| position(app.world(), root).y))
            .abs()
            .max(0.1);
        for (time, lock_x) in [
            (1.0, false),
            (1.6, false),
            (2.0, false),
            (2.0, false),
            (1.0, false),
            (1.6, true),
        ] {
            set_dance(app, Arc::clone(&clip), time, lock_x);
            app.update();
            let actual = position(app.world(), hips);
            let mut expected = rest + height * authored(time);
            if lock_x {
                expected.x = rest.x;
            }
            assert!(
                actual.distance(expected) < 0.001,
                "shared={shared} scale={scale} time={time} lock_x={lock_x}: {actual:?} vs {expected:?}"
            );
            let world = app.world_mut();
            let (camera, transform) = world
                .query_filtered::<(&Camera, &GlobalTransform), With<AvatarCamera>>()
                .single(world)
                .unwrap();
            let actual_px = camera.world_to_viewport(transform, actual).unwrap();
            let expected_px = camera.world_to_viewport(transform, expected).unwrap();
            assert!(
                actual_px.distance(expected_px) < 0.5,
                "projected hips at {actual_px:?}, expected {expected_px:?}"
            );
            eprintln!(
                "shared={shared} scale={scale} time={time} lock_x={lock_x}: root={actual:?}, pixel={actual_px:?}"
            );
        }
        // Let the render app finish compiling the real model's pipelines before
        // tearing down the device.
        let started = std::time::Instant::now();
        loop {
            app.update();
            let render = app.sub_app(bevy::render::RenderApp).world();
            if render
                .resource::<PipelineCache>()
                .waiting_pipelines()
                .next()
                .is_none()
            {
                render
                    .resource::<bevy::render::renderer::RenderDevice>()
                    .poll(wgpu::PollType::wait_indefinitely())
                    .unwrap();
                break;
            }
            assert!(
                started.elapsed().as_secs() < 30,
                "render pipelines did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn mouth_clip(weight: f32) -> crate::app::animation::Clip {
        let mut clip =
            crate::app::animation::Clip::from_sampled_tracks(1.0, vec![0.0, 1.0], vec![]);
        clip.set_morph_tracks(
            vec![0.0, 1.0],
            vec![crate::app::clip::SampledMorphTrack {
                name: "あ".into(),
                weights: vec![weight, weight],
            }],
        )
        .unwrap();
        clip
    }

    fn capture(renderer: &mut Renderer, time: f32) -> image::RgbaImage {
        renderer.request_capture();
        let started = std::time::Instant::now();
        loop {
            renderer.update(time).unwrap();
            if let Some(image) = renderer.take_capture() {
                return image.unwrap();
            }
            assert!(
                started.elapsed() < std::time::Duration::from_secs(120),
                "offscreen capture timed out"
            );
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
    }

    #[test]
    #[ignore = "requires a GPU and CODEX_VISUAL_MODEL pointing to a native model with an あ morph"]
    fn captures_a_real_model_with_a_driven_mouth_morph() {
        let path = std::env::var("CODEX_VISUAL_MODEL").expect("set CODEX_VISUAL_MODEL");
        let path = std::path::Path::new(&path);
        let model = if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("vrm"))
        {
            crate::app::model::inspect(path).unwrap()
        } else {
            native_model::inspect(path).unwrap()
        };
        let mut renderer =
            Renderer::with_reference(model, Some(mouth_clip(0.0)), false, None).unwrap();
        let neutral = capture(&mut renderer, 0.0);
        renderer
            .app
            .world_mut()
            .resource_mut::<crate::app::animation::Playback>()
            .managed_idle = Some((std::sync::Arc::new(mouth_clip(1.0)), 0.0));
        let open = capture(&mut renderer, 0.1);
        neutral.save("/tmp/codex-marche-face-neutral.png").unwrap();
        open.save("/tmp/codex-marche-face-open.png").unwrap();
        let changed = neutral
            .pixels()
            .zip(open.pixels())
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            changed > 10,
            "expected a visible mouth change, got {changed} pixels"
        );
    }

    #[test]
    #[ignore = "requires a GPU, CODEX_VISUAL_MODEL, CODEX_REAL_DANCE, and CODEX_RIG_SETTINGS"]
    fn captures_real_dance_with_existing_physics_groups() {
        let model = native_model::inspect(std::path::Path::new(
            &std::env::var("CODEX_VISUAL_MODEL").unwrap(),
        ))
        .unwrap();
        let settings: crate::management::RigSettings = serde_json::from_slice(
            &std::fs::read(std::env::var("CODEX_RIG_SETTINGS").unwrap()).unwrap(),
        )
        .unwrap();
        let store = crate::app::preferences::Store::user().unwrap();
        let dance_path = std::path::PathBuf::from(std::env::var("CODEX_REAL_DANCE").unwrap());
        let dance = std::sync::Arc::new(
            crate::app::content::providers::motion_asset(&dance_path, &store).unwrap(),
        );
        let facial_path = dance_path.with_file_name(format!(
            "FACIAL_{}",
            dance_path.file_name().unwrap().to_string_lossy()
        ));
        let facial = std::sync::Arc::new(
            crate::app::content::providers::motion_asset(&facial_path, &store).unwrap(),
        );
        let mut renderer = Renderer::with_reference(model, None, false, None).unwrap();
        let springs = settings.spring_groups.clone();
        let grouping = settings.bone_grouping.clone();
        {
            let mut playback = renderer
                .app
                .world_mut()
                .resource_mut::<crate::app::animation::Playback>();
            playback.managed_idle = Some((dance, 44.7));
            playback.facial_overlay = Some((facial, 44.7));
            playback.dancing = true;
        }
        let baseline = capture(&mut renderer, 0.1);
        baseline
            .save("/tmp/codex-marche-dance-baseline.png")
            .unwrap();
        {
            let mut playback = renderer
                .app
                .world_mut()
                .resource_mut::<crate::app::animation::Playback>();
            playback.spring_groups = springs;
            playback.bone_grouping = grouping.clone().map(|mut group| {
                group.collisions.clear();
                group
            });
        }
        for frame in 0..120 {
            renderer.update(0.1 + frame as f32 / 60.0).unwrap();
        }
        let no_collisions = capture(&mut renderer, 2.1);
        no_collisions
            .save("/tmp/codex-marche-dance-no-collision.png")
            .unwrap();
        renderer
            .app
            .world_mut()
            .resource_mut::<crate::app::animation::Playback>()
            .bone_grouping = grouping;
        for frame in 0..120 {
            renderer.update(2.1 + frame as f32 / 60.0).unwrap();
        }
        let image = capture(&mut renderer, 4.1);
        image.save("/tmp/codex-marche-dance-physics.png").unwrap();
        let world = renderer.app.world_mut();
        let mut query = world.query::<(&crate::app::animation::ModelNodeIndex, &Transform)>();
        let transforms: Vec<_> = query.iter(world).collect();
        assert!(transforms.len() > 100);
        assert!(
            transforms
                .iter()
                .all(|(_, transform)| transform.translation.is_finite()
                    && transform.rotation.is_finite())
        );
    }
}
