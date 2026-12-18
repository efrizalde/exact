/** Embedded Contract HUD WebGPU page for Vector Swarm: compute-culled DrawIndexedIndirect + exact-gpu-painter Slice 2 EXGL + WebCanvas2D OS text bridge + GPU Gaussian blur. */
export default {
  name: 'vector-swarm-contract-web',
  package: 'exact-game-vector-swarm-contract-web',
  title: 'Vector Swarm (WebGPU)',
  tier: 'simple',
  html: 'web/index.html',
  embed: { html: 'web/embed.html', command: 'vector-swarm.say' },
  osText: true,
  compute: true,
  shaders: 'compute drone culling, instanced neon star mesh, exact-gpu-painter coverage/glyph/blur WGSL shaders, and WebCanvas2D OffscreenCanvas text shaping',
  start: options => ({ initial_drones: options.initial_drones ?? 24 }),
  keys: {},
  namesHeld: {
    nightly: ['Args', 'Drone', 'Entity', 'Pose', 'Quat', 'Sprite', 'Vec3'],
    stable: ['Args', 'Drone', 'Entity', 'Pose', 'Quat', 'Sprite', 'Vec3', 'WorldPose'],
  },
  allowances: {
    stable: { sort: 30_000, float: 26_000 },
  },
};
