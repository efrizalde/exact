import { HalfFloatType, LinearSRGBColorSpace, Matrix3, Matrix4, Mesh, NoBlending, OrthographicCamera, PlaneGeometry, Scene, ShaderMaterial, UniformsUtils, WebGLRenderTarget } from 'three';
import { HalftoneShader } from 'three/addons/shaders/HalftoneShader.js';

// Reuse the addon kernel with one neighborhood sample for the fine dot grid.
const halftoneKernel = HalftoneShader.fragmentShader
  .replace('const int samples = 8;', 'const int samples = 1;')
  .replace('varying vec2 vUV;', 'vec2 vUV;')
  .replace('void main()', 'void halftoneMain()')
  .replace(/\bgl_FragColor\b/g, 'halftoneResult')
  .replace(/texture2D\(\s*tDiffuse,/g, 'halftoneSample(tDiffuse,');

export function styleBlend(renderer, lightMode) {
  if (!renderer.extensions.has('EXT_color_buffer_float')) {
    return {
      resize() {},
      async prepare(art, view) { return renderer.compileAsync(art, view); },
      render(art, view, select, from, to, progress) {
        select(progress < 0.5 ? from : to);
        renderer.render(art, view);
      },
      dispose() {},
    };
  }
  const targets = [0, 1].map(() => {
    const target = new WebGLRenderTarget(1, 1, {
      type: HalfFloatType, depthBuffer: true, stencilBuffer: false,
      samples: Math.min(4, renderer.capabilities.maxSamples),
    });
    target.texture.colorSpace = LinearSRGBColorSpace;
    return target;
  });
  const uniforms = {
    ...UniformsUtils.clone(HalftoneShader.uniforms),
    lightMode,
    firstPixelated: { value: 0 }, secondPixelated: { value: 0 },
    firstLayer: { value: targets[0].texture }, secondLayer: { value: targets[1].texture },
    mixAmount: { value: 0 }, firstToneMapped: { value: 1 }, secondToneMapped: { value: 1 },
    toneMappingExposure: { value: renderer.toneMappingExposure },
    surfaceRotation: { value: new Matrix3() },
  };
  uniforms.rotateR.value = uniforms.rotateG.value = uniforms.rotateB.value = 0;
  const material = new ShaderMaterial({
    uniforms, depthTest: false, depthWrite: false, blending: NoBlending,
    toneMapped: false, premultipliedAlpha: true,
    vertexShader: `
      varying vec2 samplePosition;
      void main() {
        samplePosition = uv;
        gl_Position = vec4(position.xy, 0.0, 1.0);
      }
    `,
    fragmentShader: `
      uniform sampler2D firstLayer; uniform sampler2D secondLayer;
      uniform float mixAmount; uniform float firstToneMapped; uniform float secondToneMapped;
      uniform float firstPixelated; uniform float secondPixelated;
      uniform float lightMode;
      varying vec2 samplePosition;
      uniform mat3 surfaceRotation;
      #include <tonemapping_pars_fragment>
      vec4 halftoneSample(sampler2D source, vec2 position) {
        vec4 value = texture2D(source, position);
        vec3 color = ACESFilmicToneMapping(value.rgb / max(value.a, 0.00001));
        float luminance = dot(color, vec3(0.2126, 0.7152, 0.0722));
        float coverage = mix(0.46, 0.58, sqrt(clamp(luminance, 0.0, 1.0)));
        return vec4(vec3(coverage), value.a);
      }
      vec4 halftoneResult;
      ${halftoneKernel}
      vec4 layer(sampler2D source, float toneMapped, float pixelated, vec2 position) {
        vec4 value = texture2D(source, position);
        if (pixelated > 0.5) {
          if (value.a < 0.00001) return vec4(0.0);
          vUV = position;
          halftoneMain();
          vec3 color = ACESFilmicToneMapping(value.rgb / value.a);
          float peak = max(color.r, max(color.g, color.b));
          float luminance = dot(color, vec3(0.2126, 0.7152, 0.0722));
          vec3 pastel = mix(color / max(peak, 0.03), vec3(1.0), 0.18);
          pastel *= mix(0.40, 0.95, sqrt(clamp(luminance, 0.0, 1.0)));
          vec3 ground = mix(vec3(0.0025), vec3(0.94, 0.96, 0.98), lightMode);
          vec3 ink = pastel * mix(1.0, 0.42, lightMode);
          vec3 dots = mix(ground, ink, halftoneResult.r);
          return vec4(dots * value.a, value.a);
        }
        vec3 color = value.rgb / max(value.a, 0.00001);
        if (toneMapped > 0.5) color = ACESFilmicToneMapping(color);
        return vec4(color * value.a, value.a);
      }
      void main() {
        vec4 value;
        if (mixAmount <= 0.0) {
          value = layer(firstLayer, firstToneMapped, firstPixelated, samplePosition);
        } else {
          vec2 sphereRadius = vec2(137.1785 / 522.0, 137.1785 / 524.411);
          vec2 p = (samplePosition - vec2(261.5985 / 522.0, 1.0 - 262.8045 / 524.411)) / sphereRadius;
          float radial = length(p);
          vec3 normal = surfaceRotation * normalize(vec3(p, sqrt(max(0.0, 1.0 - dot(p, p)))));
          float field = dot(normal, normalize(vec3(0.75, 0.25, 0.60)));
          field += sin(dot(normal, vec3(3.0, 1.0, 2.0))) * sin(dot(normal, vec3(-1.0, 4.0, 2.0))) * 0.16;
          float boundary = mix(-1.4, 1.4, mixAmount);
          float amount = 1.0 - smoothstep(boundary - 0.14, boundary + 0.14, field);
          float distance = (field - boundary) * 5.0;
          float band = exp(-distance * distance);
          float pinned = smoothstep(0.02, 0.22, radial) * (1.0 - smoothstep(0.65, 0.90, radial));
          vec2 tangent = normalize(vec2(-dFdy(field), dFdx(field)) + vec2(0.00001));
          vec2 position = samplePosition + tangent * sphereRadius * 0.035 * band * pinned * sin(mixAmount * 3.141593);
          value = mix(layer(firstLayer, firstToneMapped, firstPixelated, position), layer(secondLayer, secondToneMapped, secondPixelated, position), amount);
        }
        gl_FragColor = vec4(value.rgb / max(value.a, 0.00001), value.a);
        #include <colorspace_fragment>
        #include <premultiplied_alpha_fragment>
      }
    `,
  });
  const geometry = new PlaneGeometry(2, 2);
  const quad = new Mesh(geometry, material);
  quad.frustumCulled = false;
  const scene = new Scene();
  scene.add(quad);
  const camera = new OrthographicCamera(-1, 1, 1, -1, 0, 1);
  const rotation = new Matrix4();
  const toneMapped = mode => mode <= 2 || mode === 5 || mode >= 8 && mode <= 10 ? 1 : 0;
  return {
    resize(width, height) {
      uniforms.width.value = Math.max(1, Math.floor(width));
      uniforms.height.value = Math.max(1, Math.floor(height));
      uniforms.radius.value = 3 * renderer.getPixelRatio();
      for (const target of targets) target.setSize(Math.max(1, Math.floor(width)), Math.max(1, Math.floor(height)));
    },
    async prepare(art, view) {
      const previous = renderer.getRenderTarget();
      try {
        renderer.setRenderTarget(targets[0]);
        return renderer.compileAsync(art, view);
      } finally {
        renderer.setRenderTarget(previous);
      }
    },
    render(art, view, select, from, to, progress, orientation) {
      const previous = renderer.getRenderTarget();
      try {
        select(from);
        renderer.setRenderTarget(targets[0]);
        renderer.render(art, view);
        if (from !== to) {
          select(to);
          renderer.setRenderTarget(targets[1]);
          renderer.render(art, view);
        }
        uniforms.secondLayer.value = targets[from === to ? 0 : 1].texture;
        uniforms.tDiffuse.value = targets[from === 11 || to !== 11 ? 0 : 1].texture;
        uniforms.firstPixelated.value = from === 11 ? 1 : 0;
        uniforms.secondPixelated.value = to === 11 ? 1 : 0;
        uniforms.mixAmount.value = progress;
        if (from !== to) uniforms.surfaceRotation.value.setFromMatrix4(rotation.makeRotationFromQuaternion(orientation)).transpose();
        uniforms.firstToneMapped.value = toneMapped(from);
        uniforms.secondToneMapped.value = toneMapped(to);
        uniforms.toneMappingExposure.value = renderer.toneMappingExposure;
        renderer.setRenderTarget(previous);
        renderer.render(scene, camera);
      } finally {
        renderer.setRenderTarget(previous);
      }
    },
    dispose() {
      for (const target of targets) target.dispose();
      geometry.dispose(); material.dispose();
    },
  };
}
