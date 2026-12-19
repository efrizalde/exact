// A view's grid: four words per cell, a count followed by fifteen byte indices.
struct LitGrid { eye: vec4f, forward: vec4f, lens: vec4f, splits: vec4f, ends: array<vec4f, 6>, cells: array<vec4u>, }
struct LitLamp { position: vec4f, colour: vec4f, direction: vec4f, cone: vec4f, }
@group(1) @binding(10) var<storage, read> lit_grid: LitGrid;
@group(1) @binding(11) var<storage, read> lit_lamps: array<LitLamp>;
fn lit_boundary(i: u32) -> f32 {
    return lit_grid.ends[i / 4u][i % 4u];
}

fn lit_local(in: LitOut, n: vec3f, v: vec3f, base: vec3f, metallic: f32, alpha: f32) -> vec3f {
    let xy = min(vec2u(in.position.xy / exact_globals.viewport * vec2f(16.0, 9.0)), vec2u(15u, 8u));
    let depth = dot(in.world - lit_grid.eye.xyz, lit_grid.forward.xyz);
    // Halve the 24 slices down to three. Equality belongs to the farther slice.
    var start = select(0u, 12u, depth >= lit_boundary(11u));
    start += select(0u, 6u, depth >= lit_boundary(start + 5u));
    start += select(0u, 3u, depth >= lit_boundary(start + 2u));
    let z = start + u32(depth >= lit_boundary(start)) + u32(depth >= lit_boundary(start + 1u));
    let cell = lit_grid.cells[(z * 9u + xy.y) * 16u + xy.x];
    var c = vec3f(0.0);
    for (var i = 1u; i <= (cell.x & 255u); i++) {
        let index = (cell[i / 4u] >> ((i % 4u) * 8u)) & 255u;
        let l = lit_lamps[index];
        let delta = l.position.xyz - in.world;
        let d2 = dot(delta, delta);
        // At the light's own point there is no incident direction, hence no contribution.
        if (d2 == 0.0) { continue; }
        let toward = delta * inverseSqrt(d2);
        let ratio = d2 / (l.position.w * l.position.w);
        let window = max(1.0 - ratio * ratio, 0.0);
        var weight = window * window / max(d2, 0.0001);
        if (l.direction.w >= 0.0) {
            weight *= smoothstep(l.direction.w, l.cone.x, dot(l.direction.xyz, -toward));
        }
        c += lit_direct(n, v, toward, l.colour.rgb * l.colour.w * weight, base, metallic, alpha);
    }
    return c;
}
