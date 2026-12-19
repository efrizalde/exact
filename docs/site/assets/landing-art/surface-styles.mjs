import { ShaderMaterial } from 'three';

export function createSurfaceStyles(uniforms) {
  const vertexShader = `
    varying vec3 surfaceNormal;
    varying vec3 localNormal;
    varying vec2 surfaceUv;
    void main() {
      surfaceNormal = normalMatrix * normal;
      localNormal = normal;
      surfaceUv = uv;
      gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
    }
  `;
  const common = `
    uniform float pixelScale;
    uniform float lightMode;
    varying vec3 surfaceNormal;
    varying vec3 localNormal;
    varying vec2 surfaceUv;
    float hash(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
    float noise(vec2 p) {
      vec2 cell = floor(p), f = fract(p);
      vec2 u = f * f * (3.0 - 2.0 * f);
      return mix(mix(hash(cell), hash(cell + vec2(1.0, 0.0)), u.x),
        mix(hash(cell + vec2(0.0, 1.0)), hash(cell + vec2(1.0)), u.x), u.y);
    }
    float bayerDigit(vec2 p) {
      vec2 bit = mod(p, 2.0);
      return bit.x * 2.0 + bit.y * 3.0 - bit.x * bit.y * 4.0;
    }
    float threshold(vec2 cell) {
      return (bayerDigit(cell) * 16.0 + bayerDigit(floor(cell / 2.0)) * 4.0
        + bayerDigit(floor(cell / 4.0)) + 0.5) / 64.0;
    }
    float lighting(vec3 n) {
      float key = max(0.0, dot(n, normalize(vec3(-0.65, 0.8, 0.9))));
      float rim = pow(1.0 - max(n.z, 0.0), 3.0);
      return clamp(mix(0.20, 0.36, lightMode) + key * mix(0.64, 0.58, lightMode)
        + rim * mix(0.12, 0.08, lightMode), 0.0, 1.0);
    }
    vec3 blockNormal(float cellSize) {
      float cell = max(1.0, cellSize * pixelScale);
      vec2 offset = (floor(gl_FragCoord.xy / cell) + 0.5) * cell - gl_FragCoord.xy;
      return normalize(surfaceNormal + dFdx(surfaceNormal) * offset.x + dFdy(surfaceNormal) * offset.y);
    }
  `;
  const material = fragment => new ShaderMaterial({
    uniforms, vertexShader,
    fragmentShader: `${common}\n${fragment}`,
    depthTest: true, depthWrite: true,
  });
  const pixel = material(`
    void main() {
      float cellSize = max(1.0, 2.0 * pixelScale);
      vec2 cell = floor(gl_FragCoord.xy / cellSize);
      vec3 n = blockNormal(2.0);
      vec3 local = normalize(localNormal);
      float relief = sin(local.x * 5.0 + local.z * 3.0) * sin(local.y * 4.0) * 0.07;
      float highlight = pow(max(dot(n, normalize(vec3(-0.4, 0.6, 1.0))), 0.0), 24.0);
      float shade = clamp(lighting(n) + relief + highlight * 0.16, 0.035, 0.97);
      float ink = step(threshold(cell), shade);
      gl_FragColor = vec4(vec3(mix(mix(0.005, 0.055, lightMode), mix(0.94, 0.98, lightMode), ink)), 1.0);
      #include <colorspace_fragment>
    }
  `);
  const ascii = material(`
    float bar(vec2 p, vec2 center, vec2 halfSize) {
      vec2 d = abs(p - center) - halfSize;
      float aa = max(0.018, min(0.08, max(fwidth(p.x), fwidth(p.y)) * 0.6));
      return 1.0 - smoothstep(-aa, aa, max(d.x, d.y));
    }
    float dotMark(vec2 p, vec2 center) {
      float aa = max(0.018, min(0.07, max(fwidth(p.x), fwidth(p.y)) * 0.55));
      return 1.0 - smoothstep(0.07 - aa, 0.07 + aa, length(p - center));
    }
    float glyph(vec2 p, float level) {
      if (level < 1.0) return dotMark(p, vec2(0.5, 0.22));
      if (level < 2.0) return max(dotMark(p, vec2(0.5, 0.3)), dotMark(p, vec2(0.5, 0.7)));
      if (level < 3.0) return bar(p, vec2(0.5), vec2(0.27, 0.035));
      if (level < 4.0) return max(bar(p, vec2(0.5, 0.37), vec2(0.27, 0.035)), bar(p, vec2(0.5, 0.63), vec2(0.27, 0.035)));
      float cross = max(bar(p, vec2(0.5), vec2(0.27, 0.035)), bar(p, vec2(0.5), vec2(0.035, 0.30)));
      if (level < 5.0) return cross;
      if (level < 6.0) {
        float diagonal = min(abs(p.x - p.y), abs(p.x + p.y - 1.0));
        return max(cross, (1.0 - smoothstep(0.025, 0.07, diagonal)) * bar(p, vec2(0.5), vec2(0.27)));
      }
      float hashMark = max(max(bar(p, vec2(0.34, 0.5), vec2(0.035, 0.34)), bar(p, vec2(0.66, 0.5), vec2(0.035, 0.34))),
        max(bar(p, vec2(0.5, 0.34), vec2(0.30, 0.035)), bar(p, vec2(0.5, 0.66), vec2(0.30, 0.035))));
      if (level < 7.0) return hashMark;
      float ring = 1.0 - smoothstep(0.025, 0.06, abs(length((p - 0.5) * vec2(1.0, 0.85)) - 0.28));
      return max(ring, max(bar(p, vec2(0.57, 0.43), vec2(0.15, 0.035)), bar(p, vec2(0.68, 0.54), vec2(0.035, 0.14))));
    }
    void main() {
      vec2 cells = surfaceUv * vec2(64.0, 32.0);
      vec2 p = fract(cells);
      float grain = hash(floor(cells));
      float shade = clamp(lighting(normalize(surfaceNormal)) + (grain - 0.5) * 0.10, 0.0, 1.0);
      float level = floor(clamp((1.0 - shade) * 10.0, 0.0, 7.0));
      float mask = glyph(p, level);
      if (mask < 0.025) discard;
      float ink = mix(0.78, 0.045, lightMode);
      gl_FragColor = vec4(vec3(ink), mask);
      #include <colorspace_fragment>
    }
  `);
  ascii.transparent = true;
  ascii.depthWrite = false;
  const oil = material(`
    void main() {
      vec2 uv = surfaceUv;
      vec2 flow = uv * vec2(30.0, 22.0);
      vec2 warp = vec2(noise(flow * 0.28), noise(flow * 0.28 + 19.0));
      flow += (warp - 0.5) * 2.4;
      float angle = noise(flow * 0.35) * 2.4 - 1.2;
      vec2 brush = mat2(cos(angle), -sin(angle), sin(angle), cos(angle)) * flow;
      float patches = noise(flow);
      float grain = noise(brush * vec2(3.0, 13.0));
      float phase = brush.y * 12.0 + noise(brush * 0.6) * 6.0;
      float aa = clamp(fwidth(phase), 0.08, 0.8);
      float bristles = 1.0 - smoothstep(0.06, 0.06 + aa, abs(sin(phase)));
      float height = patches * 0.08 + grain * 0.025 + bristles * 0.018;
      vec3 n = normalize(normalize(surfaceNormal) - vec3(dFdx(height), dFdy(height), 0.0) * 18.0 / max(pixelScale, 0.5));
      float shade = lighting(n);
      float pigment = mix(shade, floor(shade * 16.0) / 16.0, 0.35);
      float luster = pow(max(dot(n, normalize(vec3(-0.4, 0.6, 1.0))), 0.0), 24.0) * 0.09;
      float value = clamp(pigment + (patches - 0.5) * 0.09 + (grain - 0.5) * 0.04 + bristles * 0.04 + luster, 0.035, 0.98);
      gl_FragColor = vec4(vec3(value), 1.0);
      #include <colorspace_fragment>
    }
  `);
  const mosaic = material(`
    void main() {
      vec3 n = normalize(surfaceNormal);
      vec2 tiles = surfaceUv * vec2(16.0, 8.0);
      vec2 region = floor(tiles / 2.0) * 2.0;
      float tileChoice = hash(region + 7.0);
      vec2 span = tileChoice < 0.25 ? vec2(2.0, 1.0) : tileChoice < 0.5 ? vec2(1.0, 2.0) : vec2(1.0);
      vec2 origin = region + floor((tiles - region) / span) * span;
      float seed = hash(origin + 31.0);
      float family = floor(hash(origin + 13.0) * 6.0);
      vec2 micro = tiles * 8.0;
      vec2 cell = floor(micro);
      vec2 footprint = max(fwidth(micro), vec2(0.001));
      vec2 square = 1.0 - smoothstep(vec2(0.32) - footprint * 0.5,
        vec2(0.32) + footprint * 0.5, abs(fract(micro) - 0.5));
      float shade = lighting(n);
      float density = clamp(0.18 + shade * 0.64 + (seed - 0.5) * 0.2, 0.15, 0.88);
      float mark = 1.0, average = 1.0;
      if (family < 1.0) {
        mark = 1.0;
      } else if (family < 2.0) {
        mark = step(threshold(cell), density);
        average = density;
      } else if (family < 3.0) {
        mark = 1.0 - step(1.0, min(mod(cell.x, 4.0), mod(cell.y, 4.0)));
        average = 0.4375;
      } else if (family < 4.0) {
        mark = 1.0 - step(1.0, mod(cell.x + cell.y, 4.0));
        average = 0.25;
      } else if (family < 5.0) {
        mark = 1.0 - step(1.0, mod(cell.y, 4.0));
        average = 0.25;
      } else {
        average = 0.15 + seed * 0.35;
        mark = step(hash(cell + 41.0), average);
      }
      float coverage = family < 1.0 ? 1.0 : mark * square.x * square.y;
      float resolved = 1.0 - smoothstep(0.45, 1.15, max(footprint.x, footprint.y));
      coverage = mix(family < 1.0 ? 1.0 : average * 0.4096, coverage, resolved);
      vec3 cream = vec3(0.89, 0.86, 0.79);
      vec3 slate = vec3(0.006, 0.010, 0.014);
      vec3 ground = mix(slate, cream, lightMode);
      vec3 pigment = seed < 0.45 ? mix(cream, slate, lightMode)
        : seed < 0.75 ? vec3(1.0, 0.45, 0.028) : vec3(1.0, 0.09, 0.035);
      vec3 color = mix(ground, pigment, coverage) * (0.52 + shade * 0.52);
      gl_FragColor = vec4(color, 1.0);
      #include <colorspace_fragment>
    }
  `);
  return { pixel, ascii, oil, mosaic,
    dispose() { pixel.dispose(); ascii.dispose(); oil.dispose(); mosaic.dispose(); },
  };
}
