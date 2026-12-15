# Virtual Character Asset

A Virtual Character Asset contains one optional model and an ordered list of clips. At least one must be present. A model can contain many mesh instances, primitives, skins, and materials. Each clip targets named humanoid bones and can be loaded independently of a model.

The asset types, shared validation, and two encoders live in [virtual-character-asset](../../../source/api/asset/lib.rs). The crate owns the data contract and has no engine or external-format dependency.

## Records and references

The root record has an optional `model` and a required `clips` list. The shared Rust records define the exact lower-camel-case field names, types, and optional fields. Writers omit absent optional fields and retain required empty lists. All model references are zero-based indices into the enclosing model's ordered tables. Optional references are absent when unused.

| Record | Contents |
| --- | --- |
| [Model and node](../../../source/api/asset/model.rs) | The model provides nodes, meshes, skins, materials, textures, humanoid bindings, expressions, and spring chains. A node has an optional parent and local translation, rotation, and scale. Parentless nodes are roots. Mesh instances may name a skin and override that mesh's default morph weights. First-person visibility annotations belong to the node. |
| Mesh and primitive | A mesh has an ordered list of primitives and default morph weights. Primitives have positions, topology, optional indices, optional normals, tangents, colors, ordered UV sets, optional paired joint and weight streams, and optional material and morph data. Absent indices use vertex order. Morph deltas are in vertex order. A mesh's morph slot has the same index across all its primitives. |
| Skin and humanoid binding | A skin lists joint nodes paired with inverse bind matrices. Vertex joint indices address that skin's palette. Each humanoid binding maps one named bone to one node. The node hierarchy supplies the skeleton and the asset can include non-humanoid joints. |
| Material and texture | Material fields carry base color, emissive, alpha mode, sidedness, normal scale, and unlit, physically based, or toon shading parameters. Texture bindings select a texture and UV set and specify UV scale, rotation, and offset. Textures carry embedded PNG or JPEG bytes and filter and wrap modes. The material slot determines the color interpretation. |
| Expression and spring chain | A named expression has weighted bindings to a mesh instance's morph slots. A spring chain records joint nodes, optional tail nodes, and existing spring parameters. The runtime may use the same extrapolated-tail rule as the source loader when a tail is omitted. These records describe asset data. Activating a solver or expression is a runtime decision. |
| [Clip and track](../../../source/api/asset/lib.rs) | A clip has an asset-local unique ID, display name, duration, shared timeline in seconds, optional authored heading in degrees, and an ordered list of tracks. Each track supplies either quaternion deltas for one humanoid bone or normalized hip offsets. No model-local references occur in a clip. |

Model geometry uses meters with a right-handed basis, positive Y up and positive Z forward. Matrices are column-major. Node TRS composes as translation × rotation × scale. Quaternions are stored as `[x, y, z, w]`. UV transforms apply scale, then rotation in radians, then offset. Material colors are linear. A skinned primitive provides four palette indices and four weights per vertex.

The timeline starts at zero, increases strictly, and includes the exact duration as its last sample. All tracks use the same timeline. Sampled rotations use shortest-arc quaternion interpolation and hip offsets use linear interpolation, matching the existing native sampler. Offsets are in the canonical humanoid basis, expressed relative to rest hip height. Original authored heading is carried for attribution and tooling. The compiled samples are already forward-facing. Sampling policy such as the VRMA compiler's 60 Hz rate does not constrain timeline spacing on disk.

## Encodings

The field tree supports records, lists, unsigned 32-bit indices and integer fields, finite binary32 numbers, booleans, UTF-8 text, and bytes. Both encoders preserve field values, list order, and image bytes. Record field order has no semantic meaning. No VCA field carries a version.

| Extension | Encoding |
| --- | --- |
| `.vca` | Four signature bytes `56 43 41 00` followed by a single CBOR record. The writer uses definite lengths and deterministic CBOR ordering. Byte payloads use CBOR byte strings. See [RFC 8949](https://www.rfc-editor.org/rfc/rfc8949.html#section-4.2.1). |
| `.vcax` | UTF-8 XML with a `virtualCharacterAsset` root. Each element has one `type` attribute. A `record` has named field elements and a `list` has `item` elements. Scalars use `uint`, `float`, `bool`, `text`, or `bytes`. Floats use decimal text that round-trips to binary32, and bytes use standard padded Base64. The writer uses `utf8` with Base64 if a text value contains an XML-illegal character or carriage return. Element order inside records is immaterial. |

An animation-only XML asset can be as small as this example.

```xml
<virtualCharacterAsset type="record">
  <clips type="list">
    <item type="record">
      <id type="text">idle</id>
      <name type="text">Idle</name>
      <duration type="float">1</duration>
      <times type="list">
        <item type="float">0</item>
        <item type="float">1</item>
      </times>
      <tracks type="list">
        <item type="record">
          <channel type="text">hips</channel>
          <offsets type="list">
            <item type="list">
              <item type="float">0</item>
              <item type="float">0</item>
              <item type="float">0</item>
            </item>
            <item type="list">
              <item type="float">0</item>
              <item type="float">0</item>
              <item type="float">0</item>
            </item>
          </offsets>
        </item>
      </tracks>
    </item>
  </clips>
</virtualCharacterAsset>
```

The readers reject unknown or repeated fields, invalid references, hierarchy cycles, mismatched channel lengths, trailing data, and non-finite numbers. XML readers accept the five predefined XML entities and numeric character references. Documents use no DTD, external entity, processing instruction, namespace, or external asset path. The reference tools cap files at 512 MiB for binary or 1 GiB for XML and check embedded image signatures. The renderer's later image adapter owns full image decoding and upload validation.

Convert between the two native encodings from the repository root. Choose a new output path.

```sh
cargo run --locked --manifest-path source/cargo/Cargo.toml -p virtual-character-asset --bin vca-convert -- input.vca output.vcax
cargo run --locked --manifest-path source/cargo/Cargo.toml -p virtual-character-asset --bin vca-convert -- input.vcax output.vca
```

## Integration checkpoints

1. Review this contract and run independent round-trip and validation tests before changing consumers.
2. Move VRMA compilation and the Unity reference sample pipeline to VCA. Preserve exact samples from corrected clips through offline conversion and relink the existing playlist entries. Verify the Mambo and Zome poses, weighted selection, and foot planting before removing the old motion-file entry points.
3. Adapt VRM 0 and VRM 1 into model records, then feed the existing renderer from those records. Compare framing, skinning, morphs, toon materials and outlines, transparency, and rig bindings against the existing paths. Keep interaction, gaze, and IK in the runtime.
