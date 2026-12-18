/** Embedded Contract HUD Web page for Plant Life: single-source Rust `plant-life.say` + `hud_json`. */
export default {
  name: 'plant-life-contract-web',
  package: 'exact-game-plant-life-contract-web',
  lookPackage: 'exact-game-plant-life',
  title: 'Plant Life (Contract HUD)',
  tier: 'whole',
  html: 'web/index.html',
  embed: { html: 'web/embed.html', command: 'plant-life.say' },
  assets: '../plant-life/assets',
  looks: '../plant-life/looks',
  made: 'bun ../plant-life/art/pin.mjs ../plant-life/assets/art',
  shaders: 'lit solids and models with the sun\'s shadow cascades, the post producer\'s exposure and tone map, and Contract HUD JSON projection',
  start: options => ({ paused: false, placement: { name: 'World' }, seeded: { name: 'None' } }),
  keys: {
    KeyW: 'north', ArrowUp: 'north', KeyS: 'south', ArrowDown: 'south', KeyA: 'west', ArrowLeft: 'west', KeyD: 'east', ArrowRight: 'east',
    KeyE: 'act', KeyQ: 'water', KeyR: 'refill', KeyF: 'feed', Space: 'jump', KeyZ: 'overview', KeyG: 'smooth',
  },
  namesHeld: {
    nightly: ['Args', 'Atmosphere', 'Clear', 'Emitter3D', 'Entity', 'Environment', 'Fill', 'Fruit', 'Grade', 'Harvest', 'Lamp', 'ModelLook', 'None', 'Outline', 'Plant', 'Pose', 'Quat', 'Rain', 'Refill', 'Shop', 'Snow', 'Solid', 'Spot', 'Storm', 'ToneMap', 'Vec3', 'Water'],
    stable: ['Args', 'Atmosphere', 'Clear', 'Emitter3D', 'Entity', 'Environment', 'Fill', 'Fruit', 'Grade', 'Harvest', 'Lamp', 'ModelLook', 'None', 'Outline', 'Plant', 'Pose', 'Quat', 'Rain', 'Refill', 'Shop', 'Snow', 'Solid', 'Spot', 'Storm', 'ToneMap', 'Vec3', 'Water', 'World', 'WorldPose'],
  },
  allowances: { stable: { sort: 26_000 } },
  away: { topic: 'plant-life.away', most: 30 * 24 * 60 * 60 * 1000 },
  store: { save: 'plant-life-garden', settings: 'plant-life-settings', persist: true },
};
