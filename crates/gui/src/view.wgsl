@group(0) @binding(0) var<uniform> projection: mat4x4f;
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
    return Vertex(uv, projection * vec4f(p, 1.), color.rgb, p, color.a);
}
@fragment fn fs(v: Vertex) -> @location(0) vec4f {
    let uv = v.world.xy / 10.;
    let d = abs(fract(uv - 0.5) - 0.5) / max(fwidth(uv), vec2f(0.00001));
    let grid = 1. - min(min(d.x,d.y),1.);
    let tex = textureSample(artwork, filtering, v.uv) * v.bed;
    return vec4f(tex.rgb + v.color * (1. - tex.a) + vec3f(grid * v.bed * 0.23), 1.);
}
