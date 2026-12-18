/** Drift's page: the engine's fixture game, the simple 2D tier, checked by the instrumented page. */
export default {
  name: 'drift',
  package: 'exact-game-web-fixture',
  title: 'Drift',
  tier: 'simple',
  html: 'index.html',
  dist: '../dist',
  record: { nightly: 'nightly', stable: 'stable' },
  shaders: 'WGSL strings and palette in fixture.wasm; the atlas is generated at startup',
  start: options => ({ bodies: options.bodies ?? 64, rest: !!options.rest, panic_at: BigInt(options.panic ?? 0) }),
  keys: { ArrowRight: 'right', KeyD: 'right', ArrowLeft: 'left', KeyA: 'left', Space: 'gust' },
  check: { store: 'kept', example: 'refusal_probes', wasm: 'probes.wasm', instrument: true },
  // Names a delivery still holds until their owners change: shapes written by hand in
  // exact-game-math and exact-game-store, core's sentence that names `Args`, looks a
  // producer declares by `type_name`. Stable keeps panic messages' type names. Each only falls.
  namesHeld: {
    nightly: ['Args', 'Entity', 'Mesh', 'PartTint', 'Pose', 'Quat', 'Sprite', 'Tint', 'Vec2', 'Vec3'],
    stable: ['Args', 'Entity', 'Mesh', 'PartTint', 'Pose', 'Quat', 'Sprite', 'Tint', 'Vec2', 'Vec3', 'WorldPose'],
  },
};
