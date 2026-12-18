/** Wharf's page: crates stacked on a pier by a crane, on the planar rigid-body physics, drawn in flat shapes. */
export default {
  name: 'wharf',
  package: 'exact-game-wharf',
  title: 'Wharf',
  // The physics is in no tier's list; its bytes put the page over the capabilities tier's ceiling.
  tier: 'whole',
  html: 'web/index.html',
  shaders: 'shapes in fixture.wasm; the atlas is one white texel',
  start: options => ({ paused: false, seeded: { name: 'None' } }),
  keys: { ArrowLeft: 'left', KeyA: 'left', ArrowRight: 'right', KeyD: 'right', Space: 'drop', ArrowDown: 'drop', KeyS: 'drop' },
  // Names its delivery still holds until their owners change: the engine's hand-written shapes and the paged map's, and the
  // contact phases the collision's refusal names; stable also keeps panic messages' type names. Each only falls.
  namesHeld: {
    nightly: ['Args', 'Began', 'Ended', 'Entity', 'Entry', 'PagedMap', 'Pose', 'Quat', 'Shape', 'Sprite', 'Vec2', 'Vec3'],
    stable: ['Args', 'Began', 'Ended', 'Entity', 'Entry', 'None', 'PagedMap', 'Pose', 'Quat', 'Shape', 'Sprite', 'Vec2', 'Vec3', 'WorldPose'],
  },
  // On stable the physics' and the spatial index's sorts are still linked; each only falls.
  allowances: { stable: { sort: 54_407 } },
};
