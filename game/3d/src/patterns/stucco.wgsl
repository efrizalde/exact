// Organic troweled plaster / stucco micro-variation and bump.
let n0 = fx_fbm2(uv * 2.4);
let n1 = fx_noise2(uv * 11.5);
let gx = fx_noise2(uv * 11.5 + vec2f(0.12, 0.0)) - n1;
let gy = fx_noise2(uv * 11.5 + vec2f(0.0, 0.12)) - n1;
let mottle = 0.91 + n0 * 0.16 + (n1 - 0.5) * 0.06;
out.albedo = vec3f(mottle, mottle * (0.98 + n0 * 0.03), mottle * (0.96 + (1.0 - n0) * 0.05));
out.rough_delta = (n0 - 0.5) * 0.12;
out.grad = vec2f(gx, gy) * 1.4;
