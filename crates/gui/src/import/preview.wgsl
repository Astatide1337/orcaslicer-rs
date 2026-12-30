struct Camera {
    projection: mat4x4f,
    view: mat4x4f,
    background: vec4f,
}
@group(0) @binding(0) var<uniform> camera: Camera;

struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) point: vec3f,
    @location(1) color: vec3f,
}
@vertex fn model(@location(0) p: vec3f, @location(1) color: vec4f) -> Vertex {
    let point = camera.view * vec4f(p, 1.);
    return Vertex(camera.projection * point, point.xyz, color.rgb);
}
@fragment fn shade(v: Vertex) -> @location(0) vec4f {
    let n = normalize(cross(dpdy(v.point), dpdx(v.point)));
    return vec4f(v.color * (0.45 + 0.55 * max(0., dot(n, normalize(vec3f(0.3, 0.5, 1.))))), 1.);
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
@vertex fn original(@location(0) p: vec3f, @location(1) uv: vec2f) -> Vertex {
    let point = camera.view * vec4f(p, 1.);
    return Vertex(camera.projection * point, point.xyz, vec3f(uv, 0.));
}
@fragment fn textured(v: Vertex) -> @location(0) vec4f {
    let n = normalize(cross(dpdy(v.point), dpdx(v.point)));
    let rgb = textureSample(original_image, filtering, v.color.xy).rgb;
    return vec4f(rgb * (0.45 + 0.55 * max(0., dot(n, normalize(vec3f(0.3, 0.5, 1.))))), 1.);
}
