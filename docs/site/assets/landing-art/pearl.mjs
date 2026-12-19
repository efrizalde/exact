import { BackSide, BufferGeometry, DataTexture, Float32BufferAttribute, Group, InstancedMesh, LinearFilter, LinearMipmapLinearFilter, LineSegments, Matrix4, Mesh, MeshPhysicalMaterial, MeshStandardMaterial, PMREMGenerator, RepeatWrapping, Scene, ShaderMaterial, SphereGeometry } from 'three';
import { RoundedBoxGeometry } from 'three/addons/geometries/RoundedBoxGeometry.js';
import { createSurfaceStyles } from './surface-styles.mjs';
import { createTactileStyles } from './tactile-styles.mjs';
import { createPokeBall } from './poke-ball.mjs';

function studioReflection(renderer, polished = false, lightMode = false) {
  const studio = new Scene();
  const geometry = new SphereGeometry(40, 32, 16);
  const material = new ShaderMaterial({
    side: BackSide, toneMapped: false,
    uniforms: { polished: { value: polished ? 1 : 0 }, lightMode: { value: lightMode ? 1 : 0 } },
    vertexShader: `
      varying vec3 direction;
      void main() {
        direction = position;
        gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
      }
    `,
    fragmentShader: `
      varying vec3 direction;
      uniform float polished;
      uniform float lightMode;
      void main() {
        vec3 n = normalize(direction);
        float key = dot(n, normalize(vec3(-0.65, 0.8, 0.9))) * 0.5 + 0.5;
        float fill = pow(max(dot(n, normalize(vec3(0.8, 0.2, -0.5))), 0.0), 2.0);
        float value = mix(0.12, 0.36, lightMode) + key * mix(0.78, 1.15, lightMode) + fill * 0.18;
        float upper = smoothstep(-0.25, 0.45, n.y * 0.9 - n.x * 0.2);
        float edge = smoothstep(0.35, 0.98, -n.z);
        float silver = mix(0.055, 0.24, lightMode) + upper * mix(0.78, 1.10, lightMode)
          + smoothstep(0.325, 0.875, key) * 0.24 + edge * 0.42;
        gl_FragColor = vec4(vec3(mix(value, silver, polished)), 1.0);
      }
    `,
  });
  studio.add(new Mesh(geometry, material));
  const generator = new PMREMGenerator(renderer);
  try {
    return generator.fromScene(studio);
  } finally {
    generator.dispose(); geometry.dispose(); material.dispose();
  }
}

function lightRim(material, lightMode) {
  const compile = material.onBeforeCompile;
  const cacheKey = material.customProgramCacheKey();
  material.onBeforeCompile = function (shader, renderer) {
    compile.call(this, shader, renderer);
    shader.uniforms.lightMode = lightMode;
    shader.fragmentShader = `uniform float lightMode;\n${shader.fragmentShader}`.replace('#include <opaque_fragment>', `
      float rim = pow(1.0 - clamp(dot(normal, normalize(vViewPosition)), 0.0, 1.0), 3.0);
      outgoingLight = mix(outgoingLight, vec3(2.2), rim * lightMode * 0.85);
      #include <opaque_fragment>
    `);
  };
  material.customProgramCacheKey = () => `${cacheKey}:light-rim`;
}

function filmThickness() {
  const width = 128, height = 64;
  const data = new Uint8Array(width * height * 4);
  for (let row = 0; row < height; row++) {
    const latitude = row / (height - 1) * Math.PI;
    for (let column = 0; column < width; column++) {
      const longitude = column / width * Math.PI * 2;
      const x = Math.sin(latitude) * Math.cos(longitude);
      const y = Math.cos(latitude);
      const z = Math.sin(latitude) * Math.sin(longitude);
      const variation = 0.5 + Math.sin(x * 3.0 + y * 2.5) * 0.25 + Math.sin(z * 3.4 - y * 1.5) * 0.20;
      const offset = (row * width + column) * 4;
      data[offset] = data[offset + 1] = data[offset + 2] = Math.round(variation * 255);
      data[offset + 3] = 255;
    }
  }
  const texture = new DataTexture(data, width, height);
  texture.wrapS = RepeatWrapping;
  texture.magFilter = LinearFilter;
  texture.minFilter = LinearMipmapLinearFilter;
  texture.generateMipmaps = true;
  texture.needsUpdate = true;
  return texture;
}

function voxelSphere(radius, environment) {
  const cell = 12;
  const positions = [];
  const bound = Math.ceil(radius / cell);
  const faces = [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]];
  let extent = 0;
  for (let x = -bound; x <= bound; x++) {
    for (let y = -bound; y <= bound; y++) {
      for (let z = -bound; z <= bound; z++) {
        const distance = Math.hypot(x, y, z) * cell;
        if (distance > radius) continue;
        if (!faces.some(([a, b, c]) => Math.hypot(x + a, y + b, z + c) * cell > radius)) continue;
        positions.push([x * cell, y * cell, z * cell]);
        extent = Math.max(extent, Math.hypot(Math.abs(x * cell) + cell / 2,
          Math.abs(y * cell) + cell / 2, Math.abs(z * cell) + cell / 2));
      }
    }
  }
  const geometry = new RoundedBoxGeometry(cell, cell, cell, 1, 0.7);
  const material = new MeshStandardMaterial({
    color: 0xc7c7c7, roughness: 0.44, metalness: 0.2,
    envMap: environment.texture, envMapIntensity: 0.9,
  });
  const mesh = new InstancedMesh(geometry, material, positions.length);
  const matrix = new Matrix4();
  positions.forEach(([x, y, z], index) => {
    mesh.setMatrixAt(index, matrix.makeTranslation(x, y, z));
  });
  const innerGeometry = new SphereGeometry(radius - cell * 1.5, 32, 24);
  const group = new Group();
  group.add(new Mesh(innerGeometry, material), mesh);
  group.scale.setScalar(radius / extent);
  return {
    mesh: group, material,
    dispose() { mesh.dispose(); geometry.dispose(); innerGeometry.dispose(); material.dispose(); },
  };
}

function skeletonSphere(radius, uniforms) {
  const positions = [], weights = [];
  const point = (latitude, longitude) => [
    radius * Math.cos(latitude) * Math.cos(longitude),
    radius * Math.sin(latitude),
    radius * Math.cos(latitude) * Math.sin(longitude),
  ];
  const segment = (from, to, weight) => {
    positions.push(...from, ...to);
    weights.push(weight, weight);
  };
  for (let row = 1; row < 12; row++) {
    const latitude = -Math.PI / 2 + row * Math.PI / 12;
    for (let step = 0; step < 64; step++) {
      segment(point(latitude, step * Math.PI / 32), point(latitude, (step + 1) * Math.PI / 32), row === 6 ? 1 : 0.6);
    }
  }
  for (let column = 0; column < 12; column++) {
    const longitude = column * Math.PI / 6;
    for (let step = 0; step < 64; step++) {
      segment(point(-Math.PI / 2 + step * Math.PI / 64, longitude),
        point(-Math.PI / 2 + (step + 1) * Math.PI / 64, longitude), column % 3 === 0 ? 1 : 0.6);
    }
  }
  const geometry = new BufferGeometry();
  geometry.setAttribute('position', new Float32BufferAttribute(positions, 3));
  geometry.setAttribute('weight', new Float32BufferAttribute(weights, 1));
  const material = new ShaderMaterial({
    uniforms, transparent: true, depthWrite: false, depthTest: true,
    vertexShader: `
      attribute float weight;
      varying float facing; varying float lineWeight;
      void main() {
        facing = normalize(normalMatrix * position).z;
        lineWeight = weight;
        gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
      }
    `,
    fragmentShader: `
      uniform float lightMode;
      varying float facing; varying float lineWeight;
      void main() {
        float alpha = mix(0.055, 0.90, smoothstep(-0.20, 0.70, facing)) * lineWeight;
        gl_FragColor = vec4(vec3(mix(0.90, 0.035, lightMode)), alpha);
        #include <colorspace_fragment>
      }
    `,
  });
  const fillGeometry = new SphereGeometry(radius, 48, 32);
  const fillMaterial = new ShaderMaterial({
    uniforms, transparent: true, depthWrite: false, depthTest: true,
    vertexShader: `
      varying float facing;
      void main() {
        facing = max(normalize(normalMatrix * normal).z, 0.0);
        gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
      }
    `,
    fragmentShader: `
      uniform float lightMode;
      varying float facing;
      void main() {
        float alpha = 0.045 + (1.0 - facing) * 0.035;
        gl_FragColor = vec4(vec3(mix(0.55, 0.16, lightMode)), alpha);
        #include <colorspace_fragment>
      }
    `,
  });
  const group = new Group();
  const lines = new LineSegments(geometry, material);
  lines.renderOrder = 1;
  group.add(new Mesh(fillGeometry, fillMaterial), lines);
  return {
    mesh: group,
    dispose() { geometry.dispose(); material.dispose(); fillGeometry.dispose(); fillMaterial.dispose(); },
  };
}

export function pearl(uniforms, renderer) {
  const environment = studioReflection(renderer);
  const chromeEnvironment = studioReflection(renderer, true);
  const lightEnvironment = studioReflection(renderer, false, true);
  const lightChromeEnvironment = studioReflection(renderer, true, true);
  const radius = 142.164;
  const surface = new SphereGeometry(radius, 64, 48);
  const material = new MeshStandardMaterial({
    color: 0xf5f5f5, metalness: 0, roughness: 0.72,
    envMap: chromeEnvironment.texture, envMapIntensity: 1.1,
    depthTest: true, depthWrite: true,
  });
  const thickness = filmThickness();
  const holographic = new MeshPhysicalMaterial({
    // A darker substrate preserves the thin film's interference colors.
    color: 0x707070, metalness: 1, roughness: 0.18,
    iridescence: 1, iridescenceIOR: 1.6,
    iridescenceThicknessMap: thickness,
    iridescenceThicknessMinimum: 260, iridescenceThicknessMaximum: 620,
    envMap: environment.texture, envMapIntensity: 1.8,
  });
  const painted = createSurfaceStyles(uniforms);
  const voxel = voxelSphere(radius, environment);
  const skeleton = skeletonSphere(radius, uniforms);
  const tactile = createTactileStyles(radius, surface, environment);
  const pokeBall = createPokeBall(radius, environment);
  for (const glossy of [material, holographic, ...tactile.glossyMaterials, ...pokeBall.materials]) {
    lightRim(glossy, uniforms.lightMode);
  }
  const modes = [new Mesh(surface, material), new Mesh(surface, holographic), tactile.balloon,
    new Mesh(surface, painted.pixel), new Mesh(surface, painted.ascii), voxel.mesh,
    new Mesh(surface, painted.oil), skeleton.mesh, tactile.clay, tactile.cell,
    pokeBall.mesh, new Mesh(surface, painted.mosaic)];
  const physicalMaterials = [holographic, voxel.material, ...tactile.materials, ...pokeBall.materials];
  let currentLightMode;
  const sphere = new Group();
  sphere.add(...modes);
  modes.forEach((mesh, index) => { mesh.visible = index === 0; });
  sphere.scale.setScalar(0.9);
  sphere.renderOrder = 0;
  return {
    sphere,
    revealStyle(mode, rotation) {
      if (mode === 2) tactile.balloon.quaternion.copy(rotation).invert();
    },
    update(rotation, mode = 0) {
      const lightMode = uniforms.lightMode.value > 0.5;
      if (currentLightMode !== lightMode) {
        currentLightMode = lightMode;
        material.envMap = (lightMode ? lightChromeEnvironment : chromeEnvironment).texture;
        for (const surface of physicalMaterials) surface.envMap = (lightMode ? lightEnvironment : environment).texture;
        holographic.color.setHex(lightMode ? 0xb8b8b8 : 0x707070);
        holographic.iridescence = lightMode ? 0.78 : 1;
        holographic.envMapIntensity = lightMode ? 1.35 : 1.8;
        voxel.material.color.setHex(lightMode ? 0xd4d4d4 : 0xc7c7c7);
      }
      const reveal = uniforms.reveal.value;
      const progress = Math.max(0, Math.min(1, reveal / 0.3));
      const growth = progress * progress * (3 - 2 * progress);
      const materialProgress = Math.max(0, Math.min(1, (reveal - 0.3) / 0.4));
      const chrome = materialProgress * materialProgress * (3 - 2 * materialProgress);
      sphere.scale.setScalar((0.9 + growth * 0.1) * uniforms.squeeze.value);
      material.metalness = chrome;
      material.roughness = 0.72 - chrome * 0.704;
      material.envMapRotation.set(0, 0, 0);
      holographic.envMapRotation.copy(material.envMapRotation);
      voxel.material.envMapRotation.copy(material.envMapRotation);
      tactile.update(material.envMapRotation, reveal, mode === 9);
      for (const part of pokeBall.materials) part.envMapRotation.copy(material.envMapRotation);
      for (let index = 0; index < modes.length; index++) modes[index].visible = index === mode;
    },
    dispose() {
      surface.dispose();
      material.dispose(); holographic.dispose(); painted.dispose();
      pokeBall.dispose();
      thickness.dispose();
      voxel.dispose(); skeleton.dispose(); tactile.dispose();
      environment.dispose(); chromeEnvironment.dispose();
      lightEnvironment.dispose(); lightChromeEnvironment.dispose();
    },
  };
}
