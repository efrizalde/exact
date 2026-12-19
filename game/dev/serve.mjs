// `bun game/dev/serve.mjs --game NAME [--looks DIR] [--description FILE] [--port N]`: the
// development build served as `build.mjs --development --serve` serves it, with a tuning session
// of the game's look files under `/tune/` (LLP 1183.012 V6 to V8): `describe`, `set` (`{ path,
// value, revision }`), `changed`, `revert` (`{ path, revision }` or nothing) and `save`, JSON in and out;
// the panel at `/tune/panel` and the game page's stream at `/tune/stream`, on the loopback
// address alone. Ending it says what was unsaved.
import { assertBunVersion } from '../web/bun-pin.mjs';
import { mkdtemp } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { checkerBinary, resident } from './checker.mjs';
import { ending, Session } from './session.mjs';

const CHANGES = ['set', 'revert', 'save', 'command', 'watch', 'playtest'];

/** The answer of a request under `/tune/`, or null for any other path. A change without
 * `token`, or any request from a host or an `Origin` other than `origin`, is refused. */
export function tune(session, { token, origin, stream = () => null, receipt = () => ({ ok: false, refused: 'receipt' }), status = () => ({ ok: true, revision: session.revision, connectedPages: 0, unsaved: session.unsaved?.() ?? [], pendingCommands: 0 }), watch = () => ({ ok: false, refused: 'page', message: 'watch requires a connected game page' }), playtest = () => ({ ok: false, refused: 'page', message: 'playtest requires a connected game page' }) }) {
  return async request => {
    const { pathname, origin: host } = new URL(request.url);
    if (!pathname.startsWith('/tune/')) return null;
    const op = pathname.slice('/tune/'.length), from = request.headers.get('Origin') ?? origin;
    if (host !== origin || from !== origin || (CHANGES.includes(op) && request.headers.get('X-Tune-Token') !== token)) {
      const message = `/tune/${op} is refused: a change is asked from ${origin} with the token of the panel's address as X-Tune-Token`;
      return Response.json({ ok: false, refused: 'caller', message }, { status: 403 });
    }
    if (op === 'stream') return stream();
    const body = request.method === 'POST' ? await request.json().catch(() => null) : {};
    if (body === null || typeof body !== 'object') return Response.json({ ok: false, refused: 'request', message: 'a request to /tune/ is a JSON object' });
    const ops = {
      status: () => status(),
      describe: () => session.describe(),
      set: () => session.set(body.path, body.value, body.revision),
      changed: () => session.changed(),
      revert: () => session.revert(body.path ?? undefined, body.revision),
      save: () => session.save(),
      command: () => session.command(body.path, body.value),
      watch: () => watch(body),
      playtest: () => playtest(body),
      answer: () => receipt(body),
    };
    const refused = { ok: false, refused: 'request', message: `/tune/${op} is not a request: ask ${Object.keys(ops).join(', ')}` };
    return Response.json(ops[op] ? await ops[op]() : refused);
  };
}

const OWN = { '/tune/panel': 'panel.html', '/tune/panel.mjs': 'panel.mjs', '/tune/page.mjs': 'page.mjs' };

/** A file of the built page, as the development build serves it, or of the panel; the game's page loads the subscriber. */
async function served(dist, pathname) {
  const { pageHeaders, servedFile } = await import('../web/build.mjs');
  const file = OWN[pathname] ? join(import.meta.dir, OWN[pathname]) : servedFile(dist, pathname);
  if (!file) return new Response('Forbidden', { status: 403 });
  const body = Bun.file(file);
  if (!(await body.exists())) return new Response('Not found', { status: 404 });
  const page = file === join(dist, 'index.html') && `${await body.text()}\n<script type="module" src="/tune/page.mjs"></script>\n`;
  return new Response(page || body, { headers: pageHeaders(body) });
}

/** Serves `dist` and `session` on the loopback address; `address` is the panel's, with its token. */
export function start({ session, dist, port = 8000, token = Buffer.from(crypto.getRandomValues(new Uint8Array(24))).toString('hex') }) {
  const streams = new Set(), now = () => `data: ${JSON.stringify({ revision: session.revision, part: session.last?.part, digest: session.last?.digest })}\n\n`;
  const pending = new Map();
  const refuse = message => ({ ok: false, refused: 'page', message });
  const finish = (id, answer) => {
    const held = pending.get(id);
    if (!held) return { ok: false, refused: 'receipt', message: 'this command is no longer awaiting an answer' };
    clearTimeout(held.timer);
    pending.delete(id);
    held.resolve(answer);
    return { ok: true };
  };
  const receipt = ({ id, ok, tick, message, data }) => {
    if (typeof id !== 'string' || typeof ok !== 'boolean' || (ok ? typeof tick !== 'string' || !/^\d+$/.test(tick) : typeof message !== 'string')) return { ok: false, refused: 'receipt', message: 'answer with the command identity and its admission or refusal' };
    return finish(id, ok ? (data === undefined ? { ok, tick } : { ok, tick, data }) : refuse(message));
  };
  const dispatchEvent = (eventName, payload, timeoutMs = 2500) => {
    if (streams.size !== 1) return Promise.resolve(refuse('open exactly one game page before sending a command'));
    const stream = [...streams][0], id = crypto.randomUUID();
    return new Promise(resolve => {
      const timer = setTimeout(() => finish(id, refuse('the page did not answer; the command may be queued: inspect the game before pressing again')), timeoutMs);
      pending.set(id, { resolve, timer, stream });
      try { stream.enqueue(`event: ${eventName}\ndata: ${JSON.stringify({ id, ...payload })}\n\n`); }
      catch { finish(id, refuse('the game page disconnected; open it before sending a command')); }
    });
  };
  session.dispatch = command => {
    if (command.payload.length > 131072) return Promise.resolve(refuse('a command exceeds 64 KiB; send a smaller command'));
    return dispatchEvent('command', { topic: command.topic, payload: command.payload });
  };
  const status = () => ({
    ok: true,
    revision: session.revision,
    connectedPages: streams.size,
    unsaved: session.unsaved?.() ?? [],
    pendingCommands: pending.size,
  });
  const watch = body => {
    const query = typeof body.query === 'string' && body.query.trim() ? body.query.trim() : 'snapshot';
    return dispatchEvent('watch', { query, entity: body.entity ?? null, component: body.component ?? null });
  };
  const playtest = body => {
    const timeoutMs = Math.min(Math.max(Number(body.timeoutMs ?? 15000) || 15000, 500), 30000);
    return dispatchEvent('playtest', { request: body }, timeoutMs);
  };
  const stream = () => {
    let held;
    const start = c => {
      streams.add((held = c));
      c.enqueue(now());
    };
    const body = new ReadableStream({ start, cancel: () => {
      streams.delete(held);
      for (const [id, p] of pending) if (p.stream === held) finish(id, refuse('the page disconnected before answering; inspect the game before pressing again'));
    } });
    return new Response(body, { headers: { 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-store' } });
  };
  let answer, told = session.last;
  const fetch = async request => {
    const pathname = decodeURIComponent(new URL(request.url).pathname);
    const done = (!OWN[pathname] && (await answer(request))) || (await served(resolve(dist), pathname));
    if (session.last !== told) {
      told = session.last;
      for (const s of streams) try { s.enqueue(now()); } catch { streams.delete(s); }
    }
    return done;
  };
  const server = Bun.serve({ port, hostname: '127.0.0.1', idleTimeout: 0, fetch });
  const origin = `http://127.0.0.1:${server.port}`;
  answer = tune(session, { token, origin, stream, receipt, status, watch, playtest });
  return { server, token, origin, address: `${origin}/tune/panel#${token}` };
}

/** The authoring description the game's `description` example writes. */
async function described(game) {
  const path = join(await mkdtemp(join(tmpdir(), 'tune-')), `${game.name}.description`);
  const run = ['cargo', 'run', '--manifest-path', 'game/Cargo.toml', '-p', game.package, '--example', 'description', '--quiet', '--', path];
  const child = Bun.spawn(run, { stdout: 'inherit', stderr: 'inherit', env: { ...process.env, CARGO_BUILD_JOBS: '4' } });
  if (await child.exited !== 0) throw new Error(`${run.join(' ')} failed; fix: give the game a \`description\` example, or pass --description <file>`);
  return path;
}

/** Builds the development page and opens its tuning session from the page description. */
export async function serving(argv = process.argv) {
  assertBunVersion();
  const flag = name => (argv.includes(name) ? argv[argv.indexOf(name) + 1] : undefined);
  const { build } = await import('../web/build.mjs');
  const { game, dist, description: exported } = await build([...argv.filter(a => a !== '--serve'), '--development']);
  const description = resolve(flag('--description') ?? (exported || await described(game)));
  const checker = resident(await checkerBinary());
  const session = await new Session({ checker, description, dir: resolve(flag('--looks') ?? join(game.dir, game.looks ?? 'content')) }).open();
  return { ...start({ session, dist, port: Number(flag('--port') ?? 8000) }), game, dist, description, session, checker };
}

if (import.meta.main) {
  const { server, origin, address, game, session, checker } = await serving();
  console.log(`${game.title}: ${origin}, its look files (${session.dir}) tuned at ${address}`);
  const end = async () => {
    console.log(ending(session.unsaved()));
    server.stop(true);
    await checker.close();
    process.exit(0);
  };
  process.on('SIGINT', end);
  process.on('SIGTERM', end);
}
