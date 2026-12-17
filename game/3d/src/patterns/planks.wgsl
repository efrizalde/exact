// Timber planks with wood grain streaks and board seams.
let p = vec2f(uv.x * 0.65, uv.y * 3.4);
let row = floor(p.y);
let q = vec2f(p.x + fx_hash2(vec2f(row, 3.1)) * 3.7, p.y);
let cell = floor(q);
let f = fract(q);
let h = fx_hash2(cell);
let grain = fx_noise2(vec2f(uv.x * 1.8 + h * 11.0, uv.y * 22.0));
let seam = 1.0 - smoothstep(0.02, 0.06, min(min(f.y, 1.0 - f.y), min(f.x, 1.0 - f.x) * 4.0));
let by = (smoothstep(0.09, 0.02, f.y) - smoothstep(0.91, 0.98, f.y)) * 0.65;
let wood = vec3f(0.84 + h * 0.24, 0.82 + h * 0.22, 0.78 + h * 0.20) * (0.88 + grain * 0.24);
out.albedo = mix(wood, vec3f(0.36, 0.32, 0.28), seam * 0.75);
out.rough_delta = seam * 0.16 + (grain - 0.5) * 0.10;
out.grad = vec2f((grain - 0.5) * 0.14, by);
