//! Canonical 105-joint policy, variable-length chains, alias validation, and format mapping tables.

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::{HashMap, HashSet};
use std::fmt;

/// High-level semantic category of a canonical joint identifier.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub enum JointCategory {
    Humanoid,
    Facial,
    Hand,
    ExtendedDeformation,
    Appendage,
    AnimationControl,
}

macro_rules! define_canonical_joints {
    ($(($variant:ident, $category:expr)),* $(,)?) => {
        /// All 105 fixed canonical PascalCase identifiers.
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
        pub enum CanonicalJoint {
            $($variant,)*
        }

        impl CanonicalJoint {
            pub const ALL: [Self; 105] = [$(Self::$variant,)*];

            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => stringify!($variant),)*
                }
            }

            pub const fn category(self) -> JointCategory {
                match self {
                    $(Self::$variant => $category,)*
                }
            }

            pub fn from_canonical_str(name: &str) -> Option<Self> {
                match name {
                    $(stringify!($variant) => Some(Self::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

define_canonical_joints!(
    // Humanoid (23)
    (Root, JointCategory::Humanoid),
    (Hips, JointCategory::Humanoid),
    (Spine, JointCategory::Humanoid),
    (Chest, JointCategory::Humanoid),
    (UpperChest, JointCategory::Humanoid),
    (Neck, JointCategory::Humanoid),
    (Head, JointCategory::Humanoid),
    (LeftShoulder, JointCategory::Humanoid),
    (RightShoulder, JointCategory::Humanoid),
    (LeftUpperArm, JointCategory::Humanoid),
    (RightUpperArm, JointCategory::Humanoid),
    (LeftLowerArm, JointCategory::Humanoid),
    (RightLowerArm, JointCategory::Humanoid),
    (LeftHand, JointCategory::Humanoid),
    (RightHand, JointCategory::Humanoid),
    (LeftUpperLeg, JointCategory::Humanoid),
    (RightUpperLeg, JointCategory::Humanoid),
    (LeftLowerLeg, JointCategory::Humanoid),
    (RightLowerLeg, JointCategory::Humanoid),
    (LeftFoot, JointCategory::Humanoid),
    (RightFoot, JointCategory::Humanoid),
    (LeftToes, JointCategory::Humanoid),
    (RightToes, JointCategory::Humanoid),
    // Facial (3)
    (Jaw, JointCategory::Facial),
    (LeftEye, JointCategory::Facial),
    (RightEye, JointCategory::Facial),
    // Hand (30)
    (LeftThumbMetacarpal, JointCategory::Hand),
    (LeftThumbProximal, JointCategory::Hand),
    (LeftThumbDistal, JointCategory::Hand),
    (LeftIndexProximal, JointCategory::Hand),
    (LeftIndexIntermediate, JointCategory::Hand),
    (LeftIndexDistal, JointCategory::Hand),
    (LeftMiddleProximal, JointCategory::Hand),
    (LeftMiddleIntermediate, JointCategory::Hand),
    (LeftMiddleDistal, JointCategory::Hand),
    (LeftRingProximal, JointCategory::Hand),
    (LeftRingIntermediate, JointCategory::Hand),
    (LeftRingDistal, JointCategory::Hand),
    (LeftLittleProximal, JointCategory::Hand),
    (LeftLittleIntermediate, JointCategory::Hand),
    (LeftLittleDistal, JointCategory::Hand),
    (RightThumbMetacarpal, JointCategory::Hand),
    (RightThumbProximal, JointCategory::Hand),
    (RightThumbDistal, JointCategory::Hand),
    (RightIndexProximal, JointCategory::Hand),
    (RightIndexIntermediate, JointCategory::Hand),
    (RightIndexDistal, JointCategory::Hand),
    (RightMiddleProximal, JointCategory::Hand),
    (RightMiddleIntermediate, JointCategory::Hand),
    (RightMiddleDistal, JointCategory::Hand),
    (RightRingProximal, JointCategory::Hand),
    (RightRingIntermediate, JointCategory::Hand),
    (RightRingDistal, JointCategory::Hand),
    (RightLittleProximal, JointCategory::Hand),
    (RightLittleIntermediate, JointCategory::Hand),
    (RightLittleDistal, JointCategory::Hand),
    // Extended deformation (20)
    (LeftUpperArmTwist, JointCategory::ExtendedDeformation),
    (RightUpperArmTwist, JointCategory::ExtendedDeformation),
    (LeftLowerArmTwist, JointCategory::ExtendedDeformation),
    (RightLowerArmTwist, JointCategory::ExtendedDeformation),
    (LeftUpperLegTwist, JointCategory::ExtendedDeformation),
    (RightUpperLegTwist, JointCategory::ExtendedDeformation),
    (LeftLowerLegTwist, JointCategory::ExtendedDeformation),
    (RightLowerLegTwist, JointCategory::ExtendedDeformation),
    (LeftIndexMetacarpal, JointCategory::ExtendedDeformation),
    (RightIndexMetacarpal, JointCategory::ExtendedDeformation),
    (LeftMiddleMetacarpal, JointCategory::ExtendedDeformation),
    (RightMiddleMetacarpal, JointCategory::ExtendedDeformation),
    (LeftRingMetacarpal, JointCategory::ExtendedDeformation),
    (RightRingMetacarpal, JointCategory::ExtendedDeformation),
    (LeftLittleMetacarpal, JointCategory::ExtendedDeformation),
    (RightLittleMetacarpal, JointCategory::ExtendedDeformation),
    (LeftScapula, JointCategory::ExtendedDeformation),
    (RightScapula, JointCategory::ExtendedDeformation),
    (LeftBreast, JointCategory::ExtendedDeformation),
    (RightBreast, JointCategory::ExtendedDeformation),
    // Appendage (14)
    (Tail, JointCategory::Appendage),
    (TailTip, JointCategory::Appendage),
    (LeftEar, JointCategory::Appendage),
    (RightEar, JointCategory::Appendage),
    (LeftEarTip, JointCategory::Appendage),
    (RightEarTip, JointCategory::Appendage),
    (LeftWing, JointCategory::Appendage),
    (RightWing, JointCategory::Appendage),
    (LeftWingTip, JointCategory::Appendage),
    (RightWingTip, JointCategory::Appendage),
    (LeftHorn, JointCategory::Appendage),
    (RightHorn, JointCategory::Appendage),
    (LeftHornTip, JointCategory::Appendage),
    (RightHornTip, JointCategory::Appendage),
    // Animation control (15)
    (Center, JointCategory::AnimationControl),
    (Groove, JointCategory::AnimationControl),
    (LookTarget, JointCategory::AnimationControl),
    (HeadIK, JointCategory::AnimationControl),
    (HipsIK, JointCategory::AnimationControl),
    (LeftHandIK, JointCategory::AnimationControl),
    (RightHandIK, JointCategory::AnimationControl),
    (LeftFootIK, JointCategory::AnimationControl),
    (RightFootIK, JointCategory::AnimationControl),
    (LeftToeIK, JointCategory::AnimationControl),
    (RightToeIK, JointCategory::AnimationControl),
    (LeftElbowPole, JointCategory::AnimationControl),
    (RightElbowPole, JointCategory::AnimationControl),
    (LeftKneePole, JointCategory::AnimationControl),
    (RightKneePole, JointCategory::AnimationControl),
);

impl CanonicalJoint {
    /// Resolves a standardized alias (e.g. `Pelvis` -> `Hips`, `LeftPinkyProximal` -> `LeftLittleProximal`).
    pub fn from_standard_alias(alias: &str) -> Option<Self> {
        use CanonicalJoint::*;
        Some(match alias {
            "RootBone" | "SkeletonRoot" => Root,
            "Pelvis" => Hips,
            "LowerSpine" | "LowerTorso" => Spine,
            "Thorax" => Chest,
            "UpperTorso" => UpperChest,
            "Cervical" => Neck,
            "Skull" | "Cranium" => Head,
            "LeftClavicle" | "LeftCollarbone" => LeftShoulder,
            "RightClavicle" | "RightCollarbone" => RightShoulder,
            "LeftHumerus" => LeftUpperArm,
            "RightHumerus" => RightUpperArm,
            "LeftForearm" => LeftLowerArm,
            "RightForearm" => RightLowerArm,
            "LeftThigh" | "LeftFemur" => LeftUpperLeg,
            "RightThigh" | "RightFemur" => RightUpperLeg,
            "LeftShin" | "LeftCalf" => LeftLowerLeg,
            "RightShin" | "RightCalf" => RightLowerLeg,
            "LeftToeBase" => LeftToes,
            "RightToeBase" => RightToes,
            "Mandible" => Jaw,
            "LeftEyeball" => LeftEye,
            "RightEyeball" => RightEye,
            "LeftThumbBase" => LeftThumbMetacarpal,
            "RightThumbBase" => RightThumbMetacarpal,
            "LeftPinkyProximal" => LeftLittleProximal,
            "LeftPinkyIntermediate" => LeftLittleIntermediate,
            "LeftPinkyDistal" => LeftLittleDistal,
            "RightPinkyProximal" => RightLittleProximal,
            "RightPinkyIntermediate" => RightLittleIntermediate,
            "RightPinkyDistal" => RightLittleDistal,
            "LeftHumerusTwist" => LeftUpperArmTwist,
            "RightHumerusTwist" => RightUpperArmTwist,
            "LeftForearmTwist" => LeftLowerArmTwist,
            "RightForearmTwist" => RightLowerArmTwist,
            "LeftThighTwist" => LeftUpperLegTwist,
            "RightThighTwist" => RightUpperLegTwist,
            "LeftShinTwist" | "LeftCalfTwist" => LeftLowerLegTwist,
            "RightShinTwist" | "RightCalfTwist" => RightLowerLegTwist,
            "LeftPinkyMetacarpal" => LeftLittleMetacarpal,
            "RightPinkyMetacarpal" => RightLittleMetacarpal,
            "LeftShoulderBlade" => LeftScapula,
            "RightShoulderBlade" => RightScapula,
            "TailBase" => Tail,
            "TailEnd" => TailTip,
            "LeftEarBase" => LeftEar,
            "RightEarBase" => RightEar,
            "LeftEarEnd" => LeftEarTip,
            "RightEarEnd" => RightEarTip,
            "LeftWingBase" => LeftWing,
            "RightWingBase" => RightWing,
            "LeftWingEnd" => LeftWingTip,
            "RightWingEnd" => RightWingTip,
            "LeftHornBase" => LeftHorn,
            "RightHornBase" => RightHorn,
            "LeftHornEnd" => LeftHornTip,
            "RightHornEnd" => RightHornTip,
            "GazeTarget" => LookTarget,
            "HeadTarget" => HeadIK,
            "HipsTarget" => HipsIK,
            "LeftHandTarget" => LeftHandIK,
            "RightHandTarget" => RightHandIK,
            "LeftFootTarget" => LeftFootIK,
            "RightFootTarget" => RightFootIK,
            "LeftToeTarget" => LeftToeIK,
            "RightToeTarget" => RightToeIK,
            "LeftElbowPoleTarget" => LeftElbowPole,
            "RightElbowPoleTarget" => RightElbowPole,
            "LeftKneePoleTarget" => LeftKneePole,
            "RightKneePoleTarget" => RightKneePole,
            _ => return None,
        })
    }

    pub const fn is_baseline_humanoid(self) -> bool {
        matches!(
            self.category(),
            JointCategory::Humanoid | JointCategory::Facial | JointCategory::Hand
        )
    }

    pub const fn is_optional_deformation_or_appendage(self) -> bool {
        matches!(
            self.category(),
            JointCategory::ExtendedDeformation | JointCategory::Appendage
        )
    }

    pub const fn is_animation_control(self) -> bool {
        matches!(self.category(), JointCategory::AnimationControl)
    }
}

/// Standardized variable-length chain prefixes (expanded bilateral forms).
pub const STANDARD_CHAIN_BASES: [&str; 20] = [
    "Spine",
    "Neck",
    "Tail",
    "LeftEar",
    "RightEar",
    "LeftWing",
    "RightWing",
    "LeftHorn",
    "RightHorn",
    "LeftUpperArmTwist",
    "RightUpperArmTwist",
    "LeftLowerArmTwist",
    "RightLowerArmTwist",
    "LeftUpperLegTwist",
    "RightUpperLegTwist",
    "LeftLowerLegTwist",
    "RightLowerLegTwist",
    "Hair",
    "Clothing",
    "Accessory",
];

/// Additional standardized variable-length chain prefixes (`Tentacle`, `{Side}Antenna`).
pub const EXTRA_CHAIN_BASES: [&str; 3] = ["Tentacle", "LeftAntenna", "RightAntenna"];

/// Resolved joint identity: canonical fixed identifier, variable-length chain segment, or custom identifier.
///
/// Serialization always emits the resolved canonical, chain, or custom identifier (never an alias).
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub enum JointId {
    Canonical(CanonicalJoint),
    Chain {
        base: String,
        instance: Option<String>,
        index: u32,
    },
    Custom(String),
}

impl JointId {
    /// Parses a resolved identifier string (resolving standardized aliases when present).
    pub fn parse(raw: &str) -> Result<Self> {
        let trimmed = raw.trim();
        ensure!(!trimmed.is_empty(), "joint identifier cannot be empty");

        if let Some(canonical) = CanonicalJoint::from_canonical_str(trimmed) {
            return Ok(Self::Canonical(canonical));
        }
        if let Some(canonical) = CanonicalJoint::from_standard_alias(trimmed) {
            return Ok(Self::Canonical(canonical));
        }

        if let Some(chain) = parse_chain(trimmed)? {
            return Ok(chain);
        }

        Ok(Self::Custom(trimmed.to_owned()))
    }

    /// Parses a user-supplied string through an alias registry before resolving to `JointId`.
    pub fn resolve_with_aliases(raw: &str, aliases: &AliasRegistry) -> Result<Self> {
        aliases.resolve(raw)
    }

    pub fn is_standardized_chain_base(base: &str) -> bool {
        STANDARD_CHAIN_BASES.contains(&base) || EXTRA_CHAIN_BASES.contains(&base)
    }
}

impl fmt::Display for JointId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Canonical(c) => f.write_str(c.as_str()),
            Self::Chain {
                base,
                instance: None,
                index,
            } => write!(f, "{base}.{index}"),
            Self::Chain {
                base,
                instance: Some(instance),
                index,
            } => write!(f, "{base}.{instance}.{index}"),
            Self::Custom(name) => f.write_str(name),
        }
    }
}

impl Serialize for JointId {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for JointId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::parse(&s).map_err(serde::de::Error::custom)
    }
}

fn parse_chain_index(segment: &str) -> Option<u32> {
    if segment.is_empty() || (segment.len() > 1 && segment.starts_with('0')) {
        return None;
    }
    if !segment.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    segment.parse::<u32>().ok()
}

fn parse_chain(raw: &str) -> Result<Option<JointId>> {
    if !raw.contains('.') {
        return Ok(None);
    }
    let parts: Vec<&str> = raw.split('.').collect();
    match parts.as_slice() {
        [base, idx_str] => {
            ensure!(!base.is_empty(), "chain base cannot be empty in '{raw}'");
            let index = parse_chain_index(idx_str)
                .with_context(|| format!("invalid zero-based chain index in '{raw}'"))?;
            Ok(Some(JointId::Chain {
                base: (*base).to_owned(),
                instance: None,
                index,
            }))
        }
        [base, instance, idx_str] => {
            ensure!(!base.is_empty(), "chain base cannot be empty in '{raw}'");
            ensure!(
                !instance.is_empty() && !instance.contains('.'),
                "invalid chain instance in '{raw}'"
            );
            let index = parse_chain_index(idx_str)
                .with_context(|| format!("invalid zero-based chain index in '{raw}'"))?;
            Ok(Some(JointId::Chain {
                base: (*base).to_owned(),
                instance: Some((*instance).to_owned()),
                index,
            }))
        }
        _ => bail!("invalid chain identifier '{raw}': expected {{Chain}}[.{{Instance}}].{{Index}}"),
    }
}

/// Validated registry of user-defined aliases (global or per-model overrides).
///
/// Enforces:
/// - No collisions with reserved canonical identifiers or standardized aliases.
/// - No ambiguous mappings (one alias pointing to different targets).
/// - No circular references.
#[derive(Clone, Debug, Default)]
pub struct AliasRegistry {
    aliases: HashMap<String, String>,
}

impl AliasRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts and validates an alias -> target mapping.
    pub fn insert(&mut self, alias: impl Into<String>, target: impl Into<String>) -> Result<()> {
        let alias = alias.into();
        let target = target.into();
        let alias_trimmed = alias.trim();
        let target_trimmed = target.trim();
        ensure!(!alias_trimmed.is_empty(), "alias name cannot be empty");
        ensure!(!target_trimmed.is_empty(), "alias target cannot be empty");
        ensure!(
            CanonicalJoint::from_canonical_str(alias_trimmed).is_none(),
            "alias '{alias_trimmed}' collides with a reserved canonical identifier"
        );
        ensure!(
            CanonicalJoint::from_standard_alias(alias_trimmed).is_none(),
            "alias '{alias_trimmed}' collides with a reserved standardized alias"
        );
        if let Some(existing) = self.aliases.get(alias_trimmed) {
            ensure!(
                existing == target_trimmed,
                "ambiguous alias '{alias_trimmed}': already maps to '{existing}', cannot remap to '{target_trimmed}'"
            );
            return Ok(());
        }
        // Check for circular reference before committing.
        let mut current = target_trimmed;
        let mut visited = HashSet::new();
        visited.insert(alias_trimmed.to_owned());
        while let Some(next) = self.aliases.get(current) {
            if !visited.insert(current.to_owned()) {
                bail!("circular alias reference involving '{alias_trimmed}'");
            }
            current = next.as_str();
        }
        if current == alias_trimmed {
            bail!("circular alias reference involving '{alias_trimmed}'");
        }
        self.aliases
            .insert(alias_trimmed.to_owned(), target_trimmed.to_owned());
        Ok(())
    }

    /// Resolves a joint identifier or alias into its final `JointId`.
    pub fn resolve(&self, name: &str) -> Result<JointId> {
        let mut current = name.trim();
        let mut visited = HashSet::new();
        while let Some(next) = self.aliases.get(current) {
            if !visited.insert(current.to_owned()) {
                bail!("circular alias reference at '{current}'");
            }
            current = next.as_str();
        }
        JointId::parse(current)
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NormalizationRules {
    #[serde(default)]
    pub fold_full_width_digits: bool,
    #[serde(default = "default_true")]
    pub trim_whitespace: bool,
    #[serde(default)]
    pub case_insensitive: bool,
}

const fn default_true() -> bool {
    true
}

impl NormalizationRules {
    pub fn normalize(&self, input: &str) -> String {
        let s = if self.trim_whitespace {
            input.trim()
        } else {
            input
        };
        let mut out = String::with_capacity(s.len());
        for ch in s.chars() {
            let mapped = if self.fold_full_width_digits && ('０'..='９').contains(&ch) {
                char::from_u32(ch as u32 - '０' as u32 + '0' as u32).unwrap_or(ch)
            } else {
                ch
            };
            if self.case_insensitive {
                for lower in mapped.to_lowercase() {
                    out.push(lower);
                }
            } else {
                out.push(mapped);
            }
        }
        out
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct RawMappingTable {
    #[serde(rename = "$schema", default)]
    schema: Option<String>,
    format: String,
    version: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    normalization: NormalizationRules,
    mappings: HashMap<String, String>,
    #[serde(default)]
    controls: HashMap<String, String>,
    #[serde(default)]
    aliases: HashMap<String, String>,
}

/// Validated, format-agnostic mapping table loaded from a plugin's `joints.json`.
#[derive(Clone, Debug)]
pub struct MappingTable {
    pub format: String,
    pub version: String,
    pub normalization: NormalizationRules,
    mappings: HashMap<String, JointId>,
    controls: HashMap<String, JointId>,
}

impl MappingTable {
    /// Parses and validates a JSON mapping table conforming to `joint-mapping.schema.json`.
    pub fn from_json_str(json: &str) -> Result<Self> {
        let raw: RawMappingTable =
            serde_json::from_str(json).context("parsing joint mapping table JSON")?;
        ensure!(
            !raw.format.trim().is_empty(),
            "mapping table format cannot be empty"
        );
        ensure!(
            !raw.version.trim().is_empty(),
            "mapping table version cannot be empty"
        );

        let mut aliases = AliasRegistry::new();
        for (alias, target) in &raw.aliases {
            aliases
                .insert(alias.clone(), target.clone())
                .with_context(|| format!("invalid alias in {} mapping table", raw.format))?;
        }

        let mut mappings = HashMap::with_capacity(raw.mappings.len());
        for (source, target) in &raw.mappings {
            let key = raw.normalization.normalize(source);
            let resolved = aliases
                .resolve(target)
                .with_context(|| format!("invalid mapping target '{target}' for '{source}'"))?;
            if let Some(prev) = mappings.insert(key.clone(), resolved.clone()) {
                ensure!(
                    prev == resolved,
                    "ambiguous normalized bone mapping for '{source}' ('{key}'): '{prev}' vs '{resolved}'"
                );
            }
        }

        let mut controls = HashMap::with_capacity(raw.controls.len());
        for (source, target) in &raw.controls {
            let key = raw.normalization.normalize(source);
            let resolved = aliases
                .resolve(target)
                .with_context(|| format!("invalid control target '{target}' for '{source}'"))?;
            if let Some(prev) = controls.insert(key.clone(), resolved.clone()) {
                ensure!(
                    prev == resolved,
                    "ambiguous normalized control mapping for '{source}' ('{key}'): '{prev}' vs '{resolved}'"
                );
            }
        }

        Ok(Self {
            format: raw.format,
            version: raw.version,
            normalization: raw.normalization,
            mappings,
            controls,
        })
    }

    pub fn resolve_bone(&self, source_name: &str) -> Option<&JointId> {
        let key = self.normalization.normalize(source_name);
        self.mappings.get(&key)
    }

    pub fn resolve_control(&self, source_name: &str) -> Option<&JointId> {
        let key = self.normalization.normalize(source_name);
        self.controls.get(&key)
    }

    pub fn bone_count(&self) -> usize {
        self.mappings.len()
    }

    pub fn control_count(&self) -> usize {
        self.controls.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_joint_counts_match_specification() {
        assert_eq!(CanonicalJoint::ALL.len(), 105);
        let baseline = CanonicalJoint::ALL
            .iter()
            .filter(|j| j.is_baseline_humanoid())
            .count();
        let optional = CanonicalJoint::ALL
            .iter()
            .filter(|j| j.is_optional_deformation_or_appendage())
            .count();
        let controls = CanonicalJoint::ALL
            .iter()
            .filter(|j| j.is_animation_control())
            .count();
        assert_eq!(baseline, 56);
        assert_eq!(optional, 34);
        assert_eq!(controls, 15);
    }

    #[test]
    fn variable_chains_preserve_distinct_instance_and_base_identities() {
        let base_tail = JointId::parse("Tail").unwrap();
        let default_seg0 = JointId::parse("Tail.0").unwrap();
        let explicit_num0 = JointId::parse("Tail.0.0").unwrap();
        let named_twin = JointId::parse("Hair.LeftTwin.2").unwrap();
        let custom_chain = JointId::parse("Ribbon.Side.0").unwrap();

        assert_ne!(base_tail, default_seg0);
        assert_ne!(default_seg0, explicit_num0);
        assert_eq!(default_seg0.to_string(), "Tail.0");
        assert_eq!(explicit_num0.to_string(), "Tail.0.0");
        assert_eq!(named_twin.to_string(), "Hair.LeftTwin.2");
        assert_eq!(custom_chain.to_string(), "Ribbon.Side.0");

        assert!(JointId::parse("Hair.-1").is_err());
        assert!(JointId::parse("Hair.01").is_err());
        assert!(JointId::parse("Hair.A.B.0").is_err());
    }

    #[test]
    fn alias_validation_rejects_cycles_ambiguity_and_reserved_collisions() {
        let mut reg = AliasRegistry::new();
        assert!(reg.insert("Hips", "Root").is_err());
        assert!(reg.insert("Pelvis", "Hips").is_err());

        reg.insert("MyHip", "Pelvis").unwrap();
        assert_eq!(
            reg.resolve("MyHip").unwrap(),
            JointId::Canonical(CanonicalJoint::Hips)
        );
        assert!(reg.insert("MyHip", "Root").is_err());

        reg.insert("AliasA", "AliasB").unwrap();
        assert!(reg.insert("AliasB", "AliasA").is_err());
    }

    #[test]
    fn serialization_writes_resolved_canonical_or_custom_identifiers_never_aliases() {
        let mut reg = AliasRegistry::new();
        reg.insert("CustomPinky", "LeftPinkyProximal").unwrap();
        let resolved = reg.resolve("CustomPinky").unwrap();
        let json = serde_json::to_string(&resolved).unwrap();
        assert_eq!(json, "\"LeftLittleProximal\"");
    }
}
