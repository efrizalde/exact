// LLP 1183.009 §5, law 2. Every command refuses a broken engine pin and names the fix.
// Each case gets a copy of the same scaffold and its own real Git checkout.
// Two seeds bypass the check or resolve a fresh lock in place of the engine's.
import { afterAll, describe, setDefaultTimeout, test } from 'bun:test';
import assert from 'node:assert/strict';
import { stat, utimes } from 'node:fs/promises';
import { appendFileSync, cpSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, readlinkSync, rmSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { BODIES, main as command, NAMES, stripPublishedBanner } from '../tool.mjs';
import { assertLock, cargoEnv, engineState, holds, INPUTS, OUTPUTS, readGame, Refusal } from '../line.mjs';
import { gained, scaffold as copy } from '../new.mjs';
import { apart, copiedLock, ENGINE, git, scratch, scratched, scratchEngine, unconfigured } from './games.mjs';

setDefaultTimeout(60_000); // a watchdog for a hang, and no bound on work

// Most scratch engines contain no crate. The shader case uses real Cargo with an empty home.
const main = (argv, options = {}) => command(argv, { ...scratched, ...options }), scaffold = options => copy({ ...scratched, ...options });

const root = scratch('line'), read = (...path) => readFileSync(join(...path), 'utf8');
afterAll(root.remove);
const template = scaffold({ engine: scratchEngine(join(root.dir, 'seed')), dir: join(root.dir, 'skiff'), lock: copiedLock, env: {} }).dir;
rmSync(join(template, 'engine'));

function fresh() {
  const at = mkdtempSync(join(root.dir, 'case-')), engine = scratchEngine(at);
  const game = join(at, 'skiff');
  cpSync(template, game, { recursive: true });
  symlinkSync(engine, join(game, 'engine'), 'dir');
  return { at, engine, game };
}
const edit = (file, from, to) => { const text = read(file); assert(text.includes(from), `${file} holds ${from}`); writeFileSync(file, text.replace(from, to)); };
/** A crate the engine's lock names once and takes from a registry, with a version it does not name. */
const packages = Bun.TOML.parse(read(template, 'Cargo.lock')).package;
const pinned = packages.find(p => p.checksum && packages.filter(q => q.name === p.name).length === 1);
const crate = { ...pinned, other: `${pinned.version.split('.')[0]}.999.0`, entry: `name = "${pinned.name}"\nversion = "${pinned.version}"` };
const escaped = text => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

const wrongSource = new RegExp(`^Cargo\\.lock holds ${escaped(crate.name)} ${escaped(crate.version)} from another source, or with another checksum, than the engine's lock; fix: rm Cargo\\.lock && \\./game engine --at engine, which seeds the lock again from the engine's$`);
const RAN = NAMES.filter(name => name !== 'engine');
/** The commands' bodies replaced by a record of what ran: the check before them is the tool's own. */
function spied() {
  const ran = [];
  return { ran, commands: Object.fromEntries(NAMES.map(name => [name, name === 'engine' ? BODIES.engine : async () => { ran.push(name); }])) };
}
/** Law 2 for one broken line: each command refuses with `refusal` and a fix, and none runs. */
async function everyCommandRefuses(game, refusal, seams = {}) {
  // The checkout is read by Git once for the five commands: nothing changes it between them.
  const read = new Map(), state = engine => read.get(engine) ?? read.set(engine, engineState(engine)).get(engine);
  for (const command of RAN) {
    const { ran, commands } = spied();
    let error;
    try { await main(['--dir', game, command], { commands, state, ...seams }); } catch (thrown) { error = thrown; }
    assert.deepEqual(ran, [], `${command} ran with the line broken`);
    assert(error instanceof Refusal, `${command}: ${error}`);
    assert.match(error.message, refusal, command);
    assert.match(error.message, /; fix: \S/, command);
  }
}

/** Each way the line breaks: what is done to the engine or the game, and the refusal it earns. */
const BROKEN = {
  'the checkout at another commit': ({ engine }) => {
    const was = git(engine, 'rev-parse', 'HEAD').trim();
    git(engine, 'commit', '--quiet', '--allow-empty', '-m', 'another');
    const now = git(engine, 'rev-parse', 'HEAD').trim();
    return new RegExp(`^the engine checkout is at ${now}, and Cargo\\.toml names ${was}; fix: git -C engine checkout ${was}, or move the game to that commit with \\./game engine ${now}$`);
  },
  'a file changed under game/': ({ engine }) => {
    appendFileSync(join(engine, 'game/starter/2d/src/lib.rs'), '// changed\n');
    return /^1 of the engine's build inputs differ from its commit \(game\/starter\/2d\/src\/lib\.rs\); fix: put them back with git -C engine restore --source HEAD --staged --worktree -- game gpu android\/shell Cargo\.toml rust-toolchain\.toml package\.json bun\.lock \(an untracked file is removed by hand\), or commit them there and run \.\/game engine <that commit>$/;
  },
  'a file added under gpu/, which no commit holds': ({ engine }) => {
    writeFileSync(join(engine, 'gpu/added.txt'), 'new\n');
    return /^1 of the engine's build inputs differ from its commit \(gpu\/added\.txt\); fix: put them back/;
  },
  'a file added under android/shell/, the Android host\'s path dependency': ({ engine }) => {
    mkdirSync(join(engine, 'android/shell/src'), { recursive: true });
    writeFileSync(join(engine, 'android/shell/src/lib.rs'), '// added\n');
    return /^1 of the engine's build inputs differ from its commit \(android\/shell\/src\/lib\.rs\); fix: put them back/;
  },
  'the root manifest, whose package fields the shell takes, added': ({ engine }) => {
    writeFileSync(join(engine, 'Cargo.toml'), '[workspace.package]\nedition = "2021"\n');
    return /^1 of the engine's build inputs differ from its commit \(Cargo\.toml\); fix: put them back/;
  },
  'a build script added under game/ and hidden by an ignore rule of this checkout alone': ({ engine }) => {
    writeFileSync(join(engine, 'game/starter/2d/build.rs'), 'fn main() {}\n');
    appendFileSync(join(engine, '.git/info/exclude'), 'build.rs\n');
    return /^1 of the engine's build inputs differ from its commit \(game\/starter\/2d\/build\.rs\); fix: put them back/;
  },
  'a directory of sources added under gpu/ and ignored whole': ({ engine }) => {
    mkdirSync(join(engine, 'gpu/extra/src'), { recursive: true });
    writeFileSync(join(engine, 'gpu/extra/src/lib.rs'), '');
    appendFileSync(join(engine, '.git/info/exclude'), '/gpu/extra/\n');
    return /^1 of the engine's build inputs differ from its commit \(gpu\/extra\/\); fix: put them back/;
  },
  'a file removed under gpu/ and staged': ({ engine }) => {
    git(engine, 'rm', '--quiet', 'gpu/input.txt');
    return /^1 of the engine's build inputs differ from its commit \(gpu\/input\.txt\); fix: put them back/;
  },
  'the root toolchain file changed': ({ engine }) => {
    appendFileSync(join(engine, 'rust-toolchain.toml'), '# changed\n');
    return /^1 of the engine's build inputs differ from its commit \(rust-toolchain\.toml\); fix: put them back/;
  },
  'both JavaScript manifests changed': ({ engine }) => {
    for (const file of ['package.json', 'bun.lock']) appendFileSync(join(engine, file), '\n');
    return /^2 of the engine's build inputs differ from its commit \(bun\.lock, package\.json\); fix: put them back/;
  },
  'more inputs changed than a refusal lists': ({ engine }) => {
    for (const file of ['gpu/a', 'gpu/b', 'gpu/c', 'gpu/d']) writeFileSync(join(engine, file), 'new\n');
    return /^4 of the engine's build inputs differ from its commit \(gpu\/a, gpu\/b, gpu\/c, …\); fix: put them back/;
  },
  "the game's toolchain file not the engine's": ({ game }) => {
    appendFileSync(join(game, 'rust-toolchain.toml'), '# another\n');
    return /^rust-toolchain\.toml is not the engine's, so a bare cargo here would use another compiler; fix: cp engine\/rust-toolchain\.toml rust-toolchain\.toml$/;
  },
  "the game's toolchain file gone": ({ game }) => {
    rmSync(join(game, 'rust-toolchain.toml'));
    return /^rust-toolchain\.toml is not the engine's.*; fix: cp engine\/rust-toolchain\.toml rust-toolchain\.toml$/;
  },
  'a profile value that is not the engine\'s': ({ game }) => {
    edit(join(game, 'Cargo.toml'), 'overflow-checks = true', 'overflow-checks = false');
    return /^Cargo\.toml's profile\.release\.overflow-checks is false, and the engine's is true; fix: write overflow-checks = true under \[profile\.release\] in Cargo\.toml$/;
  },
  'a profile key the engine does not state': ({ game }) => {
    edit(join(game, 'Cargo.toml'), 'overflow-checks = true', 'overflow-checks = true\nlto = "fat"');
    return /^Cargo\.toml's profile\.release\.lto is "fat", and the engine's is absent; fix: remove lto from \[profile\.release\] in Cargo\.toml$/;
  },
  'a profile key dropped': ({ game }) => {
    edit(join(game, 'Cargo.toml'), '\nopt-level = 1\n', '\n');
    return /^Cargo\.toml's profile\.dev\.opt-level is absent, and the engine's is 1; fix: write opt-level = 1 under \[profile\.dev\] in Cargo\.toml$/;
  },
  'a package field that is not the engine\'s': ({ game }) => {
    edit(join(game, 'Cargo.toml'), 'edition = "2021"', 'edition = "2018"');
    return /^Cargo\.toml's workspace\.package\.edition is "2018", and the engine's is "2021"; fix: write edition = "2021" under \[workspace\.package\] in Cargo\.toml$/;
  },
  'a package field stated in the package, away from the workspace\'s': ({ game }) => {
    edit(join(game, 'Cargo.toml'), 'edition.workspace = true', 'edition = "2018"');
    return /^Cargo\.toml's package\.edition is "2018", and the engine's is "2021"; fix: write edition\.workspace = true under \[package\] in Cargo\.toml$/;
  },
  'a package field stated as a table of its own value': ({ game }) => {
    edit(join(game, 'Cargo.toml'), 'version.workspace = true', 'version = "9.0.0"');
    return /^Cargo\.toml's package\.version is "9\.0\.0", and the engine's is "[^"]+"; fix: write version\.workspace = true under \[package\] in Cargo\.toml$/;
  },
  'a package field dropped from the package': ({ game }) => {
    edit(join(game, 'Cargo.toml'), 'license.workspace = true\n', '');
    return /^Cargo\.toml's package\.license is absent, and the engine's is "[^"]+"; fix: write license\.workspace = true under \[package\] in Cargo\.toml$/;
  },
  'the lock resolving a crate the engine names to another version': ({ game }) => {
    edit(join(game, 'Cargo.lock'), crate.entry, `name = "${crate.name}"\nversion = "${crate.other}"`);
    return new RegExp(`^Cargo\\.lock resolves ${escaped(crate.name)} to ${escaped(crate.other)}, and the engine's lock names ${escaped(crate.version)}; fix: cargo update -p ${escaped(crate.name)}@${escaped(crate.other)} --precise ${escaped(crate.version)}$`);
  },
  'the lock resolving a crate from another source': ({ game }) => {
    edit(join(game, 'Cargo.lock'), `${crate.entry}\nsource = "${crate.source}"`, `${crate.entry}\nsource = "registry+another-index"`);
    return wrongSource;
  },
  'the lock holding another checksum for a crate': ({ game }) => {
    edit(join(game, 'Cargo.lock'), `checksum = "${crate.checksum}"`, `checksum = "${'0'.repeat(64)}"`);
    return wrongSource;
  },
  'no lock': ({ game }) => {
    rmSync(join(game, 'Cargo.lock'));
    return /^the game has no Cargo\.lock, so its builds are held to nothing; fix: \.\/game engine --at engine, which seeds it from the engine's$/;
  },
  'no link': ({ game }) => {
    rmSync(join(game, 'engine'));
    return /engine leads to no engine checkout; fix: \.\/game engine --at <an engine checkout>$/;
  },
  'the engine line gone from the manifest': ({ game }) => {
    edit(join(game, 'Cargo.toml'), /engine = "[0-9a-f]{40}"/.exec(read(game, 'Cargo.toml'))[0], 'engine = "main"');
    return /Cargo\.toml is a workspace of its own and names no engine commit; fix: write \[package\.metadata\.exact-game\] engine = "<the engine checkout's commit, 40 hex digits>"$/;
  },
};

describe('law 2: the engine line holds', () => {
  test('with the line whole, every command runs, and an edit outside the inputs of a build breaks nothing', async () => {
    const { engine, game } = fresh();
    appendFileSync(join(engine, 'notes.txt'), 'edited\n');
    // What a build of the engine writes under its inputs is no input, by its name, whether a rule ignores it or none does.
    for (const made of ['game/target/debug/build.rs', 'game/web/target/x.wasm', 'gpu/target/y', 'game/starter/2d/web/dist/index.html', 'game/starter/2d/target/z', 'game/web/dist-kept/k', 'game/node_modules/m/index.js', 'game/.DS_Store', 'game/fixtures/plant-life/assets/made.bin', 'game/fixtures/look-rows/web/plain/p.html']) {
      mkdirSync(dirname(join(engine, made)), { recursive: true });
      writeFileSync(join(engine, made), 'made\n');
    }
    assert.deepEqual(engineState(engine), { commit: git(engine, 'rev-parse', 'HEAD').trim(), changed: [] });
    for (const command of RAN) {
      const { ran, commands } = spied();
      await main(['--dir', game, command], { commands });
      assert.deepEqual(ran, [command]);
    }
    assert.deepEqual(INPUTS, ['game', 'gpu', 'android/shell', 'Cargo.toml', 'rust-toolchain.toml', 'package.json', 'bun.lock']);
    assert.deepEqual(NAMES.filter(name => name !== 'ship').sort(), Object.keys(BODIES).sort(), 'ship is the one body the entry adds');
  });

  for (const [name, broken] of Object.entries(BROKEN)) {
    test(`${name}: every command refuses and names the fix`, async () => {
      const { engine, game } = fresh();
      await everyCommandRefuses(game, broken({ engine, game }));
    });
  }

  test('a setting of the environment that changes a build, and that no command sets back, is refused by its name', async () => {
    const { game } = fresh(), read = readGame(game), state = () => { throw Error('the environment is read before the checkout'); };
    const changing = ['CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS', 'CARGO_PROFILE_DEV_OPT_LEVEL', 'CARGO_PROFILE_DEV_DEBUG_ASSERTIONS', 'CARGO_PROFILE_RELEASE_LTO', 'CARGO_BUILD_TARGET', 'CARGO_BUILD_RUSTC', 'CARGO_BUILD_RUSTC_WRAPPER', 'CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER', 'CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER', 'CARGO_UNSTABLE_BUILD_STD', 'RUSTC', 'RUSTC_WRAPPER', 'RUSTC_WORKSPACE_WRAPPER', 'RUSTC_BOOTSTRAP'];
    for (const name of changing) assert.throws(() => holds(read, state, { ...apart, env: { PATH: process.env.PATH, [name]: 'false' } }), { message: `the environment sets ${name}, which changes what Cargo builds for this game; fix: unset ${name}` }, name);
    await everyCommandRefuses(game, /^the environment sets CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS, which changes what Cargo builds for this game; fix: unset CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS$/, { env: { ...process.env, CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS: 'false' } });
    // What changes no build is kept, and what a command sets is the command's whatever it was.
    const given = { PATH: '/bin', HOME: '/home', CARGO_HOME: '/cargo', CARGO_BUILD_JOBS: '4', CARGO_INCREMENTAL: '0', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_TERM_COLOR: 'never', RUSTFLAGS: '-C target-cpu=native', CARGO_BUILD_RUSTFLAGS: '-C opt-level=0', CARGO_ENCODED_RUSTFLAGS: '--cfg\x1fother', RUSTDOCFLAGS: '--cfg other', CARGO_TARGET_DIR: '/elsewhere', CARGO_BUILD_TARGET_DIR: '/elsewhere', RUSTUP_TOOLCHAIN: 'nightly' };
    assert.doesNotThrow(() => holds(read, undefined, { ...apart, env: given }));
    assert.deepEqual(cargoEnv(read, ['--cfg', 'exact_architecture'], given), { PATH: '/bin', HOME: '/home', CARGO_HOME: '/cargo', CARGO_BUILD_JOBS: '4', CARGO_INCREMENTAL: '0', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_TERM_COLOR: 'never', CARGO_TARGET_DIR: join(game, 'target', read.line), CARGO_ENCODED_RUSTFLAGS: '--cfg\x1fexact_architecture', CARGO_ENCODED_RUSTDOCFLAGS: '' });
    assert.equal(cargoEnv(read, [], given).CARGO_ENCODED_RUSTFLAGS, '', 'a command that states no flag gives Cargo none, which it reads before any other');
    assert.deepEqual(cargoEnv(readGame(join(dirname(game), 'checkout/game/starter/2d')), [], given), given, 'a member builds as its workspace does');
  });

  test('a Cargo configuration file that changes a build, in the game\'s directory, above it or in Cargo\'s home, is refused by its key', async () => {
    const { at, game } = fresh(), home = join(at, 'cargo-home');
    const stating = (file, text) => { mkdirSync(dirname(file), { recursive: true }); writeFileSync(file, text); return file; };
    const refusal = (file, key) => new RegExp(`^${escaped(file)} states ${escaped(key)}, which changes what Cargo builds for this game; fix: remove ${escaped(key)} from ${escaped(file)}, or move the game out from under ${escaped(dirname(dirname(file)))}$`);
    const cases = [
      [join(game, '.cargo/config.toml'), '[profile.release]\noverflow-checks = false\n', 'profile'],
      [join(at, '.cargo/config.toml'), '[build]\njobs = 2\nrustflags = ["-C", "target-cpu=native"]\ntarget-dir = "/elsewhere"\nrustc-wrapper = "wrapper"\n', 'build.rustc-wrapper'],
      [join(at, '.cargo/config'), '[target.aarch64-apple-darwin]\nrustflags = ["-C", "link-arg=-s"]\nrunner = "wrapper"\n', 'target.aarch64-apple-darwin.runner'],
      [join(game, '.cargo/config.toml'), 'paths = ["/another/core"]\n', 'paths'],
      [join(game, '.cargo/config.toml'), '[patch.crates-io]\nhalf = { path = "/another/half" }\n', 'patch'],
      [join(game, '.cargo/config.toml'), '[env]\nSEED = "2"\n', 'env'],
    ];
    for (const [file, text, key] of cases) {
      stating(file, text);
      await everyCommandRefuses(game, refusal(file, key));
      rmSync(dirname(file), { recursive: true });
    }
    stating(join(home, 'config.toml'), '[build]\ntarget = "wasm32-unknown-unknown"\n');
    assert.throws(() => holds(readGame(game), undefined, { home }), { message: `${join(home, 'config.toml')} states build.target, which changes what Cargo builds for this game; fix: remove build.target from ${join(home, 'config.toml')}, or give CARGO_HOME a directory whose configuration states none` });
    assert.throws(() => holds(readGame(game), undefined, { env: { CARGO_HOME: home } }), /cargo-home\/config\.toml states build\.target/, 'Cargo\'s home is read from the environment');
    assert.throws(() => holds(readGame(game), undefined, { env: { CARGO_HOME: '../cargo-home' } }), /cargo-home\/config\.toml states build\.target/, 'relative to the directory where Cargo runs');
    const alias = join(root.dir, 'game-link');
    symlinkSync(game, alias, 'dir');
    assert.throws(() => holds(readGame(alias), undefined, { env: { CARGO_HOME: '../cargo-home' } }), /cargo-home\/config\.toml states build\.target/, 'Cargo runs in the physical game directory');
    // What a command sets over a file, and what changes no build, are not refused.
    stating(join(home, 'config.toml'), '[build]\njobs = 2\nrustflags = ["-C", "target-cpu=native"]\ntarget-dir = "/elsewhere"\n\n[target.aarch64-apple-darwin]\nrustflags = ["-C", "link-arg=-s"]\n\n[net]\noffline = false\n\n[registries.mirror]\nindex = "sparse+https://mirror.invalid/"\n\n[alias]\nt = "test"\n');
    stating(join(at, '.cargo/config.toml'), '[term]\ncolor = "never"\n');
    assert.doesNotThrow(() => holds(readGame(game), undefined, { home }));
    stating(join(game, '.cargo/config.toml'), 'not toml = = =\n');
    assert.throws(() => holds(readGame(game), undefined, { home }), /skiff\/\.cargo\/config\.toml is not read as TOML \(.*\), so what it changes in a build is not known; fix: write it as Cargo reads it, or remove it$/);
  });

  test('seeded: new and an engine move refuse conflicting Cargo settings before seeding the lock', async () => {
    const { at, engine, game } = fresh(), parent = join(at, 'projects'), dir = join(parent, 'another');
    const env = { RUSTC_WRAPPER: 'missing-wrapper' };
    const lock = () => assert.fail('Cargo ran with a refused compiler wrapper');
    assert.throws(() => scaffold({ engine, dir, env, lock }), /fix: unset RUSTC_WRAPPER$/);
    assert(!existsSync(parent), 'new created a parent before checking Cargo');
    const files = ['Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml'].map(name => join(game, name));
    for (const file of files) await utimes(file, 1, 1);
    await assert.rejects(main(['--dir', game, 'engine', 'a'.repeat(40)], { commands: BODIES, env, lock }), /fix: unset RUSTC_WRAPPER$/);
    for (const file of files) assert.equal((await stat(file)).mtimeMs, 1000, `engine rewrote ${file}`);
  });

  test('seeded: one refusal names the conflicting variables and files with their fixes, never their values', () => {
    const { at, engine, game } = fresh(), home = join(at, 'cargo-home'), file = join(at, '.cargo/config.toml');
    mkdirSync(dirname(file));
    mkdirSync(home);
    writeFileSync(file, '[build]\njobs = 2\ntarget = "other-target"\n');
    writeFileSync(join(home, 'config.toml'), '[env]\nOPTION = "local-value"\n[build]\nrustc-wrapper = "local-path"\n');
    const env = { RUSTC_WRAPPER: 'local-path', CARGO_BUILD_JOBS: '2', CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER: 'local-command' };
    const create = () => copy({ engine, dir: join(at, 'another'), env: { ...env, CARGO_HOME: '../cargo-home' } });
    assert.throws(create, /RUSTC_WRAPPER.*cargo-home\/config\.toml states env, build\.rustc-wrapper/);
    assert.throws(() => holds(readGame(game), undefined, { env, home }), error => {
      assert(error instanceof Refusal);
      const [cause, fix] = error.message.split('; fix: ');
      assert.match(cause, /CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER.*RUSTC_WRAPPER/);
      assert.match(fix, /unset CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER RUSTC_WRAPPER/);
      for (const key of [file, 'build.target', join(home, 'config.toml'), 'env', 'build.rustc-wrapper']) {
        assert(cause.includes(key) && fix.includes(key), key);
      }
      assert.match(fix, /CARGO_HOME/);
      assert.doesNotMatch(error.message, /local-|other-target|JOBS|build.jobs|\n/);
      return true;
    });
  });

  test('test and prove give Cargo the game\'s target directory and the flags they state, whatever the environment held, and prove runs three histories a leg', async () => {
    const { at, game } = fresh(), stubs = join(at, 'stubs'), trace = join(at, 'trace'), module = join(at, 'module.wasm');
    const stub = (name, text) => { mkdirSync(stubs, { recursive: true }); writeFileSync(join(stubs, name), `#!/bin/sh\n${text}`, { mode: 0o755 }); };
    const said = 'printf \'%s|%s|%s|%s|%s\\n\' "$1" "${CARGO_TARGET_DIR-unset}" "$(printf %s "${CARGO_ENCODED_RUSTFLAGS-unset}" | tr \'\\037\' +)" "${RUSTFLAGS-unset}" "${RUSTUP_TOOLCHAIN-unset}" >> "$TRACE"\n';
    const artifact = { reason: 'compiler-artifact', target: { name: 'skiff', kind: ['cdylib'] }, filenames: [module] };
    stub('cargo', `test "$PWD" -ef "$GAME" || exit 1
if [ "$1" = metadata ]; then echo '{"packages":[]}'; exit 0; fi
history=$(printf '%s\\n' "$*" | sed -n 's/.* -- \\([a-z]*\\) .*/\\1/p')
${said.replace('"$1"', '"cargo $1 $history"')}case "$*" in
  build*) echo '${JSON.stringify(artifact)}';;
  *--list*) echo 'starts: test';;
  *" -- write "*) ;;
  *" -- "*) echo '0 0x1234 0x5678';;
esac
`);
    stub('bun', `case "$1" in */line.mjs|*/artifact.mjs) exec "${process.execPath}" "$@";; */optimizer.mjs) exit 0;; esac\necho "wasm \${4:-run}" >> "$TRACE"\necho '0 0x1234 0x5678'\n`);
    stub('uname', 'echo arm64\n');
    stub('arch', 'exit 1\n');
    writeFileSync(module, 'module');
    const env = { PATH: `${stubs}:${process.env.PATH}`, CARGO_HOME: unconfigured, RUSTUP_TOOLCHAIN: 'nightly', TRACE: trace, GAME: game, RUSTFLAGS: '-C target-cpu=native', CARGO_TARGET_DIR: '/elsewhere', CARGO_ENCODED_RUSTFLAGS: '--cfg\x1fother' };
    const traced = async run => { writeFileSync(trace, ''); await run(); return read(trace).trim().split('\n'); }, held = () => {};
    const target = join(game, 'target', readGame(game).line), own = `${target}||unset|unset`;
    assert.deepEqual(await traced(() => main(['--dir', game, 'test'], { commands: BODIES, env, held })), [`cargo test |${own}`, `cargo test |${own}`]);
    // The proof: the native legs with no flag and the wasm32 build with the proof's alone, and each leg as three histories.
    const proof = await traced(() => main(['--dir', game, 'prove'], { commands: BODIES, env, held }));
    assert.deepEqual(proof, [...['write', 'run', 'loaded', 'restarted'].map(mode => `cargo run ${mode}|${own}`), `cargo build |${target}|--cfg+exact_architecture|unset|unset`, ...['run', 'loaded', 'restarted', 'run', 'loaded', 'restarted'].map(history => `wasm ${history}`)]);
    // By the script alone, given the game's directory, the environment is the same.
    const alone = await traced(async () => {
      const child = Bun.spawn(['sh', join(ENGINE, 'game/scripts/architectures'), '--game', game, 'skiff', 'drive'], { stdout: 'pipe', stderr: 'pipe', env });
      assert.equal(await child.exited, 0, await new Response(child.stderr).text());
    });
    assert.deepEqual(alone, [`cargo run write|${own}`, `cargo run run|${own}`, `cargo build |${target}|--cfg+exact_architecture|unset|unset`, 'wasm run', 'wasm run']);
    git(join(game, 'engine'), 'commit', '-q', '--allow-empty', '-m', 'another');
    const refused = Bun.spawnSync(['sh', join(ENGINE, 'game/scripts/architectures'), '--game', game, 'skiff', 'drive'], { env });
    assert.notEqual(refused.exitCode, 0);
    assert.match(refused.stderr.toString(), /the engine checkout is at .* and Cargo.toml names/);
    assert.deepEqual(read(trace).trim().split('\n'), alone, 'direct proof refused before building into the recorded pin');
  });

  test('seeded: with the check skipped, every command runs on a broken line, and the law refuses that', async () => {
    for (const name of ['the checkout at another commit', 'a file changed under game/', 'a profile value that is not the engine\'s', 'the lock resolving a crate the engine names to another version']) {
      const { engine, game } = fresh(), refusal = BROKEN[name]({ engine, game });
      await assert.rejects(everyCommandRefuses(game, refusal, { held: () => {} }), /test ran with the line broken/, name);
      await everyCommandRefuses(game, refusal);
    }
  });

  test('a committed file under a directory named as an output is an input still, and so is a file beside one', () => {
    const engine = scratchEngine(join(root.dir, 'outputs'));
    mkdirSync(join(engine, 'gpu/dist'));
    writeFileSync(join(engine, 'gpu/dist/kept.wgsl'), 'committed\n');
    git(engine, 'add', '-A');
    git(engine, 'commit', '--quiet', '-m', 'a committed file');
    assert.deepEqual(engineState(engine).changed, []);
    appendFileSync(join(engine, 'gpu/dist/kept.wgsl'), 'changed\n');
    writeFileSync(join(engine, 'gpu/distance.rs'), 'beside\n');
    writeFileSync(join(engine, 'gpu/dist/made.wasm'), 'made\n');
    assert.deepEqual(engineState(engine).changed, ['gpu/dist/kept.wgsl', 'gpu/distance.rs']);
    assert.deepEqual(OUTPUTS, { names: ['target', 'dist', 'dist-kept', 'node_modules', '.DS_Store'], paths: ['game/fixtures/look-rows/web/plain', 'game/fixtures/plant-life/assets'] });
  });

  test('seeded: a lock made fresh instead of seeded is refused by new, which names the crate and leaves no game', () => {
    const at = join(root.dir, 'fresh'), engine = scratchEngine(at);
    // What a resolution from nothing gives: the newest version of a crate, where the engine's lock keeps an older one.
    const made = (dir, from) => writeFileSync(join(dir, 'Cargo.lock'), read(from, 'game/Cargo.lock').replace(crate.entry, `name = "${crate.name}"\nversion = "${crate.other}"`));
    assert.throws(() => scaffold({ engine, dir: join(at, 'skiff'), lock: made }), new RegExp(`^Refusal: Cargo\\.lock resolves ${escaped(crate.name)} to ${escaped(crate.other)}, and the engine's lock names ${escaped(crate.version)}; fix: cargo update -p ${escaped(crate.name)}@${escaped(crate.other)} --precise ${escaped(crate.version)}$`));
    assert(!existsSync(join(at, 'skiff')));
    assert.equal(scaffold({ engine, dir: join(at, 'skiff'), lock: copiedLock }).name, 'skiff');
  });

  test('a lock is held by name, version, source and checksum, and a crate the engine does not name is the game\'s own', () => {
    const engine = [{ name: 'a', version: '1.0.0', source: 'registry', checksum: 'x' }, { name: 'b', version: '1.0.0' }, { name: 'b', version: '2.0.0' }];
    assert.doesNotThrow(() => assertLock([engine[0], engine[2], { name: 'skiff', version: '0.1.0' }, { name: 'own-crate', version: '9.0.0', source: 'registry' }], engine));
    assert.throws(() => assertLock([{ ...engine[0], checksum: 'y' }], engine), /holds a 1\.0\.0 from another source, or with another checksum, than the engine's lock; fix: rm Cargo\.lock && \.\/game engine --at engine, which seeds the lock again from the engine's$/);
    assert.throws(() => assertLock([{ name: 'b', version: '3.0.0' }], engine), /resolves b to 3\.0\.0, and the engine's lock names 1\.0\.0 or 2\.0\.0; fix: cargo update -p b@3\.0\.0 --precise 2\.0\.0/);
  });
});

describe('the launcher and the engine command', () => {
  const launch = (game, ...args) => {
    const child = Bun.spawnSync([join(game, 'game'), ...args], { cwd: game, stdout: 'pipe', stderr: 'pipe', env: { ...process.env, PATH: `${dirname(process.execPath)}:${process.env.PATH}`, CARGO_HOME: unconfigured } });
    return { code: child.exitCode, out: child.stdout.toString(), err: child.stderr.toString() };
  };

  test('the launcher runs the engine\'s tool through the link, and a refusal is one line with its fix and exit 2', () => {
    const { engine, game } = fresh();
    const guide = launch(game, 'guide');
    const expectedGuide = stripPublishedBanner(read(engine, 'game/GUIDE.md'));
    assert.deepEqual([guide.code, guide.err, guide.out], [0, '', expectedGuide]);
    assert.equal(guide.out.includes('Published on exact.expo.dev'), false);
    assert.deepEqual(launch(game, 'play'), { code: 2, out: '', err: 'refused: game has no command "play"; fix: usage: game new <dir> [--starter <kind>] [--member] | game [--dir <game>] test [filter] | prove | inspect | ship [--webgpu hardware|software] | dev | guide | engine --at <path> | engine <commit>\n' });
    for (const flags of [['--webgpu'], ['--webgpu', 'typo'], ['--gpu', 'hardware'], ['--webgpu', 'hardware', '--record']]) {
      const run = launch(game, 'ship', ...flags);
      assert.equal(run.code, 2);
      assert.equal(run.err, 'refused: invalid ship options; fix: ./game ship [--webgpu hardware|software]\n');
    }
    const dev = launch(game, 'dev', '--unknown-flag');
    assert.equal(dev.code, 2);
    assert.match(dev.err, /^refused: game dev has no option "--unknown-flag"; fix: game dev \[--window\] \[--port N\] \[--once\]\n$/);
    appendFileSync(join(engine, 'package.json'), '\n');
    for (const command of RAN) {
      const refused = launch(game, command);
      assert.deepEqual([refused.code, refused.out], [2, ''], command);
      assert.match(refused.err, /^refused: 1 of the engine's build inputs differ from its commit \(package\.json\); fix: put them back with git -C engine restore .*\n$/, command);
    }
  });

  test('a game with no engine is told how to find one, and engine --at points it at a checkout and holds the line there', () => {
    const { at, engine, game } = fresh();
    rmSync(join(game, 'engine'));
    assert.deepEqual(launch(game, 'test'), { code: 2, out: '', err: 'refused: this game has no engine; fix: ./game engine --at <an engine checkout>\n' });
    const notOne = launch(game, 'engine', '--at', at);
    assert.equal(notOne.code, 2);
    assert.match(notOne.err, /^refused: this game has no engine; fix: \.\/game engine --at <an engine checkout>\n$/);
    const moved = join(at, 'moved');
    cpSync(engine, moved, { recursive: true });
    const linked = launch(game, 'engine', '--at', moved);
    assert.deepEqual([linked.code, linked.err, linked.out], [0, '', `engine: engine -> ${moved}\n`]);
    assert.equal(readlinkSync(join(game, 'engine')), moved);
    assert.equal(launch(game, 'guide').code, 0);
    git(moved, 'commit', '--quiet', '--allow-empty', '-m', 'another');
    const stale = launch(game, 'engine', '--at', moved);
    assert.equal(stale.code, 2);
    assert.match(stale.err, /^refused: the engine checkout is at [0-9a-f]{40}, and Cargo\.toml names [0-9a-f]{40}; fix: /);
  });

  test('the fix a lock of another source names puts the engine\'s entry back', async () => {
    const { engine, game } = fresh(), { ran, commands } = spied();
    const refusal = BROKEN['the lock holding another checksum for a crate']({ game });
    await assert.rejects(main(['--dir', game, 'test'], { commands }), { message: refusal });
    // As printed, from the game's directory: the lock goes, and the engine command seeds it.
    rmSync(join(game, 'Cargo.lock'));
    await main(['--dir', game, 'engine', '--at', 'engine'], { cwd: game, commands, lock: copiedLock });
    await main(['--dir', game, 'test'], { commands });
    assert.deepEqual([ran, read(game, 'Cargo.lock')], [['test'], read(engine, 'game/Cargo.lock')]);
  });

  test('the fix a missing lock names seeds the lock and leaves the link leading to its checkout', async () => {
    // The refusal prints `./game engine --at engine`: the link's own name, from the game's directory.
    for (const named of [() => 'engine', game => join(game, 'engine')]) {
      const { engine, game } = fresh(), { ran, commands } = spied(), said = [], log = console.log;
      rmSync(join(game, 'Cargo.lock'));
      // A file of the author's beside the link, under the name a replaced link once passed through.
      writeFileSync(join(game, 'engine.next'), "an author's\n");
      writeFileSync(join(game, `engine.next-${process.pid}-0`), 'and the first name the move would take\n');
      console.log = line => said.push(line);
      try { await main(['--dir', game, 'engine', '--at', named(game)], { cwd: game, commands, lock: copiedLock }); } finally { console.log = log; }
      assert.deepEqual(said, [`engine: engine -> ${engine}`]);
      assert.equal(readlinkSync(join(game, 'engine')), engine, 'the link names the checkout, never itself');
      assert.equal(read(game, 'engine.next'), "an author's\n", 'a move of the link removes nothing it did not make');
      assert.deepEqual(readdirSync(game).filter(name => name.startsWith('engine')).sort(), ['engine', 'engine.next', `engine.next-${process.pid}-0`], 'and leaves nothing of its own behind');
      assert.equal(read(game, `engine.next-${process.pid}-0`), 'and the first name the move would take\n');
      assert.equal(read(game, 'Cargo.lock'), read(engine, 'game/Cargo.lock'));
      await main(['--dir', game, 'test'], { commands });
      assert.deepEqual(ran, ['test']);
    }
  });

  test('engine --at a checkout where the line does not hold refuses before it says or changes anything', async () => {
    const { at, engine, game } = fresh(), ahead = join(at, 'ahead'), changed = join(at, 'changed'), other = join(at, 'other');
    for (const copy of [ahead, changed, other]) cpSync(engine, copy, { recursive: true });
    git(ahead, 'commit', '--quiet', '--allow-empty', '-m', 'another');
    writeFileSync(join(changed, 'gpu/added.txt'), 'new\n');
    appendFileSync(join(other, 'rust-toolchain.toml'), '# another\n');
    git(other, 'commit', '--quiet', '-am', 'another toolchain');
    const was = git(engine, 'rev-parse', 'HEAD').trim(), line = git(other, 'rev-parse', 'HEAD').trim(), said = [], log = console.log;
    /** What `engine --at to` refuses with, having printed nothing and left the link as it was. */
    const refused = async to => {
      const before = lstatSync(join(game, 'engine'), { throwIfNoEntry: false })?.isSymbolicLink() ? readlinkSync(join(game, 'engine')) : null;
      console.log = text => said.push(text);
      const error = await main(['--dir', game, 'engine', '--at', to], { commands: BODIES, lock: copiedLock }).then(() => null, thrown => thrown).finally(() => { console.log = log; });
      assert(error instanceof Refusal, `${to}: ${error}`);
      assert.deepEqual([said, lstatSync(join(game, 'engine'), { throwIfNoEntry: false })?.isSymbolicLink() ? readlinkSync(join(game, 'engine')) : null], [[], before], to);
      return error.message;
    };
    assert.equal(await refused(ahead), `the engine checkout is at ${git(ahead, 'rev-parse', 'HEAD').trim()}, and Cargo.toml names ${was}; fix: git -C ${ahead} checkout ${was}, then ./game engine --at ${ahead}`);
    assert.match(await refused(changed), new RegExp(`^1 of the engine's build inputs differ from its commit \\(gpu/added\\.txt\\); fix: put them back with git -C ${escaped(changed)} restore `));
    assert.equal(await refused(join(at, 'nowhere')), `${join(at, 'nowhere')} is not there; fix: name the root of an engine checkout`);
    assert.equal(await refused(at), `${at} is no engine checkout (it holds no game/Cargo.toml and game/dev/game.mjs); fix: name the root of an engine checkout`);
    edit(join(game, 'Cargo.toml'), `engine = "${was}"`, `engine = "${line}"`);
    assert.equal(await refused(other), `rust-toolchain.toml is not the engine's, so a bare cargo here would use another compiler; fix: cp ${other}/rust-toolchain.toml rust-toolchain.toml`);
    edit(join(game, 'Cargo.toml'), `engine = "${line}"`, `engine = "${was}"`);
    // Through the launcher: exit 2 and nothing on the standard output, and every command still runs.
    const launched = launch(game, 'engine', '--at', ahead);
    assert.deepEqual([launched.code, launched.out, readlinkSync(join(game, 'engine'))], [2, '', engine]);
    assert.match(launched.err, /^refused: the engine checkout is at [0-9a-f]{40}, and Cargo\.toml names [0-9a-f]{40}; fix: git -C .*ahead checkout [0-9a-f]{40}, then \.\/game engine --at .*ahead\n$/);
    assert.equal(launch(game, 'guide').code, 0);
    // With no link before, a refusal leaves none; and what stands at the link's name is replaced only where it is a link.
    rmSync(join(game, 'engine'));
    await refused(ahead);
    cpSync(engine, join(game, 'engine'), { recursive: true });
    assert.equal(await refused(engine), `${join(game, 'engine')} is a directory and no link, and this tool replaces only a link; fix: move it away, then run this again`);
    assert(lstatSync(join(game, 'engine')).isDirectory() && existsSync(join(game, 'engine/notes.txt')));
  });

  test('a move validates the compiled shader at the candidate pin even when its files are older', async () => {
    const at = join(root.dir, 'shader'), game = join(at, 'skiff'), engine = scratchEngine(at), other = join(at, 'other');
    const env = { PATH: process.env.PATH, HOME: process.env.HOME, CARGO_HOME: join(at, 'home'), CARGO_BUILD_JOBS: '2', CARGO_NET_OFFLINE: 'true' };
    mkdirSync(join(engine, 'gpu/src'));
    writeFileSync(join(engine, 'gpu/Cargo.toml'), '[package]\nname = "shader"\nversion = "0.1.0"\nedition = "2021"\n');
    writeFileSync(join(engine, 'gpu/src/lib.rs'), 'pub const TEXT: &str = include_str!("effects.wgsl");\n');
    const pin = (dir, text) => {
      const file = join(dir, 'gpu/src/effects.wgsl');
      writeFileSync(file, text);
      utimesSync(file, 1, 1);
      git(dir, 'add', 'gpu');
      git(dir, 'commit', '-qm', text);
      return git(dir, 'rev-parse', 'HEAD').trim();
    };
    const first = pin(engine, 'old');
    cpSync(engine, other, { recursive: true });
    const second = pin(other, 'new');
    mkdirSync(join(game, 'src'), { recursive: true });
    writeFileSync(join(game, 'src/main.rs'), 'fn main() { print!("{}", shader::TEXT); }\n');
    writeFileSync(join(game, 'Cargo.toml'), '[package]\nname = "skiff"\nversion.workspace = true\nlicense.workspace = true\nedition.workspace = true\n[dependencies]\nshader = { path = "engine/gpu" }\n' + gained(Bun.TOML.parse(read(engine, 'game/Cargo.toml')), first));
    const link = join(game, 'engine');
    symlinkSync(engine, link);
    const seen = [];
    const commands = {
      ...BODIES,
      test(candidate) {
        const built = Bun.spawnSync(['cargo', 'run', '--release', '--locked', '--quiet'], { cwd: game, env: cargoEnv(candidate, [], env) });
        assert.equal(built.exitCode, 0, built.stderr.toString());
        seen.push(built.stdout.toString());
      },
      prove(candidate) {
        if (candidate.line === second) throw new Error('proof refused');
      },
    };
    const run = (...args) => command(['--dir', game, ...args], { commands, env });
    await run('engine', first);
    const files = () => ['Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml'].map(file => read(game, file)), before = files();
    rmSync(link);
    symlinkSync(other, link);
    await assert.rejects(run('engine', second), /proof refused/);
    assert.deepEqual(seen, ['old', 'new']);
    assert.deepEqual(files(), before);
    await run('engine', '--at', engine);
    await run('test');
    // Switching game branches can change the pin before the author restores the matching link.
    edit(join(game, 'Cargo.toml'), first, second);
    await run('engine', '--at', other);
    await run('test');
    assert.deepEqual(seen, ['old', 'new', 'old', 'new']);
  });

  test('a move to a different commit gives both commands before touching the game', async () => {
    const { engine, game } = fresh(), current = readGame(game).line;
    git(engine, 'commit', '--quiet', '--allow-empty', '-m', 'candidate');
    const target = git(engine, 'rev-parse', 'HEAD').trim();
    git(engine, 'checkout', '--quiet', current);
    const { ran, commands } = spied();
    const move = lock => main(['--dir', game, 'engine', target], { commands, lock });
    await assert.rejects(move(() => assert.fail('started a lock before checking the checkout')), {
      message: `the engine checkout is at ${current}, but you requested ${target}; fix: git -C engine checkout ${target} && ./game engine ${target}`,
    });
    assert.equal(readGame(game).line, current);
    assert.equal(engineState(engine).commit, current);
    assert.deepEqual(ran, []);
    git(engine, 'checkout', '--quiet', target);
    await move(copiedLock);
    assert.equal(readGame(game).line, target);
    assert.deepEqual(ran, ['test', 'prove']);
  });

  test('a move of the line that is refused puts the manifest, the lock and the toolchain file back', async () => {
    const { engine, game } = fresh(), kept = ['Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml'].map(file => read(game, file));
    git(engine, 'commit', '--quiet', '--allow-empty', '-m', 'another');
    const now = git(engine, 'rev-parse', 'HEAD').trim();
    // The scratch engine holds no crate, so Cargo refuses to resolve the game after the line is written.
    await assert.rejects(main(['--dir', game, 'engine', now], { commands: BODIES }), error => error instanceof Refusal && /Cargo did not resolve the game against its engine/.test(error.message));
    assert.deepEqual(['Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml'].map(file => read(game, file)), kept);
    // A file the move made, where the game had none, is removed with the refusal.
    rmSync(join(game, 'Cargo.lock'));
    await assert.rejects(main(['--dir', game, 'engine', now], { commands: BODIES }), /Cargo did not resolve the game against its engine/);
    assert.deepEqual([existsSync(join(game, 'Cargo.lock')), read(game, 'Cargo.toml')], [false, kept[0]]);
    await assert.rejects(main(['--dir', game, 'engine', 'main'], { commands: BODIES }), /engine takes --at <an engine checkout>, or the 40 hex digits of the commit/);
  });

  test('a move of the line rewrites the engine\'s keys and keeps every other byte of the manifest', async () => {
    const { engine, game } = fresh(), file = join(game, 'Cargo.toml');
    // What an author wrote: a table before the engine's, a key beside the engine line, and tables and a comment after the profiles.
    edit(file, '[lib]', '[package.metadata.docs]\nall = true\n\n[lib]');
    edit(file, /engine = "[0-9a-f]{40}"/.exec(read(file))[0], `${/engine = "[0-9a-f]{40}"/.exec(read(file))[0]}\nchannel = "beta" # the author's own key`);
    appendFileSync(file, '\n# What a release of this game is signed with.\n[package.metadata.release]\nsign = true\n\n[features]\nfast = []\n');
    const before = read(file), was = git(engine, 'rev-parse', 'HEAD').trim();
    // The engine moves: a package field and a profile value change, and a profile gains a key.
    edit(join(engine, 'game/Cargo.toml'), 'codegen-units = 1', 'codegen-units = 2\nlto = "thin"');
    edit(join(engine, 'game/Cargo.toml'), /^version = "[^"]+"$/m.exec(read(engine, 'game/Cargo.toml'))[0], 'version = "0.2.0"');
    git(engine, 'commit', '--quiet', '-am', 'another');
    const now = git(engine, 'rev-parse', 'HEAD').trim(), { ran, commands } = spied();
    await main(['--dir', game, 'engine', now], { commands, lock: copiedLock });
    assert.deepEqual(ran, ['test', 'prove'], 'the move is kept only where test and prove pass');
    const expected = before.replace(was, now).replace('codegen-units = 1', 'codegen-units = 2\nlto = "thin"').replace(/^version = "[^"]+"$/m, 'version = "0.2.0"');
    assert.equal(read(file), expected);
    assert.equal(expected.split('\n').filter((line, i) => line !== before.split('\n')[i]).length > 0 && expected.includes('[package.metadata.release]\nsign = true\n\n[features]\nfast = []\n'), true);
    await main(['--dir', game, 'engine', now], { commands, lock: copiedLock });
    assert.equal(read(file), expected, 'a move to the commit a game is at changes no byte');
    // Seeded: a manifest cut at the engine's first table and written again loses what follows it.
    const cut = text => `${text.slice(0, text.indexOf('\n# The engine this game builds against'))}\n`;
    assert(!cut(expected).includes('[package.metadata.release]') && read(file).includes('[package.metadata.release]'));
  });

  test('a manifest whose engine tables cannot be rewritten in place is refused and left as it was', async () => {
    const { engine, game } = fresh(), file = join(game, 'Cargo.toml');
    // A string of the author's that holds a line read as a table of the engine's.
    appendFileSync(file, '\n[package.metadata.notes]\ntext = \"\"\"\n[profile.release]\nlto = "fat"\n\"\"\"\n');
    const kept = read(file);
    edit(join(engine, 'game/Cargo.toml'), 'codegen-units = 1', 'codegen-units = 2');
    git(engine, 'commit', '--quiet', '-am', 'another');
    const { ran, commands } = spied();
    await assert.rejects(main(['--dir', game, 'engine', git(engine, 'rev-parse', 'HEAD').trim()], { commands, lock: copiedLock }), error => error instanceof Refusal && /^Cargo\.toml's engine tables are not each a table of its own with a key a line, so this tool cannot rewrite them and keep the rest; fix: write \[package\.metadata\.exact-game\], \[workspace\.package\] and each \[profile\.…\] so, or set them by hand to the engine's: /.test(error.message));
    assert.deepEqual([ran, read(file)], [[], kept]);
  });

  test('a directory is read as a game of its own, a member, or neither', () => {
    const { engine, game } = fresh();
    assert.throws(() => readGame(join(engine, 'gpu')), /holds no Cargo\.toml, so it is no game; fix: run this from a game's directory, or make one with game new <dir>/);
    const member = readGame(join(engine, 'game/starter/2d'));
    assert.deepEqual([member.own, member.engine, member.name], [false, engine, 'exact-game-starter-2d']);
    assert.doesNotThrow(() => holds(member, () => { throw Error('a member\'s engine is its checkout, and nothing of it is read'); }));
    cpSync(join(engine, 'game/starter/2d'), join(engine, 'game/unlisted'), { recursive: true });
    assert.throws(() => readGame(join(engine, 'game/unlisted')), /is under .*game and is no member of its workspace; fix: list unlisted in the members of .*game\/Cargo\.toml/);
    cpSync(join(engine, 'game/starter/2d'), join(dirname(game), 'apart'), { recursive: true });
    assert.throws(() => readGame(join(dirname(game), 'apart')), /has no workspace of its own and is in no engine checkout; fix: make a game with game new <dir>/);
  });
});
