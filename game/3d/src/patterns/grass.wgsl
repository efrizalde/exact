// Painterly meadow turf: broad moisture patches + crisp directional blade grain.
let patch_n = fx_fbm2(uv * 0.28);
let med_n = fx_noise2(uv * 1.6);
let blade = fx_noise2(vec2f(uv.x * 7.5 + med_n * 0.8, uv.y * 16.0));
let warm = vec3f(1.12, 1.06, 0.84);
let cool = vec3f(0.84, 0.98, 0.90);
let tint = mix(cool, warm, patch_n) * (0.86 + blade * 0.26);
let gx = fx_noise2(vec2f(uv.x * 7.5 + 0.15, uv.y * 16.0)) - blade;
let gy = fx_noise2(vec2f(uv.x * 7.5, uv.y * 16.0 + 0.15)) - blade;
out.albedo = tint;
out.rough_delta = (0.5 - patch_n) * 0.10;
out.grad = vec2f(gx, gy) * 0.85;
