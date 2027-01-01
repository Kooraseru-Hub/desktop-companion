use virtual_character_asset::*;

const IDENTITY: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

fn node() -> Node {
    Node {
        name: None,
        parent: None,
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
        mesh: None,
        skin: None,
        first_person: None,
        morph_weights: None,
        evaluation: None,
    }
}

fn clip() -> Clip {
    Clip {
        id: "walk".into(),
        name: " <Walk & Look> ✓ ".into(),
        duration: 1.0,
        times: vec![0.0, 0.61, 1.0],
        authored_heading_degrees: Some(-89.0),
        tracks: vec![
            SampledTrack::Rotation {
                bone: Bone::LeftFoot,
                rotations: vec![[0.0, -0.0, 0.0, 1.0]; 3],
            },
            SampledTrack::Hips {
                offsets: vec![[0.0, 1.0e-20, f32::from_bits(1)]; 3],
            },
        ],
    }
}

fn model() -> Model {
    Model {
        nodes: vec![
            Node {
                name: Some("mesh\r\n\0node".into()),
                mesh: Some(0),
                skin: Some(0),
                first_person: Some(FirstPerson::Auto),
                morph_weights: Some(vec![0.2]),
                ..node()
            },
            Node {
                parent: Some(0),
                ..node()
            },
        ],
        meshes: vec![Mesh {
            primitives: vec![Primitive {
                topology: Topology::Triangles,
                positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
                indices: Some(vec![0, 1, 2]),
                normals: None,
                tangents: None,
                tex_coords: vec![vec![[0.0, 1.0]; 3]],
                colors: None,
                joints: Some(vec![[0, 0, 0, 0]; 3]),
                weights: Some(vec![[1., 0., 0., 0.]; 3]),
                material: Some(0),
                morph_targets: vec![MorphTarget {
                    positions: Some(vec![[0.0, -0.1, 0.0]; 3]),
                    normals: None,
                    tangents: None,
                }],
            }],
            morph_weights: vec![0.0],
        }],
        skins: vec![Skin {
            joints: vec![1],
            inverse_bind_matrices: vec![IDENTITY],
        }],
        materials: vec![Material {
            base_color: [1.0; 4],
            emissive: [0.0; 3],
            alpha: Alpha::Mask { cutoff: 0.5 },
            double_sided: true,
            base_color_texture: Some(TextureBinding {
                texture: 0,
                tex_coord: 0,
                offset: [0.0; 2],
                scale: [1.0; 2],
                rotation: 0.0,
            }),
            emissive_texture: None,
            normal_texture: None,
            normal_scale: 1.0,
            shading: Shading::PhysicallyBased(Pbr {
                metallic: 0.0,
                roughness: 0.9,
                metallic_roughness_texture: None,
                occlusion_texture: None,
                occlusion_strength: 1.0,
            }),
        }],
        textures: vec![Texture {
            format: ImageFormat::Png,
            bytes: include_bytes!("../../../../content/icons/icon.png").to_vec(),
            sampler: Sampler {
                wrap_u: Wrap::ClampToEdge,
                wrap_v: Wrap::Repeat,
                mag_filter: Filter::Linear,
                min_filter: Filter::Nearest,
                mip_filter: Some(Filter::Linear),
            },
        }],
        humanoid: vec![BoneBinding {
            bone: Bone::Hips,
            node: 1,
        }],
        expressions: vec![Expression {
            name: "blink".into(),
            morphs: vec![MorphBinding {
                node: 0,
                target: 0,
                weight: 0.75,
            }],
        }],
        spring_chains: vec![SpringChain {
            joints: vec![SpringJoint {
                node: 1,
                tail_node: None,
                stiffness: 1.0,
                gravity_power: 0.3,
                gravity_direction: [0.0, -1.0, 0.0],
                drag: 0.4,
                hit_radius: 0.01,
            }],
        }],
        append_constraints: vec![],
        physics: None,
    }
}

#[test]
fn model_motion_and_combined_assets_round_trip_in_both_directions() {
    let mut toon_model = model();
    toon_model.materials[0].shading = Shading::Toon(Box::new(Toon {
        shade_color: [0.3; 3],
        shading_shift: 0.2,
        shading_toony: 0.8,
        light_color: [1.0; 3],
        light_direction: [0.0, 1.0, 0.0],
        gi_equalization: 0.9,
        matcap_factor: [1.0; 3],
        rim_color: [0.4; 3],
        rim_fresnel_power: 2.0,
        rim_lift: 0.0,
        rim_lighting_mix: 0.5,
        outline: Some(Outline {
            space: OutlineSpace::World,
            width: 0.03,
            color: [0.1; 3],
        }),
        shade_texture: None,
        shading_shift_texture: None,
        matcap_texture: None,
        rim_texture: None,
    }));
    let mut physics_model = model();
    physics_model.physics = Some(PhysicsMetadata {
        version: 1,
        rigid_bodies: vec![
            RigidBodyDefinition {
                source_index: 0,
                name: "Head".into(),
                name_en: "head".into(),
                node: Some(1),
                group: 0,
                non_collision_mask: 0b0001,
                shape: RigidShape::Sphere,
                size: [0.1, 0.0, 0.0],
                position: [0.0, 1.5, 0.0],
                rotation: [0.0; 3],
                mass: 0.0,
                linear_damping: 0.0,
                angular_damping: 0.0,
                restitution: 0.0,
                friction: 0.5,
                mode: RigidBodyMode::FollowBone,
            },
            RigidBodyDefinition {
                source_index: 1,
                name: "Hair".into(),
                name_en: "hair".into(),
                node: Some(1),
                group: 1,
                non_collision_mask: 0b0010,
                shape: RigidShape::Capsule,
                size: [0.04, 0.2, 0.0],
                position: [0.0, 1.3, 0.0],
                rotation: [0.0; 3],
                mass: 0.5,
                linear_damping: 0.5,
                angular_damping: 0.5,
                restitution: 0.0,
                friction: 0.5,
                mode: RigidBodyMode::PhysicsWithBonePosition,
            },
        ],
        joints: vec![PhysicsJointDefinition {
            source_index: 0,
            name: "HairJ".into(),
            name_en: "hair_j".into(),
            kind: PhysicsJointKind::Spring6Dof,
            body_a: 0,
            body_b: 1,
            position: [0.0, 1.4, 0.0],
            rotation: [0.0; 3],
            linear_lower: [0.0; 3],
            linear_upper: [0.0; 3],
            angular_lower: [-0.2; 3],
            angular_upper: [0.2; 3],
            linear_spring: [0.0; 3],
            angular_spring: [10.0; 3],
        }],
        unsupported: vec![UnsupportedPhysicsDefinition {
            source_index: 0,
            kind: UnsupportedPhysicsKind::SoftBody,
            name: "Cloth".into(),
            reason: "Not yet supported".into(),
        }],
    });
    for asset in [
        Asset {
            model: Some(model()),
            clips: vec![],
        },
        Asset {
            model: Some(physics_model),
            clips: vec![],
        },
        Asset {
            model: None,
            clips: vec![clip()],
        },
        Asset {
            model: Some(toon_model),
            clips: vec![clip()],
        },
    ] {
        for (first, second) in [
            (Encoding::Binary, Encoding::Xml),
            (Encoding::Xml, Encoding::Binary),
        ] {
            let original = encode(&asset, first).unwrap();
            let decoded = decode(&original, first).unwrap();
            assert_eq!(decoded, asset);
            let converted = decode(&encode(&decoded, second).unwrap(), second).unwrap();
            assert_eq!(converted, asset);
            // Deterministic bytes also detect changes to signed zero that PartialEq ignores.
            assert_eq!(encode(&converted, first).unwrap(), original);
        }
    }
}

#[test]
fn invalid_relationships_fail_before_writing_either_encoding() {
    let base = Asset {
        model: Some(model()),
        clips: vec![clip()],
    };
    let mutations: [fn(&mut Asset); 7] = [
        |asset| asset.model.as_mut().unwrap().nodes[0].parent = Some(1),
        |asset| asset.model.as_mut().unwrap().skins[0].joints[0] = 50,
        |asset| asset.model.as_mut().unwrap().meshes[0].primitives[0].material = Some(2),
        |asset| asset.model.as_mut().unwrap().expressions[0].morphs[0].target = 20,
        |asset| asset.clips[0].times[1] = 1.0,
        |asset| asset.clips.push(asset.clips[0].clone()),
        |asset| asset.model.as_mut().unwrap().nodes[0].translation[0] = f32::INFINITY,
    ];
    for mutate in mutations {
        let mut invalid = base.clone();
        mutate(&mut invalid);
        assert!(validate(&invalid).is_err());
        for encoding in [Encoding::Binary, Encoding::Xml] {
            assert!(encode(&invalid, encoding).is_err());
        }
    }
}

#[test]
fn codecs_reject_unknown_fields_duplicate_fields_and_malformed_documents() {
    let asset = Asset {
        model: None,
        clips: vec![clip()],
    };
    let native = String::from_utf8(encode(&asset, Encoding::Xml).unwrap()).unwrap();
    for invalid in [
        format!("<!DOCTYPE virtualCharacterAsset SYSTEM 'test'>\n{native}"),
        native.replace(
            "</virtualCharacterAsset>",
            "<version type=\"uint\">1</version></virtualCharacterAsset>",
        ),
        native.replace(
            "</virtualCharacterAsset>",
            "<clips type=\"list\"/></virtualCharacterAsset>",
        ),
        native.replace("✓", "&external;"),
        native.replace("0.61", "NaN"),
    ] {
        assert!(
            decode(invalid.as_bytes(), Encoding::Xml).is_err(),
            "{invalid}"
        );
    }
    let mut native = encode(&asset, Encoding::Binary).unwrap();
    native.push(0xff);
    assert!(decode(&native, Encoding::Binary).is_err());
    assert!(decode(b"VCA\0\xa2\x65clips\x80\x65clips\x80", Encoding::Binary).is_err());
}
