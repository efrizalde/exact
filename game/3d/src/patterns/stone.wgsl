// Coursed cut stone blocks with mortar bevels and subtle tonal variation.
let p = vec2f(uv.x * 0.95, uv.y * 1.9);
let row = floor(p.y);
let stagger = fract(row * 0.5) * 0.5 + fx_hash2(vec2f(row, 13.7)) * 0.28;
let q = vec2f(p.x + stagger, p.y);
let cell = floor(q);
let f = fract(q);
let h = fx_hash2(cell);
let grain = fx_noise2(uv * 7.5) - 0.5;
let edge_x = min(f.x, 1.0 - f.x);
let edge_y = min(f.y, 1.0 - f.y);
let mortar = 1.0 - smoothstep(0.025, 0.065, min(edge_x * 1.6, edge_y));
let bx = (smoothstep(0.09, 0.025, f.x) - smoothstep(0.91, 0.975, f.x)) * 0.55;
let by = (smoothstep(0.11, 0.03, f.y) - smoothstep(0.89, 0.97, f.y)) * 0.70;
let tint = vec3f(0.92 + h * 0.16, 0.91 + h * 0.14, 0.89 + (1.0 - h) * 0.14) + vec3f(grain * 0.09);
out.albedo = mix(tint, vec3f(0.62, 0.60, 0.56), mortar * 0.72);
out.rough_delta = mortar * 0.14 + (h - 0.5) * 0.08;
out.grad = vec2f(bx, by);
