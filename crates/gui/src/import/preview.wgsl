struct Camera {
    projection: mat4x4f,
    view: mat4x4f,
    background: vec4f,
}
@group(0) @binding(0) var<uniform> camera: Camera;

struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) light: f32,
    @location(1) color: vec3f,
}
// OpenGL global ambient (0.2) plus the preview light ambient (0.3).
fn lighting(normal: vec3f) -> f32 {
    let n = (camera.view * vec4f(normal, 0.)).xyz;
    return 0.5 + 0.8 * max(0., dot(n, normalize(vec3f(0.5, 1., 1.))));
}
@vertex fn model(@location(0) p: vec3f, @location(1) color: vec4f, @location(2) normal: vec3f) -> Vertex {
    let point = camera.view * vec4f(p, 1.);
    return Vertex(camera.projection * point, 1., min(color.rgb * lighting(normal), vec3f(1.)));
}
@fragment fn shade(v: Vertex) -> @location(0) vec4f {
    return vec4f(v.color * v.light, 1.);
}
// Clear just the modal viewport. The plate shares this render pass.
@vertex fn background(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    return vec4f(select(-1., 3., index == 1u), select(-1., 3., index == 2u), 1., 1.);
}
@fragment fn clear() -> @location(0) vec4f {
    return camera.background;
}

@group(1) @binding(0) var original_image: texture_2d<f32>;
@group(1) @binding(1) var filtering: sampler;
@vertex fn original(@location(0) p: vec3f, @location(1) uv: vec2f, @location(2) normal: vec3f) -> Vertex {
    let point = camera.view * vec4f(p, 1.);
    return Vertex(camera.projection * point, min(lighting(normal), 1.), vec3f(uv, 0.));
}
@fragment fn textured(v: Vertex) -> @location(0) vec4f {
    let rgb = textureSample(original_image, filtering, v.color.xy).rgb;
    return vec4f(rgb * v.light, 1.);
}
