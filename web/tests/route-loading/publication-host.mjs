// Starts and refuses the static publication host as a browser test drives it, and reads the
// policy and import map a published document carries.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {createServer} from 'node:http';
import {once as eventOnce} from 'node:events';
import {readFileSync, rmSync, writeFileSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {serveStatic} from '../../serve/serve.mjs';
import {staticPublication} from '../../serve/static-publication.mjs';

const root = resolve(import.meta.dir, '../../..');

// The policy that names exactly a document's executable inline scripts.
export function policyOf(html, verifiedTemplates = false) {
  const inline = [...html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/g)]
    .filter(([, attributes]) => !/\bsrc=/.test(attributes) && !/type="application\//.test(attributes))
    .map(([, , body]) => `'sha256-${createHash('sha256').update(body).digest('base64')}'`);
  return `script-src 'self' ${inline.join(' ')}${verifiedTemplates ? ' blob:' : ''}; worker-src 'none'; object-src 'none'; base-uri 'none'; frame-ancestors 'self'`;
}

export function importMap(html) {
  return JSON.parse(html.match(/<script type="importmap">(.*?)<\/script>/s)[1]);
}

export async function checkResponsePolicy(url, recorded, method = 'GET') {
  const response = await fetch(url, {method});
  assert.equal(response.status, 200, method + ' ' + new URL(url).pathname);
  const actual = response.headers.get('content-security-policy');
  assert.equal(actual, recorded, 'recorded CSP for ' + method + ' ' + new URL(url).pathname);
  assert.doesNotMatch(actual, /'unsafe-(?:eval|inline)'/);
  if (method === 'GET') await response.body.cancel();
}

export function publicationHost(out, {cwd = root, mode = ['--publication'], compress = false, settings = {}} = {}) {
  const script = 'web/serve/serve.mjs';
  const args = [...mode, out, ...(compress ? [] : ['--loopback'])];
  return Bun.spawn([process.execPath, join(root, script), ...args, '--port', '0'], {
    cwd, env: {...process.env, ...settings}, stdout: 'pipe', stderr: 'pipe',
  });
}

export async function withPublicationHost(out, check, options) {
  const child = publicationHost(out, options);
  const reader = child.stdout.getReader();
  const stderr = new Response(child.stderr).text();
  try {
    let stdout = '';
    while (!/^http:\/\/127\.0\.0\.1:\d+\/\n/.test(stdout)) {
      const {value, done} = await reader.read();
      assert.ok(!done, done ? await stderr : 'the static publication host must listen');
      stdout += new TextDecoder().decode(value);
    }
    await check(stdout.split('\n')[0]);
  } finally {
    await reader.cancel();
    child.kill();
    await child.exited;
  }
}

export async function withStaticHandler(out, check) {
  const server = createServer((req, res) => serveStatic(out, req, res, null, null, target => staticPublication(out)(target)));
  server.listen(0, '127.0.0.1');
  await eventOnce(server, 'listening');
  try {
    await check(`http://127.0.0.1:${server.address().port}/`);
  } finally {
    await new Promise(resolve => server.close(resolve));
  }
}

export async function refusesToListen(out, reason, options) {
  const child = publicationHost(out, options);
  const stderr = new Response(child.stderr).text();
  const reader = child.stdout.getReader();
  try {
    const {done} = await reader.read();
    assert.ok(done, 'host listened with an invalid build');
    assert.equal(await child.exited, 2, await stderr);
    assert.match(await stderr, reason);
  } finally {
    await reader.cancel();
    child.kill();
    await child.exited;
  }
}

// A shared publication's boot needs its recorded policy with or without its import map,
// whether it is a module or an inline literal or timer boot.
export async function refusesUnrecordedBoot(out, file, inline) {
  const record = out + '.json', original = readFileSync(record, 'utf8'), document = join(out, file);
  const html = readFileSync(document, 'utf8');
  const changed = html.replace(/<script type="importmap">[\s\S]*?<\/script>/, '');
  assert.notEqual(changed, html);
  assert.match(changed, inline ? /<script data-exact-region-boot>/ : /<script type="module" data-exact-region-boot>/);
  const seeded = JSON.parse(original);
  const {regions} = seeded.result;
  assert.ok(regions.shared_url && regions.entries[file] && regions.policies[file]);
  delete regions.entries[file];
  delete regions.policies[file];
  const path = seeded.receipt.input.out.replace(/\/+$/, '') + '/' + file;
  const artifact = seeded.artifacts.find(artifact => artifact.path === path);
  artifact.revision = createHash('sha256').update(changed).digest('hex');
  try {
    writeFileSync(document, changed);
    writeFileSync(record, JSON.stringify(seeded));
    await refusesToListen(out, new RegExp('Missing recorded policy for ' + file.replace(/[./]/g, '\\$&') + ';'));
  } finally {
    writeFileSync(document, html);
    writeFileSync(record, original);
  }
}

// A second continuation that opens the same templates, recorded in a resealed envelope and every
// import map, is refused: the press loader and a shared URL module open the one they declare
// first. A press loader re-addressed to the second, recorded in the envelope and the import maps,
// is not the one each boot still opens. With a shared URL module, a boot re-addressed too leaves
// that module, which verifies what the press loader opens, naming the first. Returns the
// refusals checked.
export async function refusesUnopenedContinuation(out) {
  const record = out + '.json', original = readFileSync(record, 'utf8');
  const {continuation, press, shared_url: sharedURL, entries} = JSON.parse(original).result.regions;
  const read = path => readFileSync(join(out, path), 'utf8');
  const declared = path => `const regionContinuation=${JSON.stringify(path.slice(1))};`;
  for (const module of [press, sharedURL ?? press]) assert.ok(read(module).startsWith(declared(continuation)), module);
  const addressed = (body, digest = createHash('sha256').update(body).digest()) =>
    ({body, digest, path: `/regions/${digest.toString('base64url')}.js`});
  const [first, firstPress] = [continuation, press].map(path => addressed(read(path)));
  const second = addressed(first.body + '\n');
  const secondPress = addressed(declared(second.path) + firstPress.body.slice(declared(continuation).length));
  const shells = new Map(Object.keys(entries).map(file => [file, read(file)]));
  const legs = [[[[first, second]], /The press loader opens another continuation than the envelope records/],
    // Both pairs are whole; the envelope and import maps name the second while each boot still
    // opens the first loader.
    [[[first, second], [firstPress, secondPress]],
      /The region boot of .* opens another press loader than the envelope records/, false]];
  if (sharedURL) {
    legs.push([[[first, second], [firstPress, secondPress]],
      /The shared URL module opens another continuation than the envelope records/]);
  }
  try {
    for (const {path, body} of [second, secondPress]) writeFileSync(join(out, path), body);
    for (const [moves, reason, boots = true] of legs) {
      const envelope = JSON.parse(original), {artifacts, result: {files, regions}} = envelope;
      const recorded = file => artifacts.find(({path}) => path === envelope.receipt.input.out.replace(/\/+$/, '') + file);
      for (const [, {path, digest}] of moves) {
        artifacts.push({...recorded(continuation), path: recorded(continuation).path.replace(continuation, path),
          revision: digest.toString('hex')});
        files.push({...files.find(({file}) => '/' + file === continuation), file: path.slice(1)});
      }
      regions.continuation = second.path;
      regions.press = moves[1]?.[1].path ?? press;
      for (const [file, html] of shells) {
        let next = html.replace(/(<script type="importmap">)(.*?)(<\/script>)/s, (_, open, body, close) => {
          const map = JSON.parse(body);
          for (const [from, to] of moves.filter(([from]) => map.integrity[from.path])) {
            delete map.integrity[from.path];
            map.integrity[to.path] = 'sha256-' + to.digest.toString('base64url');
          }
          return open + JSON.stringify(map) + close;
        });
        // A shared press shell's boot verifies its loader by address and digest, each named once.
        const names = ({path, digest}) => [path.slice(1), 'sha256-' + digest.toString('base64')];
        for (const [from, to] of entries[file].press && boots ? moves.slice(1) : []) {
          for (const [i, name] of names(from).entries()) {
            assert.equal(next.split(JSON.stringify(name)).length, 2, name);
            next = next.replace(JSON.stringify(name), JSON.stringify(names(to)[i]));
          }
        }
        assert.notEqual(next, html, file);
        writeFileSync(join(out, file), next);
        regions.policies[file] = policyOf(next, !!sharedURL);
        recorded('/' + file).revision = createHash('sha256').update(next).digest('hex');
      }
      writeFileSync(record, JSON.stringify(envelope));
      await refusesToListen(out, reason);
    }
  } finally {
    for (const [file, html] of shells) writeFileSync(join(out, file), html);
    for (const {path} of [second, secondPress]) rmSync(join(out, path), {force: true});
    writeFileSync(record, original);
  }
  return legs.length;
}
