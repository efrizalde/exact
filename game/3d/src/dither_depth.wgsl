// Lit colour and camera depth use the same screen-space mask.
fn fx_bayer(px: vec2u) -> f32 {
    let x = px.x & 3u;
    let y = px.y & 3u;
    let table = array<f32, 16>(
        0.0625, 0.5625, 0.1875, 0.6875,
        0.8125, 0.3125, 0.9375, 0.4375,
        0.2500, 0.7500, 0.1250, 0.6250,
        1.0000, 0.5000, 0.8750, 0.3750,
    );
    return table[y * 4u + x];
}

fn fx_dither_discard(in: LitOut) -> bool {
    let over = FX_OVER;
    var opacity = 1.0 + lit_payloads[in.material].v[7].z;
    if (over != 0u) {
        let o = lit_payloads[over].v;
        let flags = u32(o[3].x);
        if ((flags & 128u) != 0u) {
            opacity = min(opacity, o[3].w);
        }
        let max_d = o[6].y;
        let min_d = o[6].z;
        if (max_d > 0.0 || min_d > 0.0) {
            let e = lit_eye();
            if (e.w > 0.0) {
                let dist = distance(in.world, e.xyz / e.w);
                if (max_d > 0.0 && dist > max_d * 0.85) {
                    opacity *= clamp((max_d - dist) / max(max_d * 0.15, 0.001), 0.0, 1.0);
                }
                if (min_d > 0.0 && dist < min_d) {
                    opacity *= clamp((dist - min_d * 0.85) / max(min_d * 0.15, 0.001), 0.0, 1.0);
                }
            }
        }
    }
    if (opacity >= 0.999) {
        return false;
    }
    return opacity <= fx_bayer(vec2u(in.position.xy));
}

@fragment
fn fx_opaque_depth(in: LitOut) {
    if (fx_dither_discard(in)) {
        discard;
    }
}

@fragment
fn fx_cutout_depth(in: LitOut) {
    if (!lit_kept(in) || fx_dither_discard(in)) {
        discard;
    }
}
