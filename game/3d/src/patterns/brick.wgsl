// Running-bond brickwork with warm kiln variation and recessed pale mortar.
let p = vec2f(uv.x * 1.45, uv.y * 3.8);
let row = floor(p.y);
let q = vec2f(p.x + fract(row * 0.5) * 0.5, p.y);
let cell = floor(q);
let f = fract(q);
let h = fx_hash2(cell);
let edge_x = min(f.x, 1.0 - f.x) * 2.4;
let edge_y = min(f.y, 1.0 - f.y);
let mortar = 1.0 - smoothstep(0.05, 0.10, min(edge_x, edge_y));
let bx = (smoothstep(0.10, 0.03, f.x) - smoothstep(0.90, 0.97, f.x)) * 0.6;
let by = (smoothstep(0.16, 0.05, f.y) - smoothstep(0.84, 0.95, f.y)) * 0.8;
let brick_var = vec3f(0.86 + h * 0.26, 0.84 + h * 0.22, 0.82 + h * 0.18);
let grain = (fx_noise2(uv * 11.0) - 0.5) * 0.10;
out.albedo = mix(brick_var + vec3f(grain), vec3f(0.80, 0.78, 0.73), mortar * 0.78);
out.rough_delta = mortar * 0.18 + (0.5 - h) * 0.08;
out.grad = vec2f(bx, by);
