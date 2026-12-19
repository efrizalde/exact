// Half-resolution screen-space contact shadows with 3x3 cross-bilateral filter (`LLP 1232.003`).
// Marches toward the sun over reverse-Z scene depth across perspective and orthographic cameras.

struct CsVertex {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) payload: u32,
}

struct CsCam {
    eye: vec3f,
    ref_pt: vec3f,
    fwd: vec3f,
    span: f32,
    ortho_h: f32,
    is_persp: u32,
}

@vertex fn cs_vertex(@builtin(vertex_index) i: u32, @builtin(instance_index) instance: u32) -> CsVertex {
    let p = array(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0))[i];
    return CsVertex(vec4f(p, 1.0, 1.0), exact_record(instance).payload);
}

fn cs_param(id: u32, slot: u32) -> vec4f {
    return post_value(id, post_payloads[id].stepped.x, slot);
}

fn cs_apply(colour: vec4f, factor: f32, id: u32) -> vec4f {
    let flags = post_payloads[id].stepped;
    if (factor == 1.0 && flags.y == flags.z) {
        return colour;
    }
    var c = select(colour.rgb, post_srgb_to_linear(colour.rgb), flags.y != 0u);
    c *= factor;
    c = select(c, post_linear_to_srgb(c), flags.z != 0u);
    return vec4f(c, colour.a);
}

// Keep the trace within four call levels for mobile shader compilers (LLP 1232.003 D3).
fn cs_cross4(a: vec4f, b: vec4f, c: vec4f) -> vec4f {
    return vec4f(
        dot(a.yzw, cross(b.yzw, c.yzw)),
        -dot(a.xzw, cross(b.xzw, c.xzw)),
        dot(a.xyw, cross(b.xyw, c.xyw)),
        -dot(a.xyz, cross(b.xyz, c.xyz)),
    );
}

fn cs_project(p: vec4f, row: vec4f) -> vec3f {
    let q = select(p, -p, dot(row, p) < 0.0);
    return q.xyz / max(abs(q.w), 1e-6) * select(1.0, -1.0, q.w < 0.0);
}

fn cs_world(m: mat4x4f, uv: vec2f, z: f32) -> vec3f {
    let ndc = vec2f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let p = cs_cross4(m[0] - ndc.x * m[3], m[1] - ndc.y * m[3], m[2] - z * m[3]);
    return cs_project(p, m[3]);
}

fn cs_ign(px: vec2f) -> f32 {
    return fract(52.9829189 * fract(dot(floor(px), vec2f(0.06711056, 0.00583715))));
}

fn cs_cam(m: mat4x4f) -> CsCam {
    // At screen centre both normalized coordinates are zero.
    let p_near = cs_project(cs_cross4(m[0], m[1], m[2] - m[3]), m[3]);
    let p_mid = cs_project(cs_cross4(m[0], m[1], m[2] - 0.5 * m[3]), m[3]);
    let fwd = normalize(p_mid - p_near);
    let eye_h = cs_cross4(m[0], m[1], m[3]);
    let is_persp = abs(eye_h.w) > 1e-6;
    let eye = eye_h.xyz / select(1.0, eye_h.w, is_persp);
    let ref_pt = select(p_mid, eye, is_persp);
    let span = 1.0 / max(length(m[2].xyz), 1e-6);
    let ortho_h = 2.0 / max(length(m[1].xyz), 1e-6);
    return CsCam(eye, ref_pt, fwd, span, ortho_h, select(0u, 1u, is_persp));
}

fn cs_linear_z(pos: vec3f, d_ndc: f32, cam: CsCam) -> f32 {
    if (d_ndc <= 1e-5) {
        return 0.0;
    }
    if (cam.is_persp != 0u) {
        return clamp(dot(pos - cam.eye, cam.fwd), 0.001, 65000.0);
    }
    return clamp((1.0 - d_ndc) * cam.span + 1.0, 1.0, 65000.0);
}

fn cs_sigma(z_0: f32, cam: CsCam) -> f32 {
    let base = select(cam.ortho_h, z_0, cam.is_persp != 0u);
    return max(base * 0.03, 0.015);
}

fn cs_depth_weight(z_s: f32, z_0: f32, sigma: f32) -> f32 {
    if (z_s <= 0.0) {
        return 0.0;
    }
    return exp(-abs(z_s - z_0) / sigma);
}

fn cs_eval(px: vec2i, full_size: vec2i, d0: f32, id: u32, jitter_px: vec2f) -> vec2f {
    if (d0 <= 1e-5) {
        return vec2f(0.0, 0.0);
    }
    let vp = exact_globals.view_proj;
    let m = transpose(vp);
    let cam = cs_cam(m);
    let size = vec2f(full_size);
    let inv_size = vec2f(1.0) / max(size, vec2f(1.0));
    let uv0 = (vec2f(px) + 0.5) * inv_size;
    let p0 = cs_world(m, uv0, d0);
    let z_lin = cs_linear_z(p0, d0, cam);

    let raw_sun = cs_param(id, 0u).xyz;
    let max_distance = clamp(cs_param(id, 1u).x, 0.01, 5.0);
    let thickness = clamp(cs_param(id, 2u).x, 0.002, 1.0);
    let strength = clamp(cs_param(id, 3u).x, 0.0, 1.0);
    let fade_start = max(cs_param(id, 4u).x, 0.0);
    let fade_end = max(cs_param(id, 5u).x, fade_start + 1e-3);
    let steps = clamp(i32(cs_param(id, 6u).x), 4, 24);

    let sun_len2 = dot(raw_sun, raw_sun);
    if (strength <= 0.001 || sun_len2 < 1e-6) {
        return vec2f(0.0, z_lin);
    }
    let view_z0 = dot(p0 - cam.ref_pt, cam.fwd);
    if ((cam.is_persp != 0u && view_z0 <= 0.0) || view_z0 >= fade_end) {
        return vec2f(0.0, z_lin);
    }
    let toward_sun = -raw_sun / sqrt(sun_len2);

    let limit = full_size - vec2i(1);
    let cl = clamp(px - vec2i(1, 0), vec2i(0), limit);
    let cr = clamp(px + vec2i(1, 0), vec2i(0), limit);
    let cu = clamp(px - vec2i(0, 1), vec2i(0), limit);
    let cd = clamp(px + vec2i(0, 1), vec2i(0), limit);
    let dl = textureLoad(post_depth, cl, 0);
    let dr = textureLoad(post_depth, cr, 0);
    let du = textureLoad(post_depth, cu, 0);
    let dd = textureLoad(post_depth, cd, 0);
    let pl = cs_world(m, (vec2f(cl) + 0.5) * inv_size, dl);
    let pr = cs_world(m, (vec2f(cr) + 0.5) * inv_size, dr);
    let pu = cs_world(m, (vec2f(cu) + 0.5) * inv_size, du);
    let pd = cs_world(m, (vec2f(cd) + 0.5) * inv_size, dd);
    let use_left = dl > 1e-5 && (dr <= 1e-5 || abs(d0 - dl) < abs(dr - d0));
    let use_up = du > 1e-5 && (dd <= 1e-5 || abs(d0 - du) < abs(dd - d0));
    let dpx = select(pr - p0, p0 - pl, use_left);
    let dpy = select(p0 - pd, pu - p0, use_up);
    let n_raw = cross(dpx, dpy);
    let n_len = length(n_raw);
    var n_geom = select(vec3f(0.0, 1.0, 0.0), n_raw / max(n_len, 1e-8), n_len > 1e-8);
    let view_vec = normalize(cs_world(m, uv0, 1.0) - cs_world(m, uv0, 0.5));
    if (dot(n_geom, view_vec) < 0.0) {
        n_geom = -n_geom;
    }

    let ndotl = dot(n_geom, toward_sun);
    if (ndotl <= 0.05) {
        return vec2f(0.0, z_lin);
    }

    let normal_bias = max(thickness * 0.15, 0.004);
    let origin = p0 + n_geom * normal_bias;
    let start_jitter = 0.35 + 0.45 * cs_ign(jitter_px);

    var occlusion = 0.0;
    for (var s = 0; s < steps; s++) {
        let frac = (f32(s) + start_jitter) / f32(steps);
        let ray_world = origin + toward_sun * (frac * max_distance);
        let clip = vp * vec4f(ray_world, 1.0);
        if (clip.w <= 1e-5) {
            break;
        }
        let ndc = clip.xyz / clip.w;
        let uv = vec2f(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
        if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
            break;
        }
        let sc = clamp(vec2i(floor(uv * size)), vec2i(0), limit);
        let sd = textureLoad(post_depth, sc, 0);
        if (sd <= 1e-5) {
            continue;
        }
        let sample_world = cs_world(m, (vec2f(sc) + 0.5) * inv_size, sd);
        let delta = dot(ray_world - sample_world, cam.fwd);
        if (delta > 0.002 && delta < thickness) {
            let border = min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y));
            let edge_fade = clamp(border / 0.04, 0.0, 1.0);
            let step_fade = 1.0 - frac * 0.35;
            let thick_fade = smoothstep(thickness, thickness * 0.7, delta);
            occlusion = max(occlusion, edge_fade * step_fade * thick_fade);
            break;
        }
    }

    let dist_t = clamp((view_z0 - fade_start) / max(fade_end - fade_start, 1e-4), 0.0, 1.0);
    let dist_fade = 1.0 - dist_t * dist_t * (3.0 - 2.0 * dist_t);
    let normal_weight = clamp(ndotl * 2.0, 0.0, 1.0);
    return vec2f(occlusion * dist_fade * normal_weight, z_lin);
}

@fragment fn cs_single(v: CsVertex) -> @location(0) vec4f {
    let full_size = vec2i(textureDimensions(post_depth));
    let px = clamp(vec2i(v.position.xy), vec2i(0), full_size - vec2i(1));
    let colour = textureLoad(post_colour, px, 0);
    let d0 = textureLoad(post_depth, px, 0);
    let strength = clamp(cs_param(v.payload, 3u).x, 0.0, 1.0);
    let res = cs_eval(px, full_size, d0, v.payload, vec2f(px));
    return cs_apply(colour, 1.0 - res.x * strength, v.payload);
}

@fragment fn cs_trace(v: CsVertex) -> @location(0) vec4f {
    let full_size = vec2i(textureDimensions(post_depth));
    let hpx = vec2i(v.position.xy);
    let px = clamp(hpx * 2 + vec2i(1), vec2i(0), full_size - vec2i(1));
    let d0 = textureLoad(post_depth, px, 0);
    let res = cs_eval(px, full_size, d0, v.payload, vec2f(hpx));
    return vec4f(res.x, floor(res.y), fract(res.y), 1.0);
}

@fragment fn cs_composite(v: CsVertex) -> @location(0) vec4f {
    let full_size = vec2i(textureDimensions(post_depth));
    let px = clamp(vec2i(v.position.xy), vec2i(0), full_size - vec2i(1));
    let colour = textureLoad(post_colour, px, 0);
    let strength = clamp(cs_param(v.payload, 3u).x, 0.0, 1.0);
    let d0 = textureLoad(post_depth, px, 0);
    if (strength <= 0.001 || d0 <= 1e-5) {
        return cs_apply(colour, 1.0, v.payload);
    }
    let m = transpose(exact_globals.view_proj);
    let cam = cs_cam(m);
    let inv_size = vec2f(1.0) / max(vec2f(full_size), vec2f(1.0));
    let uv0 = (vec2f(px) + 0.5) * inv_size;
    let z_0 = cs_linear_z(cs_world(m, uv0, d0), d0, cam);
    let sigma = cs_sigma(z_0, cam);

    let half_size = vec2i(textureDimensions(post_extra_0));
    let h_limit = half_size - vec2i(1);
    let hf = (vec2f(px) - vec2f(1.0)) * 0.5;
    let hc = vec2i(floor(hf + vec2f(0.5)));

    var occ_sum = 0.0;
    var w_sum = 0.0;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let g = hc + vec2i(dx, dy);
            let diff = vec2f(g) - hf;
            if (abs(diff.x) > 1.05 || abs(diff.y) > 1.05) {
                continue;
            }
            let sp = clamp(g, vec2i(0), h_limit);
            let s = textureLoad(post_extra_0, sp, 0);
            let z_s = s.g + s.b;
            let w = exp(-1.1 * dot(diff, diff)) * cs_depth_weight(z_s, z_0, sigma);
            occ_sum += s.r * w;
            w_sum += w;
        }
    }
    let occ_final = select(0.0, occ_sum / w_sum, w_sum > 1e-4);
    return cs_apply(colour, 1.0 - occ_final * strength, v.payload);
}
