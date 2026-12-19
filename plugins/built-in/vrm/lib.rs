//! Built-in VRM model inspection and VRMA humanoid animation support.
//! One provider supplies independent capabilities; neither asset requires the other.
pub mod animation;
pub mod model;

pub fn secondary_motion_presets() -> &'static [companion_plugin_api::SecondaryMotionPreset] {
    use companion_plugin_api::SecondaryMotionPreset as Preset;
    static PRESETS: [Preset; 2] = [
        Preset {
            id: "org.desktop-companion.vrm.hair",
            name: "VRM Hair",
            stiffness: 0.24,
            damping: 0.42,
            gravity_power: 0.35,
            gravity_direction: [0.0, -1.0, 0.0],
        },
        Preset {
            id: "org.desktop-companion.vrm.accessory",
            name: "VRM Accessory",
            stiffness: 0.2,
            damping: 0.48,
            gravity_power: 0.2,
            gravity_direction: [0.0, -1.0, 0.0],
        },
    ];
    &PRESETS
}
