/** A smaller build needs its own byte records, including in a renamed copy. */
export function qualityRecord(name, quality) {
  if (quality === 'low') return { nightly: `${name}-low-nightly`, stable: `${name}-low-stable` };
}

export default {
  name: 'starter-3d',
  package: 'exact-game-starter-3d',
  title: 'Starter 3D',
  tier: 'capabilities',
  get record() { return qualityRecord(this.name, process.env.EXACT_3D_QUALITY); },
  html: 'web/index.html',
  // The seed a page's world starts from: `SEED` in src/lib.rs, which the build holds this to.
  seed: 1,
  shaders: 'lit 3D solids with shadows and GPU surface effects, grade, filmic tone map and vignette in fixture.wasm',
  start: options => ({ paused: !!options.paused, stride: options.stride ?? 8 }),
  keys: {
    ArrowLeft: 'left', KeyA: 'left',
    ArrowRight: 'right', KeyD: 'right',
    ArrowUp: 'forward', KeyW: 'forward',
    ArrowDown: 'back', KeyS: 'back',
    Space: 'mood',
  },
  // Names a delivery still holds until the engine's owners of them change. Each list only falls.
  namesHeld: {
    nightly: ['Args', 'Atmosphere', 'Entity', 'Environment', 'Fill', 'Grade', 'Lamp', 'Pose', 'Quat', 'Solid', 'Spot', 'ToneMap', 'Vec3', 'Vignette'],
    stable: ['Args', 'Atmosphere', 'Entity', 'Environment', 'Fill', 'Grade', 'Lamp', 'Pose', 'Quat', 'Solid', 'Spot', 'ToneMap', 'Vec3', 'Vignette', 'WorldPose'],
  },
  // Low links fewer slice sorts and uses the default zero limit for float formatting.
  allowances: { stable: process.env.EXACT_3D_QUALITY === 'low'
    ? { sort: 4_091 }
    : { sort: 16_384, float: 18_787 } },
};
