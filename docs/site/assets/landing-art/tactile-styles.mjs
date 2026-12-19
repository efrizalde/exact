import { DataTexture, Group, LinearFilter, LinearMipmapLinearFilter, LinearSRGBColorSpace, Mesh, MeshPhysicalMaterial, MeshStandardMaterial, RepeatWrapping, SphereGeometry } from 'three';
import { ImprovedNoise } from 'three/addons/math/ImprovedNoise.js';

function finishTexture(data, width, height) {
  const texture = new DataTexture(data, width, height);
  texture.colorSpace = LinearSRGBColorSpace;
  texture.wrapS = RepeatWrapping;
  texture.magFilter = LinearFilter;
  texture.minFilter = LinearMipmapLinearFilter;
  texture.generateMipmaps = true;
  texture.needsUpdate = true;
  return texture;
}

function clayTexture() {
  const size = 512;
  const data = new Uint8Array(size * size * 4);
  const colorData = new Uint8Array(size * size * 4);
  const noise = new ImprovedNoise();
  for (let row = 0; row < size; row++) {
    const latitude = row / (size - 1) * Math.PI;
    for (let column = 0; column < size; column++) {
      const longitude = column / size * Math.PI * 2;
      const x = Math.sin(latitude) * Math.cos(longitude);
      const y = Math.cos(latitude);
      const z = Math.sin(latitude) * Math.sin(longitude);
      const mottling = noise.noise(x * 5, y * 5, z * 5);
      const grain = noise.noise(x * 28, y * 28, z * 28);
      const pores = noise.noise(x * 72 + 17, y * 72, z * 72);
      const value = Math.round((0.5 + grain * 0.24 + pores * 0.19) * 255);
      const offset = (row * size + column) * 4;
      data[offset] = data[offset + 1] = data[offset + 2] = value;
      data[offset + 3] = 255;
      const pigment = Math.round((0.86 + mottling * 0.15 + grain * 0.10 + pores * 0.04) * 255);
      colorData[offset] = colorData[offset + 1] = colorData[offset + 2] = pigment;
      colorData[offset + 3] = 255;
    }
  }
  const bump = finishTexture(data, size, size);
  const albedo = finishTexture(colorData, size, size);
  return { bump, albedo, dispose() { bump.dispose(); albedo.dispose(); } };
}

function smileTexture() {
  const width = 1024, height = 512;
  const data = new Uint8Array(width * height * 4);
  for (let row = 0; row < height; row++) {
    const latitude = (1 - row / (height - 1)) * Math.PI;
    const y = Math.cos(latitude);
    for (let column = 0; column < width; column++) {
      const longitude = column / width * Math.PI * 2;
      const x = -Math.cos(longitude) * Math.sin(latitude);
      const z = Math.sin(longitude) * Math.sin(latitude);
      const eye = Math.min(
        Math.hypot((x - 0.29) / 0.072, (y - 0.22) / 0.115),
        Math.hypot((x + 0.29) / 0.072, (y - 0.22) / 0.115),
      ) - 1;
      const angle = Math.max(-2.88, Math.min(-0.26, Math.atan2(y - 0.055, x)));
      const smile = Math.hypot(x - Math.cos(angle) * 0.47, y - 0.055 - Math.sin(angle) * 0.47) - 0.036;
      const distance = Math.min(eye * 0.072, smile);
      const ink = z > 0 ? Math.max(0, Math.min(1, 0.5 - distance / 0.006)) : 0;
      const value = Math.round(255 * (1 - ink * 0.995));
      const offset = (row * width + column) * 4;
      data[offset] = data[offset + 1] = data[offset + 2] = value;
      data[offset + 3] = 255;
    }
  }
  return finishTexture(data, width, height);
}

function cellSphere(radius, environment, membraneTexture) {
  const group = new Group();
  const membraneGeometry = new SphereGeometry(radius, 64, 48);
  const material = new MeshPhysicalMaterial({
    color: 0xffffff, metalness: 0, roughness: 0.18,
    transparent: true, opacity: 0.12, depthWrite: false, ior: 1.32,
    bumpMap: membraneTexture, bumpScale: 0.04,
    clearcoat: 0.24, clearcoatRoughness: 0.22,
    iridescence: 0.18, iridescenceIOR: 1.25,
    iridescenceThicknessMinimum: 140, iridescenceThicknessMaximum: 230,
    envMap: environment.texture, envMapIntensity: 0.9,
  });
  material.onBeforeCompile = shader => {
    shader.fragmentShader = shader.fragmentShader.replace('#include <normal_fragment_begin>', `
      #include <normal_fragment_begin>
      float membraneEdge = pow(1.0 - clamp(dot(normal, normalize(vViewPosition)), 0.0, 1.0), 1.6);
      diffuseColor.a = mix(opacity, 0.82, membraneEdge);
      diffuseColor.rgb *= mix(vec3(0.91, 0.96, 1.0), vec3(1.0, 0.62, 0.40), membraneEdge * 0.7);
      totalEmissiveRadiance += vec3(1.0, 0.43, 0.20) * membraneEdge * 0.40;
      totalEmissiveRadiance += vec3(1.0, 0.81, 0.61) * pow(membraneEdge, 5.0) * 0.75;
    `);
  };
  material.customProgramCacheKey = () => 'warm-cell-membrane';
  const innerMaterials = [0xc53d67, 0xed7891, 0xaa2e55].map(color => new MeshPhysicalMaterial({
    color, roughness: 0.54, metalness: 0,
    sheen: 0.5, sheenColor: 0xf2a1b2, sheenRoughness: 0.8,
    envMap: environment.texture, envMapIntensity: 0.95,
  }));
  for (const inner of innerMaterials) {
    inner.onBeforeCompile = shader => {
      shader.fragmentShader = shader.fragmentShader.replace('#include <normal_fragment_begin>', `
        #include <normal_fragment_begin>
        float innerLight = max(dot(normal, normalize(vec3(-0.65, 0.8, 0.9))), 0.0);
        diffuseColor.rgb *= 0.48 + innerLight * 0.52;
      `);
    };
    inner.customProgramCacheKey = () => 'cell-inner-depth';
  }
  const innerGeometry = new SphereGeometry(1, 40, 28);
  const vertices = innerGeometry.attributes.position;
  for (let i = 0; i < vertices.count; i++) {
    const x = vertices.getX(i), y = vertices.getY(i), z = vertices.getZ(i);
    const dimple = 1 - 0.42 * Math.exp(-(x * x + y * y) * 5);
    const fold = 1 + Math.sin(y * 5 + x * 3) * 0.065;
    vertices.setXYZ(i, x * fold, y, z * dimple);
  }
  innerGeometry.computeVertexNormals();
  const forms = [
    { position: [-0.27, 0.14, 0.25], scale: [0.29, 0.25, 0.22], rotation: [0.65, -0.55, -0.3] },
    { position: [0.30, -0.26, 0.20], scale: [0.24, 0.20, 0.16], rotation: [0.5, 0.9, 0.5] },
    { position: [0.17, 0.37, -0.24], scale: [0.22, 0.18, 0.15], rotation: [0.5, 0.3, 0.9] },
    { position: [-0.43, -0.30, -0.12], scale: [0.20, 0.16, 0.14], rotation: [-0.4, 0.7, -0.8] },
    { position: [0.44, 0.10, -0.18], scale: [0.17, 0.21, 0.16], rotation: [0.8, -0.3, 0.4] },
    { position: [-0.18, 0.48, -0.26], scale: [0.16, 0.13, 0.12], rotation: [-0.6, -0.8, 0.2] },
    { position: [-0.13, -0.48, 0.10], scale: [0.18, 0.15, 0.12], rotation: [0.3, 0.6, -0.5] },
    { position: [0.02, -0.05, -0.43], scale: [0.23, 0.20, 0.16], rotation: [-0.5, 0.2, 0.7] },
  ];
  const blobs = forms.map((form, index) => {
    const blob = new Mesh(innerGeometry, innerMaterials[index % innerMaterials.length]);
    blob.position.fromArray(form.position).multiplyScalar(radius);
    blob.scale.fromArray(form.scale).multiplyScalar(radius);
    blob.rotation.set(...form.rotation);
    group.add(blob);
    return blob;
  });
  group.add(new Mesh(membraneGeometry, material));
  return {
    group, membrane: material, materials: [material, ...innerMaterials],
    update(time) {
      for (const [index, blob] of blobs.entries()) {
        const form = forms[index], phase = index * 2.1;
        const drift = time * 0.55 + phase;
        blob.position.set(
          form.position[0] + Math.sin(drift) * 0.035,
          form.position[1] + Math.cos(drift * 0.73 + phase) * 0.028,
          form.position[2] + Math.sin(drift * 0.61 - phase) * 0.045,
        ).multiplyScalar(radius);
        blob.rotation.set(
          form.rotation[0] + Math.sin(drift * 0.7) * 0.12,
          form.rotation[1] + Math.cos(drift * 0.8) * 0.14,
          form.rotation[2] + Math.sin(drift * 0.6) * 0.08,
        );
        blob.scale.fromArray(form.scale).multiplyScalar(radius * (1 + Math.sin(drift * 0.9) * 0.018));
      }
    },
    dispose() {
      membraneGeometry.dispose(); material.dispose();
      innerGeometry.dispose();
      for (const inner of innerMaterials) inner.dispose();
    },
  };
}

export function createTactileStyles(radius, surface, environment) {
  const clayMaps = clayTexture();
  const clayMaterial = new MeshStandardMaterial({
    color: 0xc77b5b, metalness: 0, roughness: 0.88,
    map: clayMaps.albedo, bumpMap: clayMaps.bump, bumpScale: 2.2,
    envMap: environment.texture, envMapIntensity: 1,
  });
  const smile = smileTexture();
  const balloonMaterial = new MeshPhysicalMaterial({
    color: 0xffd51e, map: smile, metalness: 0, roughness: 0.12,
    clearcoat: 0.8, clearcoatRoughness: 0.08, ior: 1.46,
    envMap: environment.texture, envMapIntensity: 1,
  });
  const cell = cellSphere(radius, environment, clayMaps.bump);
  const materials = [clayMaterial, ...cell.materials, balloonMaterial];
  return {
    materials, glossyMaterials: [cell.membrane, balloonMaterial],
    clay: new Mesh(surface, clayMaterial), cell: cell.group, balloon: new Mesh(surface, balloonMaterial),
    update(rotation, time, animateCell) {
      if (animateCell) cell.update(time);
      for (const material of materials) material.envMapRotation.copy(rotation);
    },
    dispose() {
      clayMaps.dispose(); clayMaterial.dispose(); smile.dispose();
      balloonMaterial.dispose(); cell.dispose();
    },
  };
}
