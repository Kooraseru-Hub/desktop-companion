//! Bind and apply named facial morphs to an individual character's meshes.

use bevy::{
    mesh::morph::{MeshMorphWeights, MorphWeights},
    prelude::{Children, Entity, World},
};
use bevy_vrm::extensions::{ExpressionBinding, ExpressionBindings};
use std::collections::{HashMap, HashSet};

pub(super) struct FaceMesh {
    entity: Entity,
    bindings: Vec<ExpressionBinding>,
    rest: Vec<f32>,
}

#[derive(Default)]
pub(super) struct FaceRig {
    meshes: Vec<FaceMesh>,
    names: HashSet<String>,
    aliases: HashMap<String, Vec<String>>,
}

pub(super) fn bind(world: &World, root: Option<Entity>) -> FaceRig {
    let entities = if let Some(root) = root {
        let mut stack = vec![root];
        let mut entities = Vec::new();
        while let Some(entity) = stack.pop() {
            entities.push(entity);
            if let Some(children) = world.get::<Children>(entity) {
                stack.extend(children.iter().copied());
            }
        }
        entities
    } else {
        world.iter_entities().map(|entity| entity.id()).collect()
    };
    let meshes: Vec<FaceMesh> = entities
        .into_iter()
        .filter_map(|entity| {
            let bindings = &world.get::<ExpressionBindings>(entity)?.0;
            let rest = if let Some(weights) = world.get::<MorphWeights>(entity) {
                weights.weights().to_vec()
            } else if let Some(MeshMorphWeights::Value { weights }) =
                world.get::<MeshMorphWeights>(entity)
            {
                weights.clone()
            } else {
                return None;
            };
            let bindings: Vec<_> = bindings
                .iter()
                .filter(|binding| binding.target < rest.len())
                .cloned()
                .map(|mut binding| {
                    binding.names = binding.names.iter().map(|name| normalized(name)).collect();
                    binding
                })
                .collect();
            (!bindings.is_empty()).then_some(FaceMesh {
                entity,
                bindings,
                rest,
            })
        })
        .collect();
    let names: HashSet<String> = meshes
        .iter()
        .flat_map(|mesh| mesh.bindings.iter())
        .flat_map(|binding| binding.names.iter().cloned())
        .collect();
    let mut aliases = HashMap::<String, Vec<String>>::new();
    for name in &names {
        aliases
            .entry(standard(name).to_owned())
            .or_default()
            .push(name.clone());
    }
    FaceRig {
        meshes,
        names,
        aliases,
    }
}

fn normalized(name: &str) -> String {
    name.trim().to_lowercase()
}

// Exact model names always win. These aliases connect common MMD facial names
// to VRM standard expressions when the model uses the standard names.
fn standard(name: &str) -> &str {
    match name {
        "あ" | "a" => "aa",
        "い" | "i" => "ih",
        "う" | "u" => "ou",
        "え" | "e" => "ee",
        "お" | "o" => "oh",
        "まばたき" => "blink",
        "ウィンク" | "ウィンク２" | "blink_l" => "blinkleft",
        "ウィンク右" | "ｳｨﾝｸ２右" | "blink_r" => "blinkright",
        "にこり" | "にっこり" | "joy" => "happy",
        "怒り" => "angry",
        "困る" | "sorrow" => "sad",
        "びっくり" => "surprised",
        "fun" => "relaxed",
        _ => name,
    }
}

/// Applies only expression-owned target slots and returns unmatched track names.
pub(super) fn apply(world: &mut World, rig: &FaceRig, samples: &[(String, f32)]) -> Vec<String> {
    let mut values = HashMap::<String, f32>::new();
    let mut unmatched = Vec::new();
    for (name, weight) in samples {
        let key = normalized(name);
        let resolved: Vec<&str> = if rig.names.contains(&key) {
            vec![key.as_str()]
        } else {
            let alias = standard(&key);
            rig.aliases
                .get(alias)
                .into_iter()
                .flatten()
                .map(String::as_str)
                .collect()
        };
        if resolved.is_empty() {
            unmatched.push(name.clone());
        } else {
            for key in resolved {
                values
                    .entry(key.to_owned())
                    .and_modify(|old| *old = old.max(*weight))
                    .or_insert(*weight);
            }
        }
    }
    unmatched.sort();
    unmatched.dedup();
    for mesh in &rig.meshes {
        let mut output = mesh.rest.clone();
        let mut changed = HashSet::new();
        for binding in &mesh.bindings {
            let weight = binding
                .names
                .iter()
                .map(|name| values.get(name).copied().unwrap_or(0.0))
                .fold(0.0_f32, f32::max);
            let weight = if binding.binary {
                if weight >= 0.5 { 1.0 } else { 0.0 }
            } else {
                weight
            };
            if let Some(target) = output.get_mut(binding.target) {
                *target = (*target + weight * binding.weight).clamp(0.0, 1.0);
                changed.insert(binding.target);
            }
        }
        if let Some(mut weights) = world.get_mut::<MorphWeights>(mesh.entity) {
            for &index in &changed {
                if let Some(target) = weights.weights_mut().get_mut(index) {
                    *target = output[index];
                }
            }
        } else if let Some(mut weights) = world.get_mut::<MeshMorphWeights>(mesh.entity) {
            if let MeshMorphWeights::Value { weights } = &mut *weights {
                for &index in &changed {
                    if let Some(target) = weights.get_mut(index) {
                        *target = output[index];
                    }
                }
            }
        }
    }
    unmatched
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::prelude::{ChildOf, Transform};

    fn binding(name: &str, target: usize) -> ExpressionBinding {
        ExpressionBinding {
            names: vec![name.into()],
            target,
            weight: 1.0,
            binary: false,
        }
    }

    #[test]
    fn applies_exact_and_vrm_aliases_per_actor_and_restores_weights() {
        let mut world = World::new();
        let first = world.spawn(Transform::IDENTITY).id();
        let second = world.spawn(Transform::IDENTITY).id();
        let mesh = world
            .spawn((
                ChildOf(first),
                MorphWeights::new(vec![0.1, 0.0, 0.7], None).unwrap(),
                ExpressionBindings(vec![binding("あ", 0), binding("blinkLeft", 1)]),
            ))
            .id();
        let other = world
            .spawn((
                ChildOf(second),
                MorphWeights::new(vec![0.0], None).unwrap(),
                ExpressionBindings(vec![binding("あ", 0)]),
            ))
            .id();
        let meshes = bind(&world, Some(first));
        let unmatched = apply(
            &mut world,
            &meshes,
            &[
                ("あ".into(), 0.4),
                ("ウィンク".into(), 0.8),
                ("missing".into(), 1.0),
            ],
        );
        assert_eq!(unmatched, vec!["missing"]);
        let weights = world.get::<MorphWeights>(mesh).unwrap().weights();
        assert!((weights[0] - 0.5).abs() < 0.0001);
        assert!((weights[1] - 0.8).abs() < 0.0001);
        assert_eq!(weights[2], 0.7);
        assert_eq!(world.get::<MorphWeights>(other).unwrap().weights()[0], 0.0);
        apply(&mut world, &meshes, &[]);
        assert_eq!(
            world.get::<MorphWeights>(mesh).unwrap().weights(),
            &[0.1, 0.0, 0.7]
        );
    }

    #[test]
    fn exact_names_take_precedence_over_vrm_aliases() {
        let mut world = World::new();
        let mesh = world
            .spawn((
                MeshMorphWeights::Value {
                    weights: vec![0.0, 0.0],
                },
                ExpressionBindings(vec![binding("あ", 0), binding("aa", 1)]),
            ))
            .id();
        let meshes = bind(&world, None);
        assert!(apply(&mut world, &meshes, &[("あ".into(), 0.75)]).is_empty());
        let MeshMorphWeights::Value { weights } = world.get::<MeshMorphWeights>(mesh).unwrap()
        else {
            panic!()
        };
        assert_eq!(weights, &[0.75, 0.0]);
    }

    #[test]
    fn vrm0_and_vrm1_expression_bindings_accept_mmd_mouth_tracks() {
        let vrm0 = gltf::Gltf::from_slice_without_validation(include_bytes!(
            "../../../content/workshop/characters/demo.vrm"
        ))
        .unwrap();
        let old = bevy_vrm::extensions::expression_bindings(&vrm0);
        let old_binding = old
            .values()
            .flatten()
            .find(|binding| binding.names.iter().any(|name| name == "a"))
            .unwrap()
            .clone();
        let vrm1 = br#"{"asset":{"version":"2.0"},"nodes":[{"mesh":0}],"meshes":[{"primitives":[]}],"extensionsUsed":["VRMC_vrm"],"extensions":{"VRMC_vrm":{"expressions":{"preset":{"aa":{"morphTargetBinds":[{"node":0,"index":1,"weight":0.75}]}}}}}}"#;
        let vrm1 = gltf::Gltf::from_slice_without_validation(vrm1).unwrap();
        let new = bevy_vrm::extensions::expression_bindings(&vrm1);
        assert_eq!(new[&0][0].weight, 0.75);
        let mut world = World::new();
        let old_entity = world
            .spawn((
                MorphWeights::new(vec![0.0; old_binding.target + 1], None).unwrap(),
                ExpressionBindings(vec![old_binding.clone()]),
            ))
            .id();
        let new_entity = world
            .spawn((
                MorphWeights::new(vec![0.0; 2], None).unwrap(),
                ExpressionBindings(new[&0].clone()),
            ))
            .id();
        let face = bind(&world, None);
        assert!(apply(&mut world, &face, &[("あ".into(), 0.8)]).is_empty());
        assert!(world.get::<MorphWeights>(old_entity).unwrap().weights()[old_binding.target] > 0.0);
        assert!((world.get::<MorphWeights>(new_entity).unwrap().weights()[1] - 0.6).abs() < 1.0e-5);
    }
}
