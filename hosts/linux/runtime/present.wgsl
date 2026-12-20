@group(0) @binding(0) var avatar: texture_2d<f32>;
@group(0) @binding(1) var avatar_sampler: sampler;
struct PresentationRect { destination: vec4<f32>, source: vec4<f32> }
@group(0) @binding(2) var<uniform> rectangle: PresentationRect;
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) source_uv: vec2<f32>,
}
struct WindowPanes { count: u32, foreground_fraction: f32, surface_size: vec2<f32>, rects: array<vec4<f32>> }
@group(0) @binding(3) var<storage, read> panes: WindowPanes;
@vertex fn vertex(@builtin(vertex_index) index: u32) -> VertexOutput {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    var out: VertexOutput;
    let point = rectangle.destination.xy + uv * rectangle.destination.zw;
    out.position = vec4<f32>(point.x * 2.0 - 1.0, 1.0 - point.y * 2.0, 0.0, 1.0);
    out.uv = uv;
    out.source_uv = rectangle.source.xy + uv * rectangle.source.zw;
    return out;
}
@fragment fn fragment(input: VertexOutput) -> @location(0) vec4<f32> {
    if any(input.uv > vec2<f32>(1.0)) { discard; }
    let point = input.position.xy / panes.surface_size;
    for (var index = 0u; index < panes.count; index += 1u) {
        let rect = panes.rects[index];
        if all(point >= rect.xy) && all(point <= rect.xy + rect.zw)
            && input.uv.y < 1.0 - panes.foreground_fraction { discard; }
    }
    // Texture sampling decodes sRGB before undoing MSAA's linear premultiplication.
    // Wayland then needs premultiplied ENCODED channels in the non-sRGB swapchain.
    let pixel = textureSample(avatar, avatar_sampler, input.source_uv);
    let alpha = clamp(pixel.a, 0.0, 1.0);
    if alpha < 0.00001 { return vec4<f32>(0.0); }
    let rgb = clamp(pixel.rgb / alpha, vec3<f32>(0.0), vec3<f32>(1.0));
    let encoded = select(1.055 * pow(rgb, vec3<f32>(1.0 / 2.4)) - 0.055, 12.92 * rgb, rgb <= vec3<f32>(0.0031308));
    return vec4<f32>(encoded * alpha, alpha);
}
