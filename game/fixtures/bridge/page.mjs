/** A host-owned count over the canvas, with valued messages and a held action. */
export default {
  name: 'host-count', package: 'exact-game-bridge', title: 'A world and its HUD', tier: 'simple',
  html: 'web/index.html',
  embed: { html: 'web/embed.html', command: 'commands' },
  shaders: 'a circle in the world; the count and buttons are HTML',
  start: options => ({ names: options.names ?? 1, every: options.every ?? 120, wide: BigInt(options.wide ?? 0), automatic: !!options.automatic, paused: !!options.paused, large: options.large ?? 0 }),
  keys: { KeyD: 'move', ArrowRight: 'move', Space: 'button-only' },
  namesHeld: {
    nightly: ['Args', 'Entity', 'Pose', 'Quat', 'Shape', 'Sprite', 'Vec3'],
    stable: ['Args', 'Entity', 'Pose', 'Quat', 'Shape', 'Sprite', 'Vec3', 'WorldPose'],
  },
};
