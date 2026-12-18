// What ships a copy of a starter (LLP 1183.009 O4, O5): with no file edited, one copy passes
// `ship` twice and moves its engine line, another proves and builds a development page, and a
// copy made a member of the engine's workspace passes `test`. Each builds the engine in the
// copy's own directory and the delivery pages besides, which takes minutes, so this runs
// hourly, with `GAME_COPIES=ship`; the laws of a copy are checked in `game/dev/tests`. The member
// copy is made in a directory this check makes, and no other directory is removed.
import { afterAll, describe, test } from 'bun:test';
import assert from 'node:assert/strict';
import { cpSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import { NIGHTLY } from '../web/build.mjs';
import { proofWasm } from '../scripts/artifact.mjs';
import { BODIES, main, run } from '../dev/tool.mjs';
import { ownManifest, scaffold, seedLock } from '../dev/new.mjs';
import { ship, stableAllowance } from '../dev/ship.mjs';
import { ENGINE, git, scratch, stateOf, withMember } from '../dev/tests/games.mjs';

const read = (...path) => readFileSync(join(...path), 'utf8'), status = () => git(ENGINE, 'status', '--porcelain', '--untracked-files=all');
const root = scratch('ship'), state = stateOf(), commands = { ...BODIES, ship }, { commit } = state(ENGINE);
afterAll(root.remove);

test.serial('a 3D copy takes the stable allowance for each quality', async () => {
  const starter = (await import('./3d/page.mjs')).default;
  const records = JSON.parse(read(ENGINE, 'game/web/bytes-recorded.json'));
  const before = process.env.EXACT_3D_QUALITY;
  try {
    for (const [quality, key] of [['high', 'starter-3d-stable'], ['low', 'starter-3d-low-stable']]) {
      process.env.EXACT_3D_QUALITY = quality;
      const expected = records[key].tierAllowance;
      assert.deepEqual(await stableAllowance(ENGINE, starter.tier), ['--record-allowance', String(expected.bytes), expected.for]);
    }
  } finally {
    if (before === undefined) delete process.env.EXACT_3D_QUALITY;
    else process.env.EXACT_3D_QUALITY = before;
  }
});

// The second shipment leaves the nightly module and its compiler cache warm.
async function checkRestoredGlide(dir) {
  const file = join(dir, 'src/lib.rs'), source = readFileSync(file, 'utf8');
  const faster = source.replace('GLIDE: i32 = 4;', 'GLIDE: i32 = 6;');
  assert.notEqual(faster, source, 'change the step without changing file size');
  const wasm = () => readFileSync(join(dir, 'web/dist/fixture.wasm'));
  const original = wasm();
  const restore = async text => {
    writeFileSync(file, text);
    utimesSync(file, 1, 1);
    await run([process.execPath, 'game/web/build.mjs', '--game', dir, '--toolchain', NIGHTLY], { cwd: ENGINE });
    return wasm();
  };
  assert(!(await restore(faster)).equals(original), 'a restored edit must change the delivered game');
  assert((await restore(source)).equals(original), 'restoring the source must restore the original game');
}

describe.skipIf(process.env.GAME_COPIES !== 'ship')('a copy of each starter ships with no file edited', () => {
  for (const kind of readdirSync(import.meta.dir).filter(kind => existsSync(join(import.meta.dir, kind, 'page.mjs'))).sort()) {
    const starter = join(import.meta.dir, kind);

    test(`${kind}: one copy ships twice and moves its line, and another proves and builds a development page`, async () => {
      const before = status(), [skiff, heron] = ['skiff', 'night-heron'].map(name => scaffold({ engine: ENGINE, dir: join(root.dir, kind, name), kind, state }).dir);
      // A toolchain the environment names is not built in place of the pinned nightly.
      await main(['--dir', skiff, 'ship'], { state, commands, env: { ...process.env, EXACT_GAME_WEB_TOOLCHAIN: 'stable' } });
      const records = JSON.parse(read(skiff, 'page-records.json'));
      const suffix = kind === '3d' && process.env.EXACT_3D_QUALITY === 'low' ? '-low' : '';
      const name = `skiff${suffix}`;
      assert.deepEqual(Object.keys(records).sort(), [`${name}-nightly`, `${name}-stable`]);
      const source = (await import(join(starter, 'page.mjs'))).default;
      const expected = JSON.parse(read(ENGINE, 'game/web/bytes-recorded.json'))[`${source.name}${suffix}-stable`];
      assert.deepEqual(records[`${name}-stable`].tierAllowance, expected.tierAllowance);
      assert(existsSync(join(skiff, 'web/dist/index.html')), 'the directory to publish holds the page');
      await main(['--dir', skiff, 'ship'], { state, commands });
      assert.deepEqual(JSON.parse(read(skiff, 'page-records.json')), records, 'a second delivery is held to the first record and records nothing');
      if (kind === '2d') await checkRestoredGlide(skiff);
      const manifest = read(skiff, 'Cargo.toml'), lock = read(skiff, 'Cargo.lock');
      await main(['--dir', skiff, 'engine', commit], { state, commands });
      assert.deepEqual([read(skiff, 'Cargo.toml'), read(skiff, 'Cargo.lock')], [manifest, lock], 'a move to the commit a game is at writes what `new` wrote');
      if (kind === '2d') {
        const source = read(skiff, 'src/lib.rs');
        // Reuse the stable build to check the compiler links with MSAA alone.
        const msaa = source.replace('renderer.add(', 'renderer.msaa(exact_game_render_core::SampleCount::Four);\n        renderer.add(');
        assert.notEqual(msaa, source, 'enable MSAA in the scratch game');
        writeFileSync(join(skiff, 'src/lib.rs'), msaa);
        await run([process.execPath, 'game/web/build.mjs', '--game', skiff, '--toolchain', 'stable'], { cwd: ENGINE });
      }
      await main(['--dir', heron, 'prove'], { state, commands });
      const page = Bun.spawn([process.execPath, 'game/web/build.mjs', '--game', heron, '--development'], { cwd: ENGINE, stdout: 'inherit', stderr: 'inherit' });
      assert.equal(await page.exited, 0, 'the development page of a copy builds');
      assert(existsSync(join(heron, 'web/dist/index.html')));
      assert.equal(status(), before, 'no file of the engine changed');
    }, 7_200_000);

    test(`${kind}: a member copy passes its tests, and the members list is put back`, async () => {
      const before = status();
      await withMember(ENGINE, kind, async (copy, dir) => {
        assert.equal(copy.member, 'game/Cargo.toml');
        assert(Bun.TOML.parse(read(ENGINE, 'game/Cargo.toml')).workspace.members.includes(basename(dir)) && !existsSync(join(dir, 'Cargo.lock')) && !existsSync(join(dir, 'engine')));
        assert.match(read(dir, 'Cargo.toml'), /^exact-game-core\.workspace = true$/m, 'a member inherits as a fixture does');
        await main(['--dir', dir, 'test'], { state, commands });
      });
      assert.equal(status(), before, 'no file of the engine changed');
    }, 3_600_000);
  }
});

// Only the authored rows name the sprite sheet. The game also declares a separate
// picture in Rust. The author package owns the description, while the page package
// owns the schema and Wasm exports. Both pictures must reach the same catalogue.
function paintedGame(dir) {
  const fixture = join(ENGINE, 'game/fixtures/look-rows');
  mkdirSync(join(dir, 'examples'), { recursive: true });
  symlinkSync(ENGINE, join(dir, 'engine'), 'dir');
  cpSync(join(ENGINE, 'rust-toolchain.toml'), join(dir, 'rust-toolchain.toml'));
  const manifest = `[package]
name = "painted-game"
version.workspace = true
edition.workspace = true
license.workspace = true

[lib]
crate-type = ["cdylib", "rlib"]

[dependencies]
painted-art = { path = "author" }
exact-game-core.workspace = true
exact-game-web.workspace = true
exact-game-asset.workspace = true
exact-game-web-pictures = { path = "engine/game/web/pictures" }

[lints.rust]
unexpected_cfgs = { level = "warn", check-cfg = ['cfg(exact_game_development)'] }
`;
  writeFileSync(join(dir, 'Cargo.toml'), ownManifest(manifest, Bun.TOML.parse(read(ENGINE, 'game/Cargo.toml')), commit));
  const author = join(dir, 'author');
  mkdirSync(join(author, 'src'), { recursive: true });
  mkdirSync(join(author, 'examples'));
  writeFileSync(join(author, 'Cargo.toml'), `[package]
name = "painted-art"
version.workspace = true
edition.workspace = true
license.workspace = true

[dependencies]
exact-game-core = { path = "../engine/game/core" }
exact-game-2d = { path = "../engine/game/2d" }
exact-game-web = { path = "../engine/game/web" }
exact-game-asset = { path = "../engine/game/asset" }
exact-game-web-pictures = { path = "../engine/game/web/pictures" }

[lints.rust]
unexpected_cfgs = { level = "warn", check-cfg = ['cfg(exact_game_development)'] }
`);
  cpSync(join(fixture, 'content'), join(dir, 'styles'), { recursive: true });
  const scene = join(dir, 'styles/picture.scene');
  writeFileSync(scene, read(scene).replaceAll('width: 1.0', 'width: 1.0, picture: "art/keeper.png"'));
  cpSync(join(fixture, 'web/index.html'), join(dir, 'web/index.html'));
  for (const file of ['manifest', 'art/keeper.png', 'art/keeper.png.import', 'art/sign.png']) {
    cpSync(join(ENGINE, 'game/fixtures/easel/assets', file), join(dir, 'artwork', file));
  }
  const source = read(fixture, 'src/lib.rs').split('impl WebGame for Picture')[0]
    .replace('Default, Data)]\npub struct Size', 'Data)]\npub struct Size')
    .replace('pub width: f32,', 'pub width: f32, pub picture: exact_game_asset::Picture,')
    .replace('let _ = description;', 'description.declare(ASSETS);')
    .replace('Registration::new().list(list()).list(exact_game_2d::list())', 'exact_game_asset::register($&)')
    .replace('Sprite::cell(0, ', 'Sprite::of(size.picture).frame(_body.0 % 4).size(')
    + `exact_game_asset::assets! { SIGN: exact_game_asset::Picture = "art/sign.png", facts(frames); }
impl WebGame for Picture {
    fn producers(_: &mut Renderer) {}
    fn identity() -> Identity { Identity::default() }
}
impl exact_game_web_pictures::Pictured for Picture {
    fn pictures(renderer: &mut Renderer, shelf: &exact_game_asset::Shelf) {
        renderer.add(Sprites::new(Atlas::flat(1, 1, &[[255; 4]])).pictures(shelf));
    }
}
`;
  mkdirSync(join(dir, 'src'));
  writeFileSync(join(author, 'src/lib.rs'), source);
  writeFileSync(join(dir, 'src/lib.rs'), `pub use painted_art::{Listed, Picture};
exact_game_web::export!(Picture, supplied);
exact_game_web::export_looks!(Listed);
exact_game_web_pictures::export!(Picture);
`);
  writeFileSync(join(author, 'examples/description.rs'), read(fixture, 'examples/description.rs').replace('exact_game_look_rows_fixture', 'painted_art'));
  writeFileSync(join(dir, 'examples/schema.rs'), 'fn main() { exact_game_web::schema::print::<painted_game::Picture>(0); }');
  writeFileSync(join(dir, 'page.mjs'), read(fixture, 'page.mjs')
    .replace("name: 'look-rows'", "name: 'painted-game'").replace('exact-game-look-rows-fixture', 'painted-game')
    .replace("tier: 'simple'", "tier: 'whole'").replace("entry: 'drawn'", "seed: 0, assets: 'artwork'")
    .replace("looks: 'content'", "looks: 'styles', lookPackage: 'painted-art'").replace(/  record: .*\n/, ''));
  seedLock(dir, ENGINE);
}

// Drive the same supplied-content ABI as the page worker, through the first frame.
async function frame(dist, development) {
  const bytes = file => readFileSync(join(dist, file));
  const { instance: { exports: w } } = await WebAssembly.instantiate(bytes('fixture.wasm'));
  const session = w.session_new(0, 1n);
  const put = data => {
    const at = w.allocate(session, data.length);
    new Uint8Array(w.memory.buffer, at, data.length).set(data);
  };
  const output = () => Buffer.from(new Uint8Array(w.memory.buffer, w.output(session), w.output_len(session)));
  const call = (name, ...args) => assert.equal(w[name](session, ...args), 0, name);
  try {
    const facts = bytes('assets/facts'), header = Buffer.alloc(16);
    header.writeUInt32LE(1);
    header.writeBigUInt64LE(w.pictures_facts(session), 4);
    header.writeUInt32LE(facts.length, 12);
    put(Buffer.concat([header, facts, Buffer.alloc(8)]));
    call('make');
    put(bytes('assets/catalogue'));
    call('shelve');
    const wanted = output();
    assert.equal(wanted.length, 16);
    for (let offset = 0; offset < wanted.length; offset += 8) {
      const digest = wanted.readBigUInt64LE(offset);
      put(bytes('assets/records/' + digest.toString(16).padStart(16, '0')));
      call('record', digest);
    }
    assert.equal(!!w.looks, development);
    if (development) {
      put(bytes('looks'));
      call('looks');
    }
    call('attach', 0, 640, 360, 1);
    for (let i = 0; i < 8 && !w.arrived(session); i++) {
      call('advance', 0n);
      call('upload');
    }
    assert(w.arrived(session));
    call('frame', 0, 1);
    return output();
  } finally { w.session_free(session); }
}

test.skipIf(process.env.GAME_COPIES !== 'ship')('a standalone page checks assets and looks against the author package’s description', async () => {
  const dir = join(root.dir, 'painted game'), dist = join(dir, 'web/dist');
  paintedGame(dir);
  const build = (...flags) => {
    const result = Bun.spawnSync([process.execPath, 'game/web/build.mjs', '--game', dir, ...flags], {
      cwd: ENGINE, stdout: 'pipe', stderr: 'pipe',
      env: { ...process.env, GAME_WEB_DIST: dist, RUSTUP_TOOLCHAIN: 'nightly', CARGO_TARGET_DIR: join(dir, 'outside') },
    });
    assert.equal(result.exitCode, 0, result.stderr.toString());
    return JSON.parse(read(dist, 'bytes.json'));
  };
  const manifest = join(dir, 'Cargo.toml'), pinned = read(manifest);
  writeFileSync(manifest, pinned.replace(commit, '0'.repeat(40)));
  assert.throws(() => build('--development'), /engine checkout is at .*Cargo.toml names 0{40}/);
  writeFileSync(manifest, pinned);
  const scene = join(dir, 'styles/picture.scene'), text = read(scene);
  writeFileSync(scene, text.replace('width: 1.0', 'width: broken'));
  assert.throws(() => build('--development'), /picture\.scene:9:/);
  writeFileSync(scene, text.replace('art/keeper.png', 'art/absent.png'));
  assert.throws(() => build('--development'), /picture\.scene:9:.*A-missing.*absent\.png/);
  const page = join(dir, 'page.mjs'), normal = read(page);
  writeFileSync(page, normal.replace("assets: 'artwork',", ''));
  assert.throws(() => build('--development'), /picture\.scene:9:.*absent\.png.*requires an asset directory/);
  writeFileSync(page, normal);
  writeFileSync(scene, text);
  // The portable drive takes arguments alone. Compile its real module here without
  // starting the pictured world, which also needs the facts supplied by the page.
  const target = join(dir, 'target', commit);
  const proof = join(target, 'proof.wasm'), compile = () => proofWasm(dir, 'painted-game', proof);
  await compile();
  assert(existsSync(join(target, 'painted_game.look-constants.rs')));
  assert(existsSync(join(target, 'wasm32-unknown-unknown/release/painted_game.wasm')));
  const exports = WebAssembly.Module.exports(await WebAssembly.compile(readFileSync(proof)));
  assert(exports.some(e => e.name === 'exact_scenario_drive_run'));
  writeFileSync(scene, text.replace('art/keeper.png', 'art/absent.png'));
  await assert.rejects(compile(), /picture\.scene:9:.*A-missing.*absent\.png/);
  writeFileSync(scene, text);
  const picture = join(dir, 'artwork/art/keeper.png'), png = readFileSync(picture);
  rmSync(picture);
  assert.throws(() => build('--development'), /names `art\/keeper\.png`, and there is no such file/);
  writeFileSync(picture, png);
  const probe = join(dir, 'examples/probe.rs');
  writeFileSync(page, normal.replace('keys: {},', "keys: {}, check: { example: 'probe', wasm: 'probe.wasm' },"));
  writeFileSync(probe, 'fn main() {}');
  assert.throws(() => build('--development', '--check'), /check example probe.*content export/);
  writeFileSync(probe, 'include!("../src/lib.rs");\nfn main() {}');
  const dev = build('--development', '--check');
  assert(readFileSync(join(dist, 'check/probe.wasm')).length > 0);
  writeFileSync(page, normal);
  assert(dev.files.some(row => row.file === 'looks'));
  assert(!existsSync(join(dir, 'outside')));
  const first = await frame(dist, true);
  assert(first.includes(Buffer.from([80, 180, 240, 255])));
  const cache = join(target, 'web/asset-cache/painted_game');
  writeFileSync(join(cache, 'records/0000000000000000'), 'left by an earlier bake');
  const release = build('--toolchain', 'stable', '--record', '--check');
  assert(!existsSync(join(dist, 'looks')));
  assert.deepEqual(await frame(dist, false), first);
  assert.deepEqual(release.assets, dev.assets);
  assert.deepEqual(readdirSync(join(dist, 'assets')).sort(), ['catalogue', 'catalogue.paths', 'facts', 'records']);
  const records = readdirSync(join(dist, 'assets/records'));
  assert.equal(records.length, 2);
  const files = ['catalogue', 'catalogue.paths', 'facts', ...records.map(name => `records/${name}`)];
  assert.equal(release.assets.raw, files.reduce((sum, file) => sum + readFileSync(join(dist, 'assets', file)).length, 0));
  assert(!release.files.some(row => row.file.startsWith('assets/')));
  assert.equal(JSON.parse(read(dir, 'page-records.json'))['painted-game-stable'].total, release.total.brotli);
}, 1_200_000);
