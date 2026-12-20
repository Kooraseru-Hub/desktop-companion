import bevy_pbr::render::{
    mesh_functions::get_tag,
    mesh_view_bindings::view,
};

@group(constants::MATERIAL_BIND_GROUP) @binding(97)
var<storage, read> desktop_panes: array<vec4<f32>>;

fn inside_pane(point: vec2<f32>, rect: vec4<f32>) -> bool {
    return all(point >= rect.xy) && all(point < rect.zw);
}

fn clip_actor_fragment(position: vec4<f32>, instance_index: u32) {
    let slot = get_tag(instance_index);
    let header = desktop_panes[slot * 2u];
    if header.w == 0.0 {
        return;
    }

    let point = (position.xy - view.viewport.xy) / view.viewport.zw;
    for (var index = u32(header.x); index < u32(header.y); index += 1u) {
        if inside_pane(point, desktop_panes[index]) {
            discard;
        }
    }

    let support_rect = desktop_panes[slot * 2u + 1u];
    if inside_pane(point, support_rect) {
        let ndc = vec2<f32>(point.x * 2.0 - 1.0, 1.0 - point.y * 2.0);
        let view_position = view.view_from_clip * vec4<f32>(ndc, position.z, 1.0);
        if -view_position.z / view_position.w > header.z {
            discard;
        }
    }
}
