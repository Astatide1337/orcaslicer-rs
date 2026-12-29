struct Camera {
    projection: mat4x4f,
    section: vec4f,
}
@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var artwork: texture_2d<f32>;
@group(0) @binding(2) var filtering: sampler;
struct Vertex {
    @location(3) uv: vec2f,
    @builtin(position) position: vec4f,
    @location(0) color: vec3f,
    @location(1) world: vec3f,
    @location(2) bed: f32,
}
@vertex fn vs(@location(0) p: vec3f, @location(1) color: vec4f, @location(2) uv: vec2f) -> Vertex {
    return Vertex(uv, camera.projection * vec4f(p, 1.), color.rgb, p, color.a);
}
// A part of a mesh, placed by its own matrix. The normals belong to whole triangles.
struct Part {
    place: mat4x4f,
    turn: mat3x3f,
    color: vec4f,
}
@group(1) @binding(0) var<uniform> part: Part;
@vertex fn vs_part(@builtin(vertex_index) i: u32, @location(0) p: vec3f, @location(1) n: vec3f) -> Vertex {
    let world = (part.place * vec4f(p, 1.)).xyz;
    let turned = part.turn * n;
    let normal = turned / max(length(turned), 1e-30);
    let light = 0.46 + 0.54 * max(dot(normal, vec3f(-0.35, -0.45, 0.82)), 0.);
    let corner = vec2f(f32(i % 3u == 1u), f32(i % 3u == 2u));
    return Vertex(corner, camera.projection * vec4f(world, 1.), part.color.rgb * light, world, part.color.a);
}
@fragment fn fs(v: Vertex) -> @location(0) vec4f {
    let uv = v.world.xy / 10.;
    let d = abs(fract(uv - 0.5) - 0.5) / max(fwidth(uv), vec2f(0.00001));
    let grid = 1. - min(min(d.x,d.y),1.);
    let tex = textureSample(artwork, filtering, v.uv) * v.bed;
    let barycentric = vec3f(v.uv, 1. - v.uv.x - v.uv.y);
    let distance = barycentric / max(fwidth(barycentric), vec3f(0.00001));
    // Interpolation may miss the exact number.
    if (v.bed > 3.5) { return vec4f(v.color, v.bed - 4.); }
    if (v.bed > 2.5) { return vec4f(v.color, 0.66); }
    if (v.bed <= 0. && dot(v.world,camera.section.xyz) > camera.section.w) { discard; }
    if (v.bed > 1.5) { if (v.world.z < -0.001) { discard; } return vec4f(v.color, 1.); }
    if (v.bed < 0.) {
        let interior = smoothstep(0., 1., min(distance.x, min(distance.y, distance.z)));
        return vec4f(mix(vec3f(0.04), v.color, interior), 1.);
    }
    return vec4f(tex.rgb + v.color * (1. - tex.a) + vec3f(grid * v.bed * 0.23), 1.);
}
