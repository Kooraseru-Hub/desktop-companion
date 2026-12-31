//! Regenerate the Workshop idle.vrma from the adjacent idle.source.json; no third-party motion data.
use anyhow::{Context, Result, ensure};
use bevy::math::{EulerRot, Quat};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::HashMap, path::PathBuf};
#[derive(Deserialize)]
struct Source {
    duration: f32,
    bones: Vec<Bone>,
    tracks: Vec<Track>,
}
#[derive(Deserialize)]
struct Bone {
    name: String,
    parent: Option<String>,
    translation: [f32; 3],
}
#[derive(Deserialize)]
struct Track {
    bone: String,
    property: String,
    keys: Vec<Key>,
}
#[derive(Deserialize)]
struct Key {
    time: f32,
    value: [f32; 3],
}
fn main() -> Result<()> {
    let directory =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../content/workshop/animations");
    let source: Source = serde_json::from_slice(include_bytes!("idle.source.json"))?;
    let mapping: HashMap<&str, usize> = source
        .bones
        .iter()
        .enumerate()
        .map(|(index, bone)| (bone.name.as_str(), index))
        .collect();
    let mut nodes: Vec<Value> = source
        .bones
        .iter()
        .map(|bone| json!({"name":bone.name,"translation":bone.translation,"children":[]}))
        .collect();
    let mut roots = Vec::new();
    for (index, bone) in source.bones.iter().enumerate() {
        if let Some(parent) = &bone.parent {
            nodes[*mapping.get(parent.as_str()).context("unknown parent")?]["children"]
                .as_array_mut()
                .context("children array")?
                .push(json!(index));
        } else {
            roots.push(index);
        }
    }
    for node in &mut nodes {
        if node["children"].as_array().is_some_and(Vec::is_empty) {
            node.as_object_mut().context("node")?.remove("children");
        }
    }
    let mut binary = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut channels = Vec::new();
    let mut samplers = Vec::new();
    for track in &source.tracks {
        ensure!(
            !track.keys.is_empty() && track.keys.last().context("keys")?.time == source.duration,
            "track must cover loop duration"
        );
        let offset = binary.len();
        for key in &track.keys {
            binary.extend_from_slice(&key.time.to_le_bytes());
        }
        views.push(json!({"buffer":0,"byteOffset":offset,"byteLength":binary.len()-offset}));
        let input = accessors.len();
        accessors.push(json!({"bufferView":views.len()-1,"componentType":5126,"count":track.keys.len(),"type":"SCALAR","min":[track.keys[0].time],"max":[source.duration]}));
        let offset = binary.len();
        for key in &track.keys {
            if track.property == "rotation" {
                let [x, y, z] = key.value.map(f32::to_radians);
                for value in Quat::from_euler(EulerRot::XYZ, x, y, z).to_array() {
                    binary.extend_from_slice(&value.to_le_bytes());
                }
            } else {
                ensure!(track.property == "translation", "unknown track property");
                for value in key.value {
                    binary.extend_from_slice(&value.to_le_bytes());
                }
            }
        }
        views.push(json!({"buffer":0,"byteOffset":offset,"byteLength":binary.len()-offset}));
        let output = accessors.len();
        accessors.push(json!({"bufferView":views.len()-1,"componentType":5126,"count":track.keys.len(),"type":if track.property=="rotation" {"VEC4"}else{"VEC3"}}));
        channels.push(json!({"sampler":samplers.len(),"target":{"node":mapping.get(track.bone.as_str()).context("unknown animated bone")?,"path":track.property}}));
        samplers.push(json!({"input":input,"output":output,"interpolation":"LINEAR"}));
    }
    let human_bones: serde_json::Map<String, Value> = mapping
        .iter()
        .map(|(name, index)| ((*name).into(), json!({"node":index})))
        .collect();
    let document = json!({
        "asset":{"version":"2.0","generator":"Desktop Companion original idle; plugins/built-in/vrm/development/generate_idle.rs","copyright":"Original motion authored for this project; no Desktop Mate assets used."},
        "extensionsUsed":["VRMC_vrm_animation"],"extensions":{"VRMC_vrm_animation":{"specVersion":"1.0","humanoid":{"humanBones":human_bones}}},
        "scene":0,"scenes":[{"nodes":roots}],"nodes":nodes,"buffers":[{"byteLength":binary.len()}],"bufferViews":views,"accessors":accessors,
        "animations":[{"name":"Breathing idle","samplers":samplers,"channels":channels}],
    });
    let mut text = serde_json::to_vec(&document)?;
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    while !binary.len().is_multiple_of(4) {
        binary.push(0);
    }
    let mut file = Vec::new();
    for value in [
        0x46546c67_u32,
        2,
        u32::try_from(12 + 8 + text.len() + 8 + binary.len())?,
        u32::try_from(text.len())?,
        0x4e4f534a,
    ] {
        file.extend_from_slice(&value.to_le_bytes());
    }
    file.extend(text);
    for value in [u32::try_from(binary.len())?, 0x004e4942] {
        file.extend_from_slice(&value.to_le_bytes());
    }
    file.extend(binary);
    std::fs::write(directory.join("idle.vrma"), file)?;
    println!(
        "Generated content/workshop/animations/idle.vrma from plugins/built-in/vrm/development/idle.source.json"
    );
    Ok(())
}
