//! Build renderer resources from validated Virtual Character Asset model data.

use anyhow::{Context, Result, ensure};
use bevy::prelude::*;
use bevy_shader_mtoon::MtoonMaterial;
use sha2::{Digest, Sha256};
use std::path::Path;
use virtual_character_asset as vca;

const MODEL_CACHE_VERSION: &str = "dcnc-v8";

#[derive(Component, Clone)]
pub(super) struct NativeMaterialSpec {
    pub(super) base_color: [f32; 4],
    pub(super) alpha: vca::Alpha,
    pub(super) metallic: f32,
    pub(super) roughness: f32,
    pub(super) double_sided: bool,
    pub(super) unlit: bool,
    pub(super) base_color_texture: Option<Handle<Image>>,
    pub(super) emissive_texture: Option<Handle<Image>>,
}

impl Default for NativeMaterialSpec {
    fn default() -> Self {
        Self {
            base_color: [1.0; 4],
            alpha: vca::Alpha::Opaque,
            metallic: 0.0,
            roughness: 0.85,
            double_sided: false,
            unlit: false,
            base_color_texture: None,
            emissive_texture: None,
        }
    }
}

pub(super) enum MaterialHandle {
    Mtoon(Handle<MtoonMaterial>),
    Standard(Handle<StandardMaterial>),
}

pub(super) fn build_material(
    world: &mut World,
    spec: &NativeMaterialSpec,
    lighting: crate::management::LightingTechnology,
) -> MaterialHandle {
    use crate::management::LightingTechnology;
    let alpha_mode = match spec.alpha {
        vca::Alpha::Opaque => AlphaMode::Opaque,
        vca::Alpha::Blend => AlphaMode::Blend,
        vca::Alpha::Mask { cutoff } => AlphaMode::Mask(cutoff),
    };
    let use_mtoon = match lighting {
        LightingTechnology::Mtoon => true,
        LightingTechnology::Auto => !spec.unlit,
        LightingTechnology::Pbr | LightingTechnology::Unlit => false,
    };
    if use_mtoon {
        MaterialHandle::Mtoon(
            world
                .resource_mut::<Assets<MtoonMaterial>>()
                .add(MtoonMaterial {
                    base_color: Color::srgba(
                        spec.base_color[0],
                        spec.base_color[1],
                        spec.base_color[2],
                        spec.base_color[3],
                    ),
                    base_color_texture: spec.base_color_texture.clone(),
                    shade_multiply_texture: spec.base_color_texture.clone(),
                    shade_factor: Color::srgb(0.82, 0.80, 0.85),
                    shading_toony_factor: 0.9,
                    shading_shift_factor: -0.1,
                    rim_lighting_mix_factor: 0.0,
                    emissive_texture: spec.emissive_texture.clone(),
                    alpha_mode,
                    double_sided: spec.double_sided,
                    ..Default::default()
                }),
        )
    } else {
        let unlit = matches!(lighting, LightingTechnology::Unlit)
            || (matches!(lighting, LightingTechnology::Auto) && spec.unlit);
        MaterialHandle::Standard(world.resource_mut::<Assets<StandardMaterial>>().add(
            StandardMaterial {
                base_color: Color::srgba(
                    spec.base_color[0],
                    spec.base_color[1],
                    spec.base_color[2],
                    spec.base_color[3],
                ),
                base_color_texture: spec.base_color_texture.clone(),
                emissive_texture: spec.emissive_texture.clone(),
                metallic: spec.metallic,
                perceptual_roughness: spec.roughness,
                alpha_mode,
                cull_mode:
                    (!spec.double_sided).then_some(bevy::render::render_resource::Face::Back),
                unlit,
                ..Default::default()
            },
        ))
    }
}

pub(crate) fn set_lighting(world: &mut World, lighting: crate::management::LightingTechnology) {
    set_lighting_under(world, lighting, None);
}

pub(crate) fn set_lighting_under(
    world: &mut World,
    lighting: crate::management::LightingTechnology,
    scope_root: Option<Entity>,
) {
    let entries: Vec<(Entity, NativeMaterialSpec)> = if let Some(root) = scope_root {
        let mut out = Vec::new();
        let mut stack = vec![root];
        while let Some(e) = stack.pop() {
            if let Some(spec) = world.get::<NativeMaterialSpec>(e) {
                out.push((e, spec.clone()));
            }
            if let Some(children) = world.get::<Children>(e) {
                stack.extend(children.iter());
            }
        }
        out
    } else {
        world
            .query::<(Entity, &NativeMaterialSpec)>()
            .iter(world)
            .map(|(entity, spec)| (entity, spec.clone()))
            .collect()
    };
    for (entity, spec) in entries {
        let handle = build_material(world, &spec, lighting);
        let mut entity_mut = world.entity_mut(entity);
        entity_mut
            .remove::<MeshMaterial3d<MtoonMaterial>>()
            .remove::<MeshMaterial3d<StandardMaterial>>();
        match handle {
            MaterialHandle::Mtoon(handle) => {
                entity_mut.insert(MeshMaterial3d(handle));
            }
            MaterialHandle::Standard(handle) => {
                entity_mut.insert(MeshMaterial3d(handle));
            }
        }
    }
}

pub(super) fn apply_mtoon_tint(world: &mut World, backdrop: Option<([f32; 3], f32)>) {
    let mut materials = world.resource_mut::<Assets<MtoonMaterial>>();
    for (_, mat) in materials.iter_mut() {
        if let Some(([r, g, b], strength)) = backdrop {
            let s = strength.clamp(0.0, 1.0);
            mat.parametric_rim_color = Color::srgb(r, g, b);
            mat.rim_lighting_mix_factor = (0.35 * s).clamp(0.0, 1.0);
            mat.shade_factor = Color::srgb(
                0.82 * (1.0 - 0.25 * s) + r * (0.25 * s),
                0.80 * (1.0 - 0.25 * s) + g * (0.25 * s),
                0.85 * (1.0 - 0.25 * s) + b * (0.25 * s),
            );
        } else {
            mat.parametric_rim_color = Color::BLACK;
            mat.rim_lighting_mix_factor = 0.0;
            mat.shade_factor = Color::srgb(0.82, 0.80, 0.85);
        }
    }
}

fn cache_file(path: &Path) -> Result<std::path::PathBuf> {
    let bytes = std::fs::read(path)?;
    let key = format!("{:x}", Sha256::digest(&bytes));
    Ok(crate::app::preferences::root()?
        .join("model-cache")
        .join(format!("{MODEL_CACHE_VERSION}-{key}.bin")))
}

pub(super) fn load_prepared(path: &Path) -> Result<super::native_cache::CachedModel> {
    if let Ok(cache_path) = cache_file(path)
        && let Ok(cached) = super::native_cache::read(&cache_path)
    {
        return Ok(cached);
    }
    let model = load(path)?;
    let cached = super::native_cache::from_vca(&model)?;
    if let Ok(cache_path) = cache_file(path) {
        let _ = super::native_cache::write(&cache_path, &cached);
    }
    Ok(cached)
}

pub(crate) fn load(path: &Path) -> Result<vca::Model> {
    let asset = if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pmx"))
    {
        #[cfg(not(target_os = "linux"))]
        bail!("PMX import is currently available on Linux");
        #[cfg(target_os = "linux")]
        {
            // Cargo's test harness owns `current_exe()` and rejects the
            // application's private importer argument. Exercise the same
            // provider import directly in tests; production still isolates
            // untrusted PMX parsing in the bounded subprocess below.
            #[cfg(test)]
            {
                companion_pmx::import(path)?
            }
            #[cfg(not(test))]
            {
                let output = std::process::Command::new(std::env::current_exe()?)
                    .arg("--pmx-import-native")
                    .arg(path)
                    .output()?;
                ensure!(
                    output.status.success(),
                    "PMX import failed: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                );
                let diagnostics = String::from_utf8_lossy(&output.stderr);
                if !diagnostics.trim().is_empty() {
                    eprintln!("{}", diagnostics.trim());
                }
                vca::decode(&output.stdout, vca::Encoding::Binary)?
            }
        }
    } else {
        let encoding = vca::Encoding::from_path(path)?;
        ensure!(
            std::fs::metadata(path)?.len() <= encoding.document_limit() as u64,
            "Native model exceeds size limit"
        );
        vca::decode(&std::fs::read(path)?, encoding)?
    };
    Context::context(asset.model, "Asset contains no model")
}

pub(crate) fn inspect(path: &Path) -> Result<crate::app::model::Model> {
    let path = path.canonicalize()?;
    if let Ok(cache_path) = cache_file(&path)
        && let Ok((center, extent)) = super::native_cache::read_bounds(&cache_path)
    {
        return Ok(crate::app::model::Model {
            path,
            center,
            extent,
        });
    }
    let cached = load_prepared(&path)?;
    Ok(crate::app::model::Model {
        path,
        center: cached.center,
        extent: cached.extent,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};

    #[test]
    fn skinned_meshes_enable_dynamic_bounds() {
        let mut world = World::new();
        world.init_resource::<Assets<Image>>();
        world.init_resource::<Assets<MtoonMaterial>>();
        world.init_resource::<Assets<StandardMaterial>>();
        world.init_resource::<Assets<SkinnedMeshInverseBindposes>>();
        world.init_resource::<Assets<Mesh>>();
        let model = vca::Model {
            nodes: vec![
                vca::Node {
                    name: Some("Hips".into()),
                    parent: None,
                    translation: [0., 0.8, 0.],
                    rotation: [0., 0., 0., 1.],
                    scale: [1.; 3],
                    mesh: None,
                    skin: None,
                    first_person: None,
                    morph_weights: None,
                    evaluation: None,
                },
                vca::Node {
                    name: Some("Model".into()),
                    parent: None,
                    translation: [0.; 3],
                    rotation: [0., 0., 0., 1.],
                    scale: [1.; 3],
                    mesh: Some(0),
                    skin: Some(0),
                    first_person: None,
                    morph_weights: None,
                    evaluation: None,
                },
            ],
            meshes: vec![vca::Mesh {
                primitives: vec![vca::Primitive {
                    topology: vca::Topology::Triangles,
                    indices: Some(vec![0, 1, 2]),
                    positions: vec![[0., 0., 0.], [0.1, 0., 0.], [0., 0.1, 0.]],
                    normals: None,
                    tangents: None,
                    tex_coords: vec![],
                    colors: None,
                    joints: Some(vec![[0, 0, 0, 0]; 3]),
                    weights: Some(vec![[1., 0., 0., 0.]; 3]),
                    material: None,
                    morph_targets: vec![],
                }],
                morph_weights: vec![],
            }],
            skins: vec![vca::Skin {
                joints: vec![0],
                inverse_bind_matrices: vec![[
                    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., -0.8, 0., 1.,
                ]],
            }],
            materials: vec![],
            textures: vec![],
            humanoid: vec![],
            expressions: vec![],
            spring_chains: vec![],
            append_constraints: vec![],
            physics: None,
        };
        let cached = crate::app::rendering::native_cache::from_vca(&model).unwrap();
        crate::app::rendering::native_cache::spawn_cached(
            &mut world,
            cached,
            crate::management::LightingTechnology::Auto,
        )
        .unwrap();
        let count = world
            .query_filtered::<Entity, (
                With<Mesh3d>,
                With<SkinnedMesh>,
                With<bevy::camera::visibility::DynamicSkinnedMeshBounds>,
            )>()
            .iter(&world)
            .count();
        assert_eq!(count, 1);
    }

    #[test]
    fn set_lighting_switches_materials_in_place() {
        use crate::management::LightingTechnology;
        let mut world = World::new();
        world.init_resource::<Assets<MtoonMaterial>>();
        world.init_resource::<Assets<StandardMaterial>>();
        let initial = world
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial::default());
        let entity = world
            .spawn((NativeMaterialSpec::default(), MeshMaterial3d(initial)))
            .id();

        set_lighting(&mut world, LightingTechnology::Mtoon);
        assert!(
            world
                .entity(entity)
                .contains::<MeshMaterial3d<MtoonMaterial>>()
        );
        assert!(
            !world
                .entity(entity)
                .contains::<MeshMaterial3d<StandardMaterial>>()
        );

        set_lighting(&mut world, LightingTechnology::Unlit);
        let handle = world
            .entity(entity)
            .get::<MeshMaterial3d<StandardMaterial>>()
            .unwrap()
            .0
            .clone();
        assert!(
            world
                .resource::<Assets<StandardMaterial>>()
                .get(&handle)
                .unwrap()
                .unlit
        );
        assert!(
            !world
                .entity(entity)
                .contains::<MeshMaterial3d<MtoonMaterial>>()
        );

        set_lighting(&mut world, LightingTechnology::Pbr);
        let handle = world
            .entity(entity)
            .get::<MeshMaterial3d<StandardMaterial>>()
            .unwrap()
            .0
            .clone();
        assert!(
            !world
                .resource::<Assets<StandardMaterial>>()
                .get(&handle)
                .unwrap()
                .unlit
        );
    }
}
