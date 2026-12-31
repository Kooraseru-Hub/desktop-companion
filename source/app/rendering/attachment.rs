//! Shared World desktop panes, evaluated before character fragments write color or depth.

use anyhow::{Result, ensure};
use bevy::{
    asset::{AssetEventSystems, AssetId, RenderAssetUsages, asset_changed::AssetChanged},
    ecs::hierarchy::Children,
    mesh::{MeshTag, MeshVertexBufferLayoutRef},
    pbr::{
        ExtendedMaterial, Material, MaterialExtension, MaterialExtensionKey,
        MaterialExtensionPipeline, MaterialExtractionSystems, MaterialPlugin, MeshMaterial3d,
        RenderMaterialInstance, RenderMaterialInstances, late_sweep_material_instances,
    },
    prelude::*,
    render::{
        Extract, ExtractSchedule, RenderApp,
        render_resource::{AsBindGroup, RenderPipelineDescriptor, SpecializedMeshPipelineError},
        renderer::RenderDevice,
        storage::ShaderBuffer,
    },
    shader::{Shader, Source},
};
use bevy_shader_mtoon::{MtoonMaterial, OutlineMaterial};
use std::{collections::HashMap, hash::Hash};

#[derive(Asset, AsBindGroup, TypePath, Clone)]
struct PaneMaterial {
    #[storage(97, read_only)]
    panes: Handle<ShaderBuffer>,
}

impl MaterialExtension for PaneMaterial {
    // Shared World uses a forward camera without a depth prepass. Its desktop pane
    // coordinates apply to this view and to its matching pointer capture view.
    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        _: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        if let Some(fragment) = &mut descriptor.fragment {
            fragment.shader_defs.push("DESKTOP_ATTACHMENT".into());
        }
        Ok(())
    }
}

type Clipped<M> = ExtendedMaterial<M, PaneMaterial>;

pub(crate) struct ActorPane {
    pub(crate) pane: [f32; 4],
    pub(crate) higher_count: usize,
    pub(crate) depth: f32,
}

#[derive(Resource)]
struct PaneBuffer {
    handle: Handle<ShaderBuffer>,
    _shader: Handle<Shader>,
    slots: Vec<Option<Entity>>,
    data: Vec<[f32; 4]>,
    limit: usize,
}

#[derive(Resource)]
struct ClippedMaterials<M: Material>(HashMap<AssetId<M>, Handle<Clipped<M>>>);

impl<M: Material> Default for ClippedMaterials<M> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

pub(super) fn install(app: &mut App) {
    app.add_systems(
        PostUpdate,
        (tag_descendant_meshes, patch_shaders).before(AssetEventSystems),
    );
    install_material::<StandardMaterial>(app);
    install_material::<MtoonMaterial>(app);
    install_material::<OutlineMaterial>(app);
}

fn install_material<M>(app: &mut App)
where
    M: Material + Clone,
    <Clipped<M> as AsBindGroup>::Data: PartialEq + Eq + Hash + Clone,
{
    app.init_resource::<ClippedMaterials<M>>()
        .add_plugins(MaterialPlugin::<Clipped<M>>::default())
        .add_systems(
            PostUpdate,
            sync_clipped_materials::<M>
                .after(tag_descendant_meshes)
                .before(AssetEventSystems),
        );
    app.sub_app_mut(RenderApp).add_systems(
        ExtractSchedule,
        select_clipped_material::<M>
            .after(MaterialExtractionSystems)
            .before(late_sweep_material_instances),
    );
}

pub(super) fn init(app: &mut App) {
    let limits = app
        .sub_app(RenderApp)
        .world()
        .resource::<RenderDevice>()
        .limits();
    let limit = limits
        .max_buffer_size
        .min(limits.max_storage_buffer_binding_size);
    let shader = app
        .world_mut()
        .resource_mut::<Assets<Shader>>()
        .add(Shader::from_wesl(
            include_str!("attachment.wesl"),
            "embedded://desktop_companion/attachment.wesl",
        ));
    let data = vec![[0.0; 4]; 2];
    let handle = app
        .world_mut()
        .resource_mut::<Assets<ShaderBuffer>>()
        .add(ShaderBuffer::new(
            data.clone(),
            RenderAssetUsages::default(),
        ));
    app.insert_resource(PaneBuffer {
        handle,
        _shader: shader,
        slots: vec![None],
        data,
        limit: (limit / 16) as usize,
    });
}

pub(super) fn update(
    app: &mut App,
    panes: Vec<(Entity, Option<ActorPane>)>,
    rectangles: &[[f32; 4]],
) -> Result<bool> {
    app.world_mut().resource_scope(|world, mut buffer: Mut<PaneBuffer>| {
        let mut slots = buffer.slots.clone();
        for slot in slots.iter_mut().skip(1) {
            if slot.is_some_and(|root| !panes.iter().any(|(entity, _)| *entity == root)) {
                *slot = None;
            }
        }
        for (root, _) in &panes {
            if slots.contains(&Some(*root)) {
                continue;
            }
            if let Some(slot) = slots.iter_mut().skip(1).find(|slot| slot.is_none()) {
                *slot = Some(*root);
            } else {
                slots.push(Some(*root));
            }
        }
        slots.truncate(slots.iter().rposition(Option::is_some).unwrap_or(0) + 1);

        let start = slots.len() * 2;
        let higher_count = panes.iter().filter_map(|(_, pane)| pane.as_ref())
            .map(|pane| pane.higher_count).max().unwrap_or(0);
        let mut data = vec![[0.0; 4]; start];
        let used_rectangles = rectangles.get(..higher_count)
            .ok_or_else(|| anyhow::anyhow!("actor pane refers to unavailable desktop rectangles"))?;
        data.extend_from_slice(used_rectangles);
        for (root, pane) in panes {
            let Some(pane) = pane else {
                continue;
            };
            let index = slots.iter().position(|entry| *entry == Some(root)).ok_or_else(|| anyhow::anyhow!("actor has no pane slot"))? * 2;
            data[index] = [start as f32, (start + pane.higher_count) as f32, pane.depth, 1.0];
            data[index + 1] = pane.pane;
        }
        // Indices are represented exactly as f32 in the shader buffer.
        ensure!(
            data.len() <= buffer.limit.min(1 << 24),
            "desktop occlusion exceeds the GPU storage binding limit ({} rectangles and actor records)",
            data.len(),
        );
        let changed = buffer.data != data || buffer.slots != slots;
        if buffer.data != data {
            world.resource_mut::<Assets<ShaderBuffer>>().insert(
                buffer.handle.id(),
                ShaderBuffer::new(data.clone(), RenderAssetUsages::default()),
            )?;
            buffer.data = data;
        }
        buffer.slots = slots;
        Ok(changed)
    })
}

fn tag_descendant_meshes(
    buffer: Res<PaneBuffer>,
    children: Query<&Children>,
    mut meshes: Query<(Option<&mut MeshTag>, Entity), With<Mesh3d>>,
    mut commands: Commands,
) {
    for (index, root) in buffer.slots.iter().enumerate() {
        let Some(root) = root else {
            continue;
        };
        let index = index as u32;
        for entity in children.iter_descendants(*root) {
            if let Ok((tag, entity)) = meshes.get_mut(entity) {
                match tag {
                    Some(mut tag) if tag.value != index => *tag = MeshTag::new(index),
                    None => {
                        commands.entity(entity).try_insert(MeshTag::new(index));
                    }
                    _ => {}
                }
            }
        }
    }
}

#[allow(clippy::type_complexity)]
fn sync_clipped_materials<M: Material + Clone>(
    buffer: Res<PaneBuffer>,
    originals: Res<Assets<M>>,
    mut clipped: ResMut<Assets<Clipped<M>>>,
    mut cache: ResMut<ClippedMaterials<M>>,
    meshes: Query<
        (
            Entity,
            &MeshMaterial3d<M>,
            Option<&MeshMaterial3d<Clipped<M>>>,
        ),
        (
            With<MeshTag>,
            Or<(
                Changed<MeshMaterial3d<M>>,
                AssetChanged<MeshMaterial3d<M>>,
                Without<MeshMaterial3d<Clipped<M>>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    cache.0.retain(|id, _| originals.contains(*id));
    for (entity, original, current) in &meshes {
        let Some(base) = originals.get(original.id()) else {
            continue;
        };
        let handle = cache
            .0
            .entry(original.id())
            .or_insert_with(|| clipped.reserve_handle());
        let material = Clipped {
            base: base.clone(),
            extension: PaneMaterial {
                panes: buffer.handle.clone(),
            },
        };
        let _ = clipped.insert(handle.id(), material);
        if !current.is_some_and(|current| current.id() == handle.id()) {
            commands
                .entity(entity)
                .try_insert(MeshMaterial3d(handle.clone()));
        }
    }
}

#[allow(clippy::type_complexity)]
fn select_clipped_material<M: Material>(
    meshes: Extract<
        Query<(
            Entity,
            &ViewVisibility,
            &MeshMaterial3d<M>,
            &MeshMaterial3d<Clipped<M>>,
        )>,
    >,
    mut instances: ResMut<RenderMaterialInstances>,
) {
    let tick = instances.current_change_tick;
    for (entity, visible, _, clipped) in &meshes {
        if visible.get() {
            instances.instances.insert(
                entity.into(),
                RenderMaterialInstance {
                    asset_id: clipped.id().untyped(),
                    last_change_tick: tick,
                },
            );
        }
    }
}

const IMPORT: &str =
    "@if(DESKTOP_ATTACHMENT)\nimport desktop_companion::attachment::clip_actor_fragment;";
const CLIP: &str =
    "@if(DESKTOP_ATTACHMENT)\n    clip_actor_fragment(in.position, in.instance_index);";

fn patch_shaders(mut shaders: ResMut<Assets<Shader>>) {
    let bodies: Vec<_> = shaders
        .iter()
        .filter_map(|(id, shader)| {
            let Source::Wesl(source) = &shader.source else {
                return None;
            };
            if source.contains(IMPORT) {
                return None;
            }
            let rewritten = match shader.path.as_str() {
                "embedded://bevy_pbr/render/pbr.wesl" => replace_once(
                    source,
                    "    var in = vertex_output;",
                    &format!("    var in = vertex_output;\n{CLIP}"),
                ),
                "embedded://bevy_shader_mtoon/mtoon.wesl" => replace_once(
                    source,
                    "    return mtoon_shade(in, is_front);",
                    &format!("{CLIP}\n    return mtoon_shade(in, is_front);"),
                ),
                "embedded://bevy_shader_mtoon/outline.wesl" => patch_outline(source),
                _ => return None,
            };
            let mut patched =
                Shader::from_wesl(format!("{IMPORT}\n{rewritten}"), shader.path.clone());
            patched.shader_defs.clone_from(&shader.shader_defs);
            patched
                .file_dependencies
                .clone_from(&shader.file_dependencies);
            patched.validate_shader.clone_from(&shader.validate_shader);
            Some((id, patched))
        })
        .collect();
    for (id, shader) in bodies {
        let _ = shaders.insert(id, shader);
    }
}

fn replace_once(source: &str, pattern: &str, replacement: &str) -> String {
    assert_eq!(
        source.matches(pattern).count(),
        1,
        "attachment shader hook changed upstream"
    );
    source.replacen(pattern, replacement, 1)
}

fn patch_outline(source: &str) -> String {
    let patched = replace_once(
        source,
        "@vertex\nfn vertex(vertex_no_morph: Vertex) -> @builtin(position) vec4<f32> {",
        "struct PaneOutlineVertex {\n    @builtin(position) position: vec4<f32>,\n    @location(0) @interpolate(flat) instance_index: u32,\n}\n\nfn outline_clip_position(vertex_no_morph: Vertex) -> vec4<f32> {",
    );
    replace_once(
        &patched,
        "@fragment\nfn fragment() -> @location(0) vec4<f32> {",
        &format!(
            "@vertex\nfn vertex(vertex_no_morph: Vertex) -> PaneOutlineVertex {{\n    return PaneOutlineVertex(outline_clip_position(vertex_no_morph), vertex_no_morph.instance_index);\n}}\n\n@fragment\nfn fragment(in: PaneOutlineVertex) -> @location(0) vec4<f32> {{\n{CLIP}"
        ),
    )
}
