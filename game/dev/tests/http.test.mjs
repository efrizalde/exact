// The tuning session's requests as HTTP on the serving build's own address, who may make them,
// what it serves beside them, and what ending a session says.
import { afterAll, beforeAll, expect, setDefaultTimeout, test } from 'bun:test';
import { mkdir, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { serve as servePage } from '../../web/build.mjs';
import * as serve from '../serve.mjs';
import { ending } from '../session.mjs';
import { TUNING, open, shared_, tidy } from './harness.mjs';
import { seeded, tidySeeds } from './seeded.mjs';

setDefaultTimeout(60_000); // a watchdog for a hang, and no bound on work
beforeAll(shared_, 600_000); // builds the checker and the description
afterAll(tidy);
afterAll(tidySeeds);
const servers = [];
afterAll(() => servers.forEach(s => s.stop(true)));

const RADIUS = 'Tuning/default/bell_radius';

/** A session served by `module`'s `start` over a page directory holding an `index.html`. */
async function served(module = serve) {
  const { session, disk, dir } = await open();
  const dist = join(dir, 'page');
  await mkdir(dist);
  await writeFile(join(dist, 'index.html'), '<!doctype html><title>A game</title><canvas></canvas>');
  const s = module.start({ session, dist, port: 0 });
  servers.push(s.server);
  const at = path => `${s.origin}/tune/${path}`;
  const post = (path, body, headers = { 'X-Tune-Token': s.token }) => fetch(at(path), { method: 'POST', headers, body: JSON.stringify(body) }).then(r => r.json());
  return { ...s, session, disk, at, post, dist };
}

test('describe, set, changed, revert and save answer as JSON over HTTP', async () => {
  const { at, post, disk, token } = await served();
  const described = await fetch(at('describe')).then(r => r.json());
  const radius = described.types.Tuning[0].fields.find(f => f.name === 'bell_radius');
  expect(radius).toEqual({ name: 'bell_radius', type: 'f32', unit: '', variants: [], value: '8.25', path: RADIUS, saved: '8.25', written: '8.25', shape: { kind: 'f32' }, fields: [], hints: { extent: null, step: null, group: null, kind: null } });
  expect(described.types.Tuning.map(r => r.key)).toEqual(['default', 'storm']);
  const set = await post('set', { path: radius.path, value: 9.5, revision: described.revision });
  expect([set.ok, typeof set.part, set.revision]).toEqual([true, 'string', described.revision + 1]);
  expect((await post('set', { path: radius.path, value: '10', revision: null })).refused).toBe('request');
  expect((await fetch(at('changed')).then(r => r.json())).changed).toEqual([{ path: radius.path, was: '8.25', is: '9.5' }]);
  const after = await fetch(at('describe')).then(r => r.json());
  expect(after.types.Tuning[0].fields.find(f => f.name === 'bell_radius')).toMatchObject({ value: '9.5', saved: '8.25', written: '9.5', shape: { kind: 'f32' }, fields: [], hints: { extent: null, step: null, group: null, kind: null } });
  expect((await post('revert', { path: radius.path })).reverted).toEqual([radius.path]);
  expect((await fetch(at('changed')).then(r => r.json())).changed).toEqual([]);
  await post('set', { path: 'Tuning/storm/round', value: '100s', revision: (await fetch(at('describe')).then(r => r.json())).revision });
  expect((await post('save', {})).saved).toEqual(['tuning.scene']);
  expect(await disk('tuning.scene')).toBe(TUNING.replace('round: 90s', 'round: 100s'));
  expect((await fetch(at('fly')).then(r => r.json())).refused).toBe('request');
  expect((await fetch(at('set'), { method: 'POST', headers: { 'X-Tune-Token': token }, body: 'not json' }).then(r => r.json())).refused).toBe('request');
});

test('HTTP preserves put-back revisions and answers identify the value changed', async () => {
  const { post, session } = await served();
  const seen = session.revision, identity = session.view.get(RADIUS).identity;
  const answer = await post('set', { path: RADIUS, value: '9' });
  expect(answer.identity).toEqual(identity);
  const refused = await post('revert', { path: RADIUS, revision: seen });
  expect(refused.refused).toBe('stale');
  expect((await session.changed()).changed).toEqual([{ path: RADIUS, was: '8.25', is: '9' }]);
  expect((await post('revert', { path: RADIUS, revision: answer.revision })).identity).toEqual(identity);
});

// Who may call: a change carries the token, from the serving build's own origin and host.
async function callers(module) {
  const s = await served(module), body = { path: RADIUS, value: '1', revision: 99 };
  expect(s.server.hostname).toBe('127.0.0.1');
  expect(s.address).toBe(`${s.origin}/tune/panel#${s.token}`);
  const refused = [
    await s.post('set', body, {}),
    await s.post('set', body, { 'X-Tune-Token': `${s.token}0` }),
    await s.post('revert', {}, {}),
    await s.post('save', {}, {}),
    await s.post('set', body, { 'X-Tune-Token': s.token, Origin: 'http://127.0.0.1:1' }),
    await s.post('set', body, { 'X-Tune-Token': s.token, Host: 'tuning.example:80' }),
    await fetch(s.at('describe'), { headers: { Origin: 'https://example.com' } }).then(r => r.json()),
  ];
  expect(refused.map(a => a.refused)).toEqual(Array(7).fill('caller'));
  expect((await s.session.changed()).changed).toEqual([]);
  const own = await s.post('set', { ...body, revision: s.session.revision }, { 'X-Tune-Token': s.token, Origin: s.origin });
  expect(own.ok).toBe(true);
}

test('item 5: a change without the token, or from another origin or host, is refused', () => callers(serve));
test('item 5 seed: a serving build that takes a change without its token is refused', async () => {
  const open = await seeded('serve.mjs', "request.headers.get('X-Tune-Token') !== token", 'false');
  await expect(callers(open)).rejects.toThrow();
});
test('item 5 seed: a serving build that takes a change from another origin is refused', async () => {
  const open = await seeded('serve.mjs', 'host !== origin || from !== origin ||', '');
  await expect(callers(open)).rejects.toThrow();
});

test('the panel, its module and the page\'s subscriber are served, and the game\'s page loads the subscriber', async () => {
  const s = await served();
  const get = path => fetch(`${s.origin}${path}`).then(async r => [r.status, r.headers.get('Content-Type'), await r.text()]);
  const [panel, module, subscriber, index] = await Promise.all(['/tune/panel', '/tune/panel.mjs', '/tune/page.mjs', '/'].map(get));
  expect([panel[0], panel[1]]).toEqual([200, 'text/html']);
  expect(panel[2]).toContain('<script type="module" src="/tune/panel.mjs">');
  expect([module[0], module[1], subscriber[0], subscriber[1]]).toEqual([200, 'text/javascript', 200, 'text/javascript']);
  expect(index[2]).toEndWith('<canvas></canvas>\n<script type="module" src="/tune/page.mjs"></script>\n');
});

test('the build and tuning servers send the media types of page files', async () => {
  const { dist, origin } = await served();
  const page = servePage(0, dist);
  servers.push(page);
  const types = { 'theme.css': 'text/css', 'app.js': 'text/javascript', 'title.woff2': 'font/woff2', 'data.bin': 'application/octet-stream' };
  for (const [file, type] of Object.entries(types)) {
    await writeFile(join(dist, file), file);
    const responses = await Promise.all([page.url, origin].map(async base => {
      const response = await fetch(new URL(file, base));
      return [response.headers.get('Content-Type'), await response.text()];
    }));
    expect(responses).toEqual([[type, file], [type, file]]);
  }
});

test('the stream tells the part the session holds, then each part a change answers', async () => {
  const s = await served(), events = [];
  const response = await fetch(s.at('stream'));
  expect(response.headers.get('Content-Type')).toBe('text/event-stream');
  const reader = response.body.getReader(), decoder = new TextDecoder();
  const next = async () => {
    const { value } = await reader.read();
    for (const line of decoder.decode(value).split('\n')) if (line.startsWith('data: ')) events.push(JSON.parse(line.slice(6)));
  };
  await next();
  expect(events[0]).toEqual({ revision: s.session.revision, part: s.session.last.part, digest: s.session.last.digest });
  const set = await s.post('set', { path: RADIUS, value: '9', revision: s.session.revision });
  await next();
  expect(events[1]).toEqual({ revision: set.revision, part: set.part, digest: set.digest });
  await reader.cancel();
});

test('ending a session says how many changes were not saved', () => {
  expect([ending(0), ending(1), ending(3)]).toEqual(['nothing unsaved', '1 unsaved change discarded: nothing was written', '3 unsaved changes discarded: nothing was written']);
});
