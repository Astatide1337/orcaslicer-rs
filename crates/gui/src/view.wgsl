struct Camera {
    projection: mat4x4f,
    section: vec4f,
    // The axes of the view. They end with whether the window is dark, whether the grid shows, and
    // how far down a marked face looks.
    right: vec4f,
    up: vec4f,
    back: vec4f,
    // The plane of a cut: its normal, twice as long if both sides are grey, and its distance.
    split: vec4f,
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
// gouraud_light.vs: the light falls from places beside the eye.
fn lit(color: vec3f, normal: vec3f) -> vec3f {
    let n = vec3f(dot(normal, camera.right.xyz), dot(normal, camera.up.xyz), dot(normal, camera.back.xyz));
    let top = vec3f(-0.4574957, 0.4574957, 0.7624929);
    let intensity = 0.3 + max(dot(n, top), 0.) * 0.48 + max(dot(n, vec3f(0.6985074, 0.1397015, 0.6985074)), 0.) * 0.18;
    let glance = 0.075 * pow(max(reflect(-top, n).z, 0.), 20.);
    return color * intensity + glance;
}
@vertex fn vs(@location(0) p: vec3f, @location(1) color: vec4f, @location(2) uv: vec2f) -> Vertex {
    if (color.a == 0.) {
        let model = mix(vec3f(0.3255, 0.337, 0.337), vec3f(0.255, 0.255, 0.283), camera.right.w);
        return Vertex(uv, camera.projection * vec4f(p, 1.), lit(model, color.rgb), p, 1.4);
    }
    var at = camera.projection * vec4f(p, 1.);
    // What a tool points at shows through the model.
    if (color.a > 3.5 && uv.y > 0.5) { at.z *= 0.01; }
    return Vertex(uv, at, color.rgb, p, color.a);
}
@vertex fn vs_line(@location(0) p: vec4f, @location(1) color: vec3f) -> Vertex {
    return Vertex(vec2f(0.), p, color, vec3f(0.), 1.4);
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
    let corner = vec2f(f32(i % 3u == 1u), f32(i % 3u == 2u));
    // gouraud.fs: the first layer is light blue, overhangs are red.
    var color = part.color.rgb;
    let below = camera.projection * vec4f(world, 1.);
    if (camera.back.w > -1.5 && normal.z < camera.back.w - 0.0001) { color = color * 0.5 + vec3f(0.39, 0., 0.); }
    // What is below the plate is seen from outside only. A mirrored part turns its triangles around.
    let clear = part.color.a > 5.5;
    let uv = select(corner, vec2f(0., determinant(part.turn)), clear);
    if (length(camera.split.xyz) > 0.5) {
        // The colour depends on the place: leave the light and the shine for it.
        let shine = lit(vec3f(0.), normal).x;
        return Vertex(uv, below, vec3f(lit(vec3f(1.), normal).x - shine, shine, -1.), world, part.color.a);
    }
    return Vertex(uv, below, lit(color, normal), world, part.color.a);
}
@fragment fn fs(seen: Vertex, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    var v = seen;
    // Lines of one pixel, and each fifth of two
    let width = max(fwidth(v.color.xy), vec2f(0.00001));
    let line = round(v.color.xy);
    let away = abs(v.color.xy - line) / width;
    let bold = vec2f(abs(line - 5. * round(line / 5.)) < vec2f(0.5));
    let cover = clamp(vec2f(1.) + 0.5 * bold - away, vec2f(0.), vec2f(1.));
    let edge = min(v.uv, 1. - v.uv) / max(fwidth(v.uv), vec2f(0.00001));
    let grid = max(max(cover.x, cover.y), clamp(1.5 - min(edge.x, edge.y), 0., 1.));
    let tex = textureSample(artwork, filtering, v.uv);
    let barycentric = vec3f(v.uv, 1. - v.uv.x - v.uv.y);
    let distance = barycentric / max(fwidth(barycentric), vec3f(0.00001));
    if (v.color.z < -0.5) {
        // `UPPER_PART_COLOR`, `LOWER_PART_COLOR` or, for dovetails, `CUT_PLANE_DEF_COLOR`
        let grey = length(camera.split.xyz) > 1.5;
        let above = dot(normalize(camera.split.xyz), v.world) > camera.split.w;
        let side = select(vec3f(1., 0., 1.), vec3f(0., 1., 1.), above);
        v.color = select(side, vec3f(0.9), grey) * v.color.x + v.color.y;
    }
    // Interpolation may miss the exact number.
    if (v.bed > 5.5 || v.bed < -1.5) {
        // One copy, cut at the plate, or the ghost of what is below it
        let ghost = v.bed > 5.5 && v.bed < 7.5;
        if ((v.world.z < -0.001) != ghost || dot(v.world, camera.section.xyz) > camera.section.w) { discard; }
        if (ghost && front != (v.uv.y > 0.)) { discard; }
        v.bed += select(-2., 2., v.bed < 0.);
        if (v.bed > 5.5) { v.bed -= 2.; }
        if (abs(v.bed) < 0.5) { v.bed = 0.; }
    }
    // The section view of the Design tab cuts its faces, which are marked in `uv`.
    if (v.bed > 3.5) {
        if (v.uv.x > 0.5 && dot(v.world,camera.section.xyz) > camera.section.w) { discard; }
        return vec4f(v.color, v.bed - 4.);
    }
    if (v.bed > 2.5) { return vec4f(v.color, 0.66); }
    if (v.bed <= 0. && dot(v.world,camera.section.xyz) > camera.section.w) { discard; }
    if (v.bed > 1.5) { if (v.world.z < -0.001) { discard; } return vec4f(v.color, 1.); }
    if (v.bed < 0.) {
        let interior = smoothstep(0., 1., min(distance.x, min(distance.y, distance.z)));
        return vec4f(mix(vec3f(0.04), v.color, interior), 1.);
    }
    if (v.bed <= 0. && camera.back.w > -1.5 && abs(v.world.z) < 0.1) {
        let flat = normalize(cross(dpdx(v.world), dpdy(v.world)));
        let light = lit(vec3f(0.73, 1., 1.), flat * sign(dot(flat, camera.back.xyz)));
        return vec4f(light, 1.);
    }
    if (v.bed <= 0. || v.bed > 1.3) { return vec4f(v.color, 1.); }
    if (v.bed > 1.2 && v.bed < 1.27) {
        if (tex.a < 0.01) { discard; }
        return vec4f(tex.rgb / tex.a, tex.a);
    }
    let dark = camera.right.w;
    let chosen = min(v.color.z, 1.);
    let usual = mix(vec3f(0.82), vec3f(0.384, 0.384, 0.412), dark);
    let model = mix(vec3f(0.3255, 0.337, 0.337), vec3f(0.255, 0.255, 0.283), dark) * 0.8;
    let plate = mix(usual, model, chosen);
    let lines = mix(
        mix(vec3f(0.89), vec3f(0.431, 0.431, 0.463), dark),
        mix(vec3f(0.5294, 0.5451, 0.5333), vec3f(0.298, 0.298, 0.3333), dark),
        chosen,
    );
    if (v.bed > 1.2) {
        // `PartPlate::render_exclude_area`, with the grid above it.
        let area = mix(vec4f(0.6, 0.6, 0.6, 0.3), vec4f(0.9, 0.86, 0.82, 0.7), chosen);
        return mix(area, vec4f(lines, 1.), max(cover.x, cover.y) * camera.up.w);
    }
    if (v.color.z > 1.5) {
        // The grid alone, over the texture
        let shown = grid * camera.up.w;
        let alpha = mix(select(0., tex.a, v.bed < 1.05), 1., shown);
        if (alpha < 0.01) { discard; }
        return vec4f(mix(select(vec3f(0.), tex.rgb, v.bed < 1.05), lines, shown) / alpha, alpha);
    }
    let ground = select(plate, tex.rgb + plate * (1. - tex.a), v.bed < 1.05);
    return vec4f(mix(ground, lines, grid * camera.up.w), 1.);
}
