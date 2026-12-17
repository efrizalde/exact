// Voronoi cobblestone pavers with earthy mortar crevices and domed normals.
let p = uv * 2.4;
let ip = floor(p);
let fp = fract(p);
var d1 = 8.0;
var d2 = 8.0;
var nearest_v = vec2f(0.0);
var nearest_id = vec2f(0.0);
for (var j = -1; j <= 1; j = j + 1) {
    for (var i = -1; i <= 1; i = i + 1) {
        let off = vec2f(f32(i), f32(j));
        let id = ip + off;
        let jitter = fx_hash2v(id) * 0.72 + 0.14;
        let diff = off + jitter - fp;
        let dist = length(diff);
        if (dist < d1) {
            d2 = d1;
            d1 = dist;
            nearest_v = diff;
            nearest_id = id;
        } else if (dist < d2) {
            d2 = dist;
        }
    }
}
let edge = d2 - d1;
let mortar = 1.0 - smoothstep(0.06, 0.15, edge);
let h = fx_hash2(nearest_id);
let pebble = vec3f(0.84 + h * 0.28, 0.83 + h * 0.25, 0.80 + (1.0 - h) * 0.24);
out.albedo = mix(pebble, vec3f(0.48, 0.45, 0.40), mortar * 0.80);
out.rough_delta = mortar * 0.20 + (h - 0.5) * 0.10;
out.grad = nearest_v * (1.0 - mortar) * 0.95;
