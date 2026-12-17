// Overlapping roof shingles with horizontal overlap shadows and step normals.
let p = vec2f(uv.x * 2.2, uv.y * 2.8);
let row = floor(p.y);
let q = vec2f(p.x + fract(row * 0.5) * 0.5, p.y);
let cell = floor(q);
let f = fract(q);
let h = fx_hash2(cell);
let under = 1.0 - smoothstep(0.0, 0.18, f.y);
let split = 1.0 - smoothstep(0.02, 0.065, min(f.x, 1.0 - f.x));
let tile = vec3f(0.86 + h * 0.24, 0.85 + h * 0.20, 0.84 + h * 0.18);
let shade = (1.0 - under * 0.34) * (1.0 - split * 0.36);
let by = -0.35 - under * 0.55;
let bx = (smoothstep(0.08, 0.02, f.x) - smoothstep(0.92, 0.98, f.x)) * 0.45;
out.albedo = tile * shade;
out.rough_delta = under * 0.12 + (h - 0.5) * 0.08;
out.grad = vec2f(bx, by);
