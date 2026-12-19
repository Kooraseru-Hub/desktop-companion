//! Native Unity AnimationClip decoder. This module imports data, never Unity scripts or engine state.
//! Original source bytes remain the inputs; no model-bound pose export is used by this decoder.
use anyhow::{Context, Result, bail, ensure};
use companion_plugin_api::{
    AnimationDecoder, Channel, DecodeLimits, EvaluationRequirement, Keyframe, MotionBuffer, Tangent,
};
use std::collections::HashSet;
use yaml_rust2::{
    Yaml, YamlLoader,
    parser::{Event, Parser},
};

pub mod worker;

/// Returns the bundled Unity Humanoid joint mapping table.
pub fn joint_table() -> &'static companion_joints::MappingTable {
    static TABLE: std::sync::OnceLock<companion_joints::MappingTable> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        companion_joints::MappingTable::from_json_str(include_str!("joints.json"))
            .expect("bundled unity/joints.json is valid")
    })
}

/// Decodes bounded Unity text AnimationClip assets without executing imported code.
pub struct Unity;

impl AnimationDecoder for Unity {
    fn decode(&self, bytes: &[u8], limits: DecodeLimits) -> Result<MotionBuffer> {
        ensure!(
            bytes.len() <= limits.bytes,
            "Unity animation exceeds input budget"
        );
        let text = std::str::from_utf8(bytes).context(
            "Unity animation is not text YAML; binary serialized assets need a separate decoder",
        )?;
        let mut body = String::with_capacity(text.len());
        for line in text.trim_start_matches('\u{feff}').lines() {
            if line.starts_with("%YAML ") || line.starts_with("%TAG !u! ") {
                continue;
            }
            if line.starts_with("--- !u!") {
                ensure!(
                    line.starts_with("--- !u!74 "),
                    "asset is not an AnimationClip"
                );
                body.push_str("---\n");
            } else {
                body.push_str(line);
                body.push('\n');
            }
        }
        guard(&body, limits)?;
        let documents = YamlLoader::load_from_str(&body).context("invalid Unity YAML")?;
        ensure!(documents.len() == 1, "expected one AnimationClip document");
        let root = required(&documents[0], "AnimationClip")?;
        for field in [
            "m_RotationCurves",
            "m_CompressedRotationCurves",
            "m_EulerCurves",
            "m_PositionCurves",
            "m_ScaleCurves",
            "m_PPtrCurves",
            "m_Events",
        ] {
            if let Some(entries) = root[field].as_vec() {
                ensure!(
                    entries.is_empty(),
                    "Unity curve decoder cannot represent {field}; input was not accepted as playable"
                );
            } else {
                ensure!(root[field].is_badvalue(), "invalid Unity {field}");
            }
        }
        ensure!(
            integer(required(root, "m_Compressed")?)? == 0,
            "compressed Unity curves require a binary decoder"
        );
        let settings = required(root, "m_AnimationClipSettings")?;
        let start = number(required(settings, "m_StartTime")?)?;
        let stop = number(required(settings, "m_StopTime")?)?;
        ensure!(
            start >= 0.0 && stop > start,
            "invalid Unity animation range"
        );
        let looping = match integer(required(settings, "m_LoopTime")?)? {
            0 => false,
            1 => true,
            _ => bail!("invalid loop setting"),
        };
        let loop_pose = match &settings["m_LoopBlend"] {
            Yaml::BadValue => false,
            value => match integer(value)? {
                0 => false,
                1 => true,
                _ => bail!("invalid loop-pose setting"),
            },
        };
        let name = string(required(root, "m_Name")?)?.to_owned();
        let curves = required(root, "m_FloatCurves")?
            .as_vec()
            .context("Unity float curves must be a sequence")?;
        ensure!(
            !curves.is_empty() && curves.len() <= limits.channels,
            "invalid Unity channel count"
        );
        let mut channels = Vec::with_capacity(curves.len());
        let mut requirements = Vec::new();
        let mut identities = HashSet::new();
        let mut key_count = 0usize;
        for source in curves {
            let property = string(required(source, "attribute")?)?.to_owned();
            let path = match &source["path"] {
                Yaml::Null => String::new(),
                value => string(value)?.to_owned(),
            };
            let class = integer(required(source, "classID")?)?;
            ensure!(
                class == 95 || class == 4,
                "Unity binding class {class} requires an unimplemented provider"
            );
            ensure!(
                integer(required(required(source, "script")?, "fileID")?)? == 0,
                "script-bound animation is not an executable plugin"
            );
            ensure!(
                identities.insert((path.clone(), class, property.clone())),
                "duplicate animation binding"
            );
            let requirement = if class == 4 {
                EvaluationRequirement::TransformBinding
            } else if property.starts_with("RootT.") || property.starts_with("RootQ.") {
                EvaluationRequirement::RootMotion
            } else if property.starts_with("LeftFootT.")
                || property.starts_with("LeftFootQ.")
                || property.starts_with("RightFootT.")
                || property.starts_with("RightFootQ.")
                || property.starts_with("LeftHandT.")
                || property.starts_with("LeftHandQ.")
                || property.starts_with("RightHandT.")
                || property.starts_with("RightHandQ.")
            {
                EvaluationRequirement::HumanoidGoals
            } else {
                EvaluationRequirement::HumanoidMuscles
            };
            if !requirements.contains(&requirement) {
                requirements.push(requirement);
            }
            let curve = required(source, "curve")?;
            let keys = required(curve, "m_Curve")?
                .as_vec()
                .context("invalid Unity key sequence")?;
            key_count = key_count
                .checked_add(keys.len())
                .context("key count overflow")?;
            ensure!(key_count <= limits.keys, "Unity keys exceed budget");
            let mut decoded = Vec::with_capacity(keys.len());
            for key in keys {
                let weighted = integer(required(key, "weightedMode")?)?;
                ensure!(
                    (0..=3).contains(&weighted),
                    "unknown weighted tangent flags"
                );
                decoded.push(Keyframe {
                    time: number(required(key, "time")?)?,
                    value: number(required(key, "value")?)?,
                    incoming: tangent(required(key, "inSlope")?)?,
                    outgoing: tangent(required(key, "outSlope")?)?,
                    incoming_weight: if weighted & 1 != 0 {
                        Some(number(required(key, "inWeight")?)?)
                    } else {
                        None
                    },
                    outgoing_weight: if weighted & 2 != 0 {
                        Some(number(required(key, "outWeight")?)?)
                    } else {
                        None
                    },
                });
            }
            let flags = if source["flags"].is_badvalue() {
                0
            } else {
                u32::try_from(integer(&source["flags"])?)?
            };
            let channel = Channel {
                path,
                target: format!("unity.class.{class}"),
                property,
                flags,
                source_wrap: [
                    i32::try_from(integer(required(curve, "m_PreInfinity")?)?)?,
                    i32::try_from(integer(required(curve, "m_PostInfinity")?)?)?,
                ],
                keys: decoded,
            };
            channel.validate()?;
            channels.push(channel);
        }
        Ok(MotionBuffer {
            name,
            start,
            stop,
            looping,
            loop_pose,
            requirements,
            channels,
        })
    }
}

fn required<'a>(node: &'a Yaml, key: &str) -> Result<&'a Yaml> {
    let value = &node[key];
    ensure!(!value.is_badvalue(), "missing Unity field {key}");
    Ok(value)
}
fn string(node: &Yaml) -> Result<&str> {
    let value = node.as_str().context("expected Unity string")?;
    ensure!(value.len() <= 4096, "Unity binding string exceeds budget");
    Ok(value)
}
fn integer(node: &Yaml) -> Result<i64> {
    node.as_i64().context("expected Unity integer")
}
fn number(node: &Yaml) -> Result<f32> {
    let value = node
        .as_f64()
        .or_else(|| node.as_i64().map(|v| v as f64))
        .context("expected Unity numeric value")? as f32;
    ensure!(value.is_finite(), "nonfinite Unity value");
    Ok(value)
}
fn tangent(node: &Yaml) -> Result<Tangent> {
    if matches!(
        node.as_str(),
        Some("Infinity" | "-Infinity" | ".inf" | "-.inf")
    ) || node.as_f64().is_some_and(f64::is_infinite)
    {
        Ok(Tangent::Step)
    } else {
        Ok(Tangent::Slope(number(node)?))
    }
}

struct ContextFrame {
    mapping: bool,
    key: bool,
    names: HashSet<String>,
}

/// Reject aliases, duplicate keys, complex map keys and excessive depth before constructing a DOM.
fn guard(text: &str, limits: DecodeLimits) -> Result<()> {
    let mut parser = Parser::new_from_str(text);
    let mut stack: Vec<ContextFrame> = Vec::new();
    let mut nodes = 0;
    let mut documents = 0;
    loop {
        let (event, _) = parser
            .next_token()
            .context("invalid Unity YAML structure")?;
        nodes += 1;
        ensure!(
            nodes <= limits.document_nodes,
            "Unity YAML exceeds node budget"
        );
        match event {
            Event::StreamEnd => break,
            Event::DocumentStart => {
                documents += 1;
                ensure!(documents == 1, "multiple Unity documents are unsupported");
            }
            Event::Alias(_) => bail!("YAML aliases are not supported for Unity animation inputs"),
            Event::MappingStart(anchor, ref tag) | Event::SequenceStart(anchor, ref tag) => {
                ensure!(
                    anchor == 0 && tag.is_none(),
                    "nested YAML anchors/tags are unsupported"
                );
                ensure!(
                    stack
                        .last()
                        .is_none_or(|frame| !frame.mapping || !frame.key),
                    "complex YAML mapping keys are unsupported"
                );
                ensure!(
                    stack.len() < limits.depth,
                    "Unity YAML exceeds depth budget"
                );
                let mapping = matches!(event, Event::MappingStart(..));
                stack.push(ContextFrame {
                    mapping,
                    key: mapping,
                    names: HashSet::new(),
                });
            }
            Event::MappingEnd | Event::SequenceEnd => {
                stack.pop().context("invalid YAML nesting")?;
                if let Some(frame) = stack.last_mut()
                    && frame.mapping
                {
                    frame.key = true;
                }
            }
            Event::Scalar(value, _, anchor, tag) => {
                ensure!(
                    anchor == 0 && tag.is_none(),
                    "YAML anchors/tags are unsupported"
                );
                if let Some(frame) = stack.last_mut()
                    && frame.mapping
                {
                    if frame.key {
                        ensure!(frame.names.insert(value), "duplicate YAML field");
                    }
                    frame.key = !frame.key;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const INPUT: &str = r#"%YAML 1.1
%TAG !u! tag:unity3d.com,2011:
--- !u!74 &7400000
AnimationClip:
  m_Name: authored-test
  m_Compressed: 0
  m_AnimationClipSettings: {m_StartTime: 0, m_StopTime: 1, m_LoopTime: 1}
  m_FloatCurves:
  - attribute: RootT.x
    path:
    classID: 95
    script: {fileID: 0}
    flags: 16
    curve:
      m_PreInfinity: 2
      m_PostInfinity: 2
      m_Curve:
      - {time: 0, value: 0, inSlope: 1, outSlope: 1, weightedMode: 0}
      - {time: 1, value: 1, inSlope: 1, outSlope: 1, weightedMode: 0}
"#;
    #[test]
    fn source_curves_decode_without_model_or_unity() -> Result<()> {
        let decoded = Unity.decode(INPUT.as_bytes(), DecodeLimits::default())?;
        assert_eq!(decoded.channels.len(), 1);
        assert_eq!(decoded.channels[0].property, "RootT.x");
        assert_eq!(decoded.requirements, [EvaluationRequirement::RootMotion]);
        assert!((decoded.sample_clamped(0.25)?[0] - 0.25).abs() < 0.00001);
        assert_eq!(decoded.channels[0].source_wrap, [2, 2]);
        Ok(())
    }
    #[test]
    fn malformed_and_privileged_bindings_fail() {
        for (from, to) in [
            ("fileID: 0", "fileID: 7"),
            ("classID: 95", "classID: 114"),
            ("time: 1", "time: 0"),
            ("m_Name: authored-test", "m_Name: a\n  m_Name: b"),
        ] {
            assert!(
                Unity
                    .decode(INPUT.replace(from, to).as_bytes(), DecodeLimits::default())
                    .is_err()
            );
        }
        assert!(
            Unity
                .decode(
                    INPUT.as_bytes(),
                    DecodeLimits {
                        keys: 1,
                        ..DecodeLimits::default()
                    }
                )
                .is_err()
        );
        assert!(guard("x: &alias [1, 2]\ny: *alias", DecodeLimits::default()).is_err());
    }
}
