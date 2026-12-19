import { DataTexture, LinearFilter, LinearMipmapLinearFilter, Mesh, MeshPhysicalMaterial, RepeatWrapping, SphereGeometry, SRGBColorSpace } from 'three';

function shellPaint() {
  const width = 1024, height = 512;
  const data = new Uint8Array(width * height * 4);
  const edge = (distance, boundary) => Math.max(0, Math.min(1, (boundary - distance) / 0.006 + 0.5));
  for (let row = 0; row < height; row++) {
    const latitude = (1 - row / (height - 1)) * Math.PI;
    const y = Math.cos(latitude);
    for (let column = 0; column < width; column++) {
      const longitude = column / width * Math.PI * 2;
      const x = -Math.cos(longitude) * Math.sin(latitude);
      const z = Math.sin(longitude) * Math.sin(latitude);
      const red = y > 0;
      const color = red ? [210, 30, 53] : [239, 240, 236];
      const button = z > 0 ? edge(Math.hypot(x, y), 0.18) : 0;
      const band = Math.max(edge(Math.abs(y), 0.043), button);
      const inset = z > 0 ? edge(Math.hypot(x, y), 0.126) : 0;
      const offset = (row * width + column) * 4;
      for (let channel = 0; channel < 3; channel++) {
        const shell = color[channel] * (1 - band) + 28 * band;
        data[offset + channel] = Math.round(shell * (1 - inset) + 237 * inset);
      }
      data[offset + 3] = 255;
    }
  }
  const texture = new DataTexture(data, width, height);
  texture.colorSpace = SRGBColorSpace;
  texture.wrapS = RepeatWrapping;
  texture.magFilter = LinearFilter;
  texture.minFilter = LinearMipmapLinearFilter;
  texture.generateMipmaps = true;
  texture.needsUpdate = true;
  return texture;
}

export function createPokeBall(radius, environment) {
  const texture = shellPaint();
  const geometry = new SphereGeometry(radius, 96, 64);
  const material = new MeshPhysicalMaterial({
    map: texture, metalness: 0.12, roughness: 0.24,
    clearcoat: 0.8, clearcoatRoughness: 0.16,
    envMap: environment.texture, envMapIntensity: 1,
  });
  return {
    mesh: new Mesh(geometry, material), materials: [material],
    dispose() { geometry.dispose(); material.dispose(); texture.dispose(); },
  };
}
