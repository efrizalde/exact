import {createHash} from 'node:crypto';
import {existsSync, readFileSync} from 'node:fs';
import {join} from 'node:path';

function reference(html) {
  const script = html.match(/<script defer src="(\/regions\/[\w-]{43}\.js)" integrity="(sha256-[^"]+)">/);
  if (script) return {path: script[1], integrity: script[2], encoding: 'base64'};
  // A split publication imports the runtime first, followed by the route data.
  const runtime = html.match(/open=\(\)=>Promise\.all\(\[import\("(regions\/[\w-]{43}\.js)"\)/);
  if (!runtime) return;
  const path = '/' + runtime[1];
  const map = html.match(/<script type="importmap">([^<]+)<\/script>/);
  return {path, integrity: JSON.parse(map[1]).integrity[path], encoding: 'base64url'};
}

export function routeSource(dir, html) {
  const ref = reference(html);
  if (!ref) return;
  return {...ref, source: checkedSource(dir, ref)};
}

export function checkedSource(dir, ref) {
  if (!/^\/regions\/[\w-]{43}\.js$/.test(ref.path)) throw Error('Unexpected region ' + ref.path);
  const source = readFileSync(join(dir, ref.path), 'utf8');
  const hash = createHash('sha256').update(source).digest();
  if ('sha256-' + hash.toString(ref.encoding) !== ref.integrity ||
      ref.path !== '/regions/' + hash.toString('base64url') + '.js') {
    throw Error('Unexpected integrity for ' + ref.path);
  }
  return source;
}

// A release can share one deferred script across its route documents. Keep an
// edited copy under its own digest so the preload and the script agree, and a
// seeded navigation cannot change the bytes served to another case.
export function routeScripts() {
  const edited = new Map();
  function edit(dir, html, mutate) {
    if (!mutate) return html;
    const script = routeSource(dir, html);
    if (!script) return mutate(html);
    const {path, integrity, encoding, source} = script;
    const body = mutate(source);
    const hash = createHash('sha256').update(body).digest();
    const url = '/regions/' + hash.toString('base64url') + '.js';
    edited.set(url, body);
    return html.replaceAll(path.slice(1), url.slice(1)).replaceAll(integrity, 'sha256-' + hash.toString(encoding));
  }

  function bytes(dir, path) {
    if (!/^\/regions\/[\w-]{43}\.js$/.test(path)) return;
    if (edited.has(path)) return edited.get(path);
    const file = join(dir, path);
    if (existsSync(file)) return readFileSync(file);
  }
  function region(dir, path) {
    const body = bytes(dir, path);
    if (body === undefined) return new Response(null, {status: 404});
    return new Response(body, {
      headers: {'content-type': 'text/javascript', 'cache-control': 'no-store'},
    });
  }
  return {edit, region, bytes, reference};
}
