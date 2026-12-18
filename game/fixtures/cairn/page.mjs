/** Cairn's page: swept balls thrown at a cairn on a plinth, on the spatial rigid-body physics, drawn from the side in flat shapes. */
export default {
  name: 'cairn',
  package: 'exact-game-cairn',
  title: 'Cairn',
  // The physics is in no tier's list; its bytes put the page over the capabilities tier's ceiling.
  tier: 'whole',
  html: 'web/index.html',
  shaders: 'shapes in fixture.wasm; the atlas is one white texel',
  start: options => ({ paused: false, seeded: { name: 'None' } }),
  keys: { ArrowLeft: 'left', KeyA: 'left', ArrowRight: 'right', KeyD: 'right', Space: 'throw', ArrowUp: 'throw', KeyW: 'throw' },
  // Names its delivery still holds until their owners change: the engine's hand-written shapes, the paged map's and the sealed
  // hull's and mesh's, and the contact phases the collision's refusal names; stable also keeps panic messages' type names.
  // Each only falls.
  namesHeld: {
    nightly: ['Args', 'Began', 'Ended', 'Entity', 'Entry', 'PagedMap', 'Pose', 'Quat', 'Shape', 'Sprite', 'Vec3', 'exact.physics.convex_hull_3d', 'exact.physics.tri_mesh_3d'],
    stable: ['Args', 'Began', 'Ended', 'Entity', 'Entry', 'None', 'PagedMap', 'Pose', 'Quat', 'Shape', 'Sprite', 'Vec3', 'WorldPose',
      'exact.physics.convex_hull_3d', 'exact.physics.tri_mesh_3d'],
  },
  // On stable the physics' and the spatial index's sorts are still linked; each only falls.
  allowances: { stable: { sort: 64_463 } },
};
