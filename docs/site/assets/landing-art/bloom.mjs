import { Group } from 'three';
import { pearl } from './pearl.mjs';

export function bloom(renderer) {
  const uniforms = { reveal: { value: 0 }, squeeze: { value: 1 }, pixelScale: { value: 1 }, lightMode: { value: 1 } };
  const core = pearl(uniforms, renderer);
  const group = new Group();
  group.add(core.sphere);
  return {
    group, uniforms, duration: 0.7, rotationStartsAt: 0.7,
    update(mode) { core.update(group.quaternion, mode); },
    revealStyle(mode) { core.revealStyle(mode, group.quaternion); },
    dispose() { core.dispose(); },
  };
}
