// The launcher supplies `ship` separately so command tests need no page optimizer
// (LLP 1183.009 O4). Before a build, check the engine pin and the crates Cargo resolved.
import { existsSync, readFileSync, rmSync, writeFileSync, writeSync } from 'node:fs';
import { join, relative, resolve, sep } from 'node:path';
import { inspect } from './inspect.mjs';
import { cargoEnv, checkCargo, engineState, holds, readGame, Refusal, resolvedPackages, sourced } from './line.mjs';
import { movedManifest, relink, scaffold, seedLock } from './new.mjs';

/** The engine checkout this tool is in. */
export const ENGINE = resolve(import.meta.dir, '../..');

/** Runs a program with the terminal's output, in the environment given, refusing a failure. */
export async function run(command, { cwd, env = process.env } = {}) {
  const child = Bun.spawn(command, { cwd, stdout: 'inherit', stderr: 'inherit', env: { ...env, CARGO_BUILD_JOBS: env.CARGO_BUILD_JOBS ?? '4' } });
  if (await child.exited !== 0) throw new Refusal(`${command.slice(0, 3).join(' ')} … failed`, 'read its output above');
}

/** Cargo's arguments that name the game: its own manifest and lock, or its package in the engine's workspace. */
const cargoOf = game => game.own ? ['--locked', '--manifest-path', game.file] : ['--manifest-path', join(game.engine, 'game/Cargo.toml'), '-p', game.name];

/** `game test [filter]`: the game's hostless tests. A filter that names no test is refused with the names. */
export async function test(game, [filter], { env = process.env } = {}) {
  const cargo = cargoEnv(game, [], env);
  const listing = Bun.spawn(['cargo', 'test', ...cargoOf(game), '--', '--list', '--format', 'terse'], { cwd: game.dir, stdout: 'pipe', stderr: 'inherit', env: { ...cargo, CARGO_BUILD_JOBS: cargo.CARGO_BUILD_JOBS ?? '4' } });
  const [text, code] = await Promise.all([new Response(listing.stdout).text(), listing.exited]);
  if (code !== 0) throw new Refusal('the game\'s tests did not build', 'read the compiler\'s output above');
  const names = text.split('\n').filter(line => line.endsWith(': test')).map(line => line.slice(0, -': test'.length)), selected = names.filter(name => !filter || name.includes(filter));
  if (!selected.length) throw new Refusal(`no test's name holds ${JSON.stringify(filter ?? '')}; the tests are ${names.join(', ') || 'none'}`, names.length ? `./game test ${names[0]}` : 'write a #[test] in tests/game.rs');
  console.log(`test: found ${names.length}, selected ${selected.length}`);
  await run(['cargo', 'test', ...cargoOf(game), ...(filter ? [filter] : [])], { cwd: game.dir, env: cargo });
}

/** `game prove`: the drive's hashes on this machine and as wasm32, through the engine's proof,
 * each as three histories that must agree: uninterrupted, from a save loaded back at its start
 * and at every pin, and from a fresh start in a process that already ran it. */
export async function prove(game, _, { env = process.env } = {}) {
  if (!existsSync(join(game.dir, 'examples/drive.rs'))) throw new Refusal('the game has no examples/drive.rs, the drive a proof runs', 'write one as the starter has it: exact_game_scenario::drive_program::<TheGame>(drive)');
  await run([join(game.engine, 'game/scripts/architectures'), ...(game.own ? ['--game', game.dir] : []), '--histories', game.name, 'drive'], { cwd: game.dir, env: cargoEnv(game, [], env) });
}

/** Select by directory because another game can share the page name. Pin both toolchains
 * explicitly so the environment cannot override them. Both run the requested checks.
 * Only a standalone game's first stable record can use the starter's allowance. */
export function deliveries(game, allowance = [], checks = []) {
  const dir = game.own ? game.dir : relative(game.engine, game.dir).split(sep).join('/'), build = join(game.engine, 'game/web/build.mjs');
  const nightly = existsSync(build) && readFileSync(build, 'utf8').match(/^export const NIGHTLY = '(nightly-\d{4}-\d{2}-\d{2})';$/m)?.[1];
  if (!nightly) throw new Refusal(`${build} does not state the engine's pinned nightly`, "state it there as export const NIGHTLY = 'nightly-YYYY-MM-DD';");
  return [['stable', ...(game.own ? allowance : [])], [nightly]].map(toolchain => ['--game', dir, '--toolchain', ...toolchain, '--check', ...(game.own ? ['--record'] : []), ...checks]);
}

/** `game engine --at <path>` points the game at a checkout; `game engine <commit>` moves its line
 * there, with the toolchain file, the manifest's engine keys (and no other byte of it) and a lock
 * seeded again, and keeps the move only where `test` and `prove` pass. */
async function engine(game, [first, path], seams) {
  const { state, resolved = resolvedPackages, commands, lock = seedLock, env, home } = seams;
  if (first === '--at' && path) return console.log(`engine: engine -> ${relink(game, path, { ...seams, lock })}`);
  if (!/^[0-9a-f]{40}$/.test(first ?? '') || !game.own) throw new Refusal('engine takes --at <an engine checkout>, or the 40 hex digits of the commit a game of its own workspace moves to', './game engine --at <path>, or ./game engine $(git -C engine rev-parse HEAD)');
  checkCargo(game.dir, env, home);
  const { commit } = state(game.engine);
  if (commit !== first) throw new Refusal(`the engine checkout is at ${commit}, but you requested ${first}`, `git -C engine checkout ${first} && ./game engine ${first}`);
  const kept = ['Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml'].map(name => [join(game.dir, name), existsSync(join(game.dir, name)) ? readFileSync(join(game.dir, name)) : null]);
  const restore = () => { for (const [file, bytes] of kept) if (bytes) writeFileSync(file, bytes); else rmSync(file, { force: true }); };
  try {
    writeFileSync(game.file, movedManifest(readFileSync(game.file, 'utf8'), Bun.TOML.parse(readFileSync(join(game.engine, 'game/Cargo.toml'), 'utf8')), first));
    writeFileSync(join(game.dir, 'rust-toolchain.toml'), readFileSync(join(game.engine, 'rust-toolchain.toml')));
    lock(game.dir, game.engine, env);
    const moved = readGame(game.dir);
    holds(moved, state, { env, home });
    sourced(moved, resolved(moved, env));
    await commands.test(moved, [], seams);
    await commands.prove(moved, [], seams);
  } catch (error) { restore(); throw error; }
  console.log(`engine: the game is at ${first}`);
}

const dev = async (game, args, seams) => {
  const { dev: runDev } = await import('./loop.mjs');
  return runDev(game, args, seams);
};
// A reader that closes early (a pager, `head`) ends the print.
export const stripPublishedBanner = text =>
  text.replace(/^(?:<!--\s*Published on exact\.expo\.dev\b[^\r\n]*?-->[ \t]*(?:\r?\n)+)+/, '');

const guide = game => {
  const bytes = Buffer.from(stripPublishedBanner(readFileSync(join(game.engine, 'game/GUIDE.md'), 'utf8')), 'utf8');
  try { for (let at = 0; at < bytes.length;) at += writeSync(1, bytes, at); } catch (error) { if (error.code !== 'EPIPE') throw error; }
};

/** The commands of a game's directory. Each runs only after the engine line holds, but
 * `engine`, which is the fix a refusal of the line names. */
export const NAMES = ['test', 'prove', 'inspect', 'ship', 'dev', 'guide', 'engine'];
/** The commands that compile. Each asks Cargo first what it would build the engine's crates from (`sourced`). */
export const BUILDS = ['test', 'prove', 'inspect', 'ship', 'dev'];
/** Their bodies, but `ship`'s. */
export const BODIES = { test, prove, inspect, dev, guide, engine };
const USAGE = 'usage: game new <dir> [--starter <kind>] [--member] | game [--dir <game>] test [filter] | prove | inspect | ship [--webgpu hardware|software] | dev | guide | engine --at <path> | engine <commit>';

/** Runs one command line with the bodies in `commands`, one for each of `NAMES`. A check
 * doubles how the engine checkout is read (`state`), the check itself (`held`), what Cargo
 * resolves (`resolved`), the bodies, how a lock is seeded (`lock`), and the environment and
 * Cargo's home as a command finds them (`env`, `home`); a body is given the game, its arguments
 * and these. */
export async function main(argv, { cwd = process.cwd(), state = engineState, held = holds, resolved = resolvedPackages, commands, lock, env = process.env, home } = {}) {
  const at = argv.indexOf('--dir'), dir = at >= 0 ? argv[at + 1] : cwd, [command, ...rest] = at >= 0 ? argv.toSpliced(at, 2) : argv;
  if (command === 'new') {
    const options = { '--starter': '2d' }, places = [];
    for (let i = 0; i < rest.length; i++) if (rest[i] === '--member') options.member = true; else if (rest[i] === '--starter') options['--starter'] = rest[++i] ?? ''; else places.push(rest[i]);
    if (places.length !== 1 || places[0].startsWith('-')) throw new Refusal('new takes one directory', USAGE);
    const made = scaffold({ engine: ENGINE, dir: resolve(cwd, places[0]), kind: options['--starter'], member: !!options.member, state, resolved, env, home, ...(lock ? { lock } : {}) });
    console.log(`new: ${made.name} in ${made.dir}${made.member ? `, a member of ${made.member}` : `, on the engine at ${made.commit}`}\n${made.wrote.map(file => `  ${file}`).join('\n')}\nnext: cd ${relative(cwd, made.dir) || '.'} && ./game test`);
    return made;
  }
  if (!NAMES.includes(command ?? '')) throw new Refusal(command ? `game has no command ${JSON.stringify(command)}` : 'no command given', USAGE);
  const game = readGame(dir);
  if (command !== 'engine') held(game, state, { env, home });
  if (command === 'dev' && rest.some(a => a.startsWith('-') && !['--window', '--port', '--once'].includes(a))) {
    throw new Refusal(`game dev has no option ${JSON.stringify(rest.find(a => a.startsWith('-') && !['--window', '--port', '--once'].includes(a)))}`, 'game dev [--window] [--port N] [--once]');
  }
  if (command === 'ship' && rest.length && (rest.length !== 2 || rest[0] !== '--webgpu' || !['hardware', 'software'].includes(rest[1]))) {
    throw new Refusal('invalid ship options', './game ship [--webgpu hardware|software]');
  }
  if (game.own && BUILDS.includes(command)) sourced(game, resolved(game, env));
  return commands[command](game, rest, { cwd, state, resolved, commands, env, home, ...(lock ? { lock } : {}) });
}
