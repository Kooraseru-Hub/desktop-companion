//! Engine-independent Virtual Character Asset records and native codecs.

mod codec;
mod model;
mod validation;
mod xml;

pub use codec::{Encoding, decode, encode};
pub use model::*;
pub use validation::validate;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Asset {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<Model>,
    pub clips: Vec<Clip>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Clip {
    pub id: String,
    pub name: String,
    pub duration: f32,
    pub times: Vec<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authored_heading_degrees: Option<f32>,
    pub tracks: Vec<SampledTrack>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "channel", rename_all = "camelCase", deny_unknown_fields)]
pub enum SampledTrack {
    Rotation {
        bone: Bone,
        rotations: Vec<[f32; 4]>,
    },
    Hips {
        offsets: Vec<[f32; 3]>,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Bone {
    Hips,
    Spine,
    Chest,
    UpperChest,
    Neck,
    Head,
    LeftEye,
    RightEye,
    Jaw,
    LeftUpperLeg,
    LeftLowerLeg,
    LeftFoot,
    LeftToes,
    RightUpperLeg,
    RightLowerLeg,
    RightFoot,
    RightToes,
    LeftShoulder,
    LeftUpperArm,
    LeftLowerArm,
    LeftHand,
    RightShoulder,
    RightUpperArm,
    RightLowerArm,
    RightHand,
    LeftThumbMetacarpal,
    LeftThumbProximal,
    LeftThumbDistal,
    LeftIndexProximal,
    LeftIndexIntermediate,
    LeftIndexDistal,
    LeftMiddleProximal,
    LeftMiddleIntermediate,
    LeftMiddleDistal,
    LeftRingProximal,
    LeftRingIntermediate,
    LeftRingDistal,
    LeftLittleProximal,
    LeftLittleIntermediate,
    LeftLittleDistal,
    RightThumbMetacarpal,
    RightThumbProximal,
    RightThumbDistal,
    RightIndexProximal,
    RightIndexIntermediate,
    RightIndexDistal,
    RightMiddleProximal,
    RightMiddleIntermediate,
    RightMiddleDistal,
    RightRingProximal,
    RightRingIntermediate,
    RightRingDistal,
    RightLittleProximal,
    RightLittleIntermediate,
    RightLittleDistal,
}

#[cfg(test)]
mod tests {
    use super::Asset;

    #[test]
    fn default_asset_is_empty() {
        let asset = Asset::default();
        assert!(asset.model.is_none());
        assert!(asset.clips.is_empty());
    }
}
