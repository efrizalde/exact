export default {
  name: 'lantern-isle',
  package: 'exact-game-lantern-isle',
  title: 'Lantern Isle',
  tier: 'whole',
  html: 'web/index.html',
  shaders: 'unlit meshes with vertex colours',
  start: options => ({ paused: false }),
  keys: {},
  allowances: { stable: { sort: 12333 } },
  namesHeld: {
    nightly: ['Args', 'Began', 'Ended', 'Entity', 'Entry', 'Mesh', 'PagedMap', 'PartTint', 'Place', 'Pose', 'Quat', 'Vec3',
      'exact.physics.convex_hull_3d', 'exact.physics.tri_mesh_3d'],
    stable: ['Args', 'Began', 'Ended', 'Entity', 'Entry', 'Mesh', 'PagedMap', 'PartTint', 'Place', 'Pose', 'Quat', 'Vec3',
      'WorldPose', 'exact.physics.convex_hull_3d', 'exact.physics.tri_mesh_3d'],
  },
};
