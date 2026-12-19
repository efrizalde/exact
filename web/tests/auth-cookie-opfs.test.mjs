// A web app signed in through a same-origin cookie session (LLP 1172.009 E5, E11, E15),
// driven in Chromium, Firefox and WebKit against a backend for the page that sets an
// `HttpOnly` session cookie. No script on the page reads a token: the cookie is absent from
// `document.cookie` and page storage stays empty. Each signed-in account gets its own
// directory in the origin private file system, keyed by the configured issuer, opened only
// after the session confirms the login and fenced the moment it changes, in this tab or
// another, before the session is asked again. Each behaviour has a seed, a mutation of the
// published page or of the backend, that the same case refuses.
import {login, session, withLogin} from './auth-cookie/login.mjs';
import assert from 'node:assert/strict';
import {afterAll, beforeAll, test} from 'bun:test';
import {createHash} from 'node:crypto';
import {mkdtempSync, mkdirSync, readFileSync, realpathSync, rmSync, writeFileSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {policyOf} from './route-loading/publication-host.mjs';
import {staticPublication} from '../serve/static-publication.mjs';
import {suiteBrowser} from '../../tools/browser/launch.mjs';
import {webPublisher} from './support/browser.mjs';

const root = resolve(import.meta.dir, '../..');
const fixture = join(root, 'web/tests/auth-cookie');
const engines = {
  chromium: {},
  firefox: process.env.FIREFOX_BIN ? {executablePath: process.env.FIREFOX_BIN} : {},
  webkit: process.env.WEBKIT_BIN ? {executablePath: process.env.WEBKIT_BIN} : {},
};
const MANIFEST = JSON.parse(readFileSync(join(fixture, 'app.json'), 'utf8'));
const APP = MANIFEST.app.id, ISSUER = MANIFEST.auth.issuer, OTHER_ISSUER = 'https://issuer.example';
// The channel the fixture's tabs tell each other on: one per app and configured issuer.
const CHANNEL = `exact-auth:${APP}:${ISSUER}`;
// How long a wait for the page may take: generous for the real page, shorter for a seed,
// whose refusal is a wait that never ends.
let work, publisher, server, patience = 10000;
// The tabs a case opened, whose page errors a failure reports.
let tabs = [];

// Pages beside the fixture, each with the fixture's runtime: one that only reads who is
// signed in, one that only signs out (no reader), and the fixture under another issuer.
const READING = `type Account = { state: string, subject: string, error: string }
component Reader:
  resource account = exactAccount() as shape Account
  view:
    column:
      text account.state testId="state"
      text account.subject testId="subject"
`;
// Large enough for lazy activation and the release build's queue-free sends.
// Even a page without a session reader must check before the first press.
const LEAVING = `routes nav:
  home "/" render=build
  leaving "/leaving" render=build
type AuthOutcome = { ok: bool, code: string, message: string, retryable: bool }
component Leaver:
  mutation signOutAttempt as shape AuthOutcome
  action signOut:
    send signOutAttempt = exactSignOut()
  view:
    column:
      button "Sign out" press=signOut testId="sign-out"
${'      text "Row"\n'.repeat(48)}`;

// The backend for the page: sessions by cookie, a JSON or redirect sign-in or one continuing
// at `location`, a profile and a greeting, and a sign-out and profile whose answers the test may
// hold. A second configuration on the same origin keeps its own session under `/other/`, in
// its own cookie, signing in `otherNext`. `seeds` weakens it for a seed.
const backend = {
  sessions: new Map(), next: 'alice', otherNext: 'dana', flow: 'json', location: '', hold: null, signOutHold: null, asked: [], seeds: new Set(),
  reset() {
    this.sessions.clear();
    this.next = 'alice';
    this.otherNext = 'dana';
    this.flow = 'json';
    this.hold = this.signOutHold = this.signInBody = this.write = null;
    this.asked = [];
    this.accepted = [];
    this.seeds.clear();
  },
  // Whether `method path` was asked since `mark`, an index into `asked`.
  askedSince(mark, path) {
    return this.asked.slice(mark).filter(a => a.path === path);
  },
};
// The pages the server answers, by path: the publisher's bytes, or a seed's edit of them.
let pages = {};

const json = (body, headers = {}) => new Response(JSON.stringify(body), {
  headers: {'content-type': 'application/json', 'cache-control': 'no-store', ...headers},
});
const OUTCOME = {ok: true, code: '', message: '', retryable: false};

// The session cookie of the configuration whose endpoints `path` names.
const realmOf = path => path.startsWith('/other/') ? 'exact_other' : 'exact_session';

function cookie(token, clear = false, realm = 'exact_session') {
  const flags = backend.seeds.has('script-cookie') ? '' : '; HttpOnly';
  return `${realm}=${clear ? '' : token}${flags}; SameSite=Lax; Path=/${clear ? '; Max-Age=0' : ''}`;
}

const tokenOf = (request, realm = 'exact_session') =>
  new RegExp(`(?:^|;\\s*)${realm}=([^;]+)`).exec(request.headers.get('cookie') ?? '')?.[1];

function signIn(subject) {
  const token = crypto.randomUUID();
  backend.sessions.set(token, login(subject));
  return token;
}

// A credentialed write is refused unless it comes from the page's own origin with the
// account header a cross-site form cannot send.
function sameSite(request, name) {
  return request.headers.get('x-exact-account') === name
    && (request.headers.get('sec-fetch-site') ?? 'same-origin') === 'same-origin';
}

async function serve(request) {
  const url = new URL(request.url);
  const realm = realmOf(url.pathname), path = url.pathname.replace(/^\/other\/(?!api\/)/, '/auth/').replace(/^\/other\/api\//, '/api/');
  const current = backend.sessions.get(tokenOf(request, realm));
  const claim = request.headers.get('Exact-Login');
  const call = {method: request.method, path: url.pathname, subject: current?.subject ?? '',
    claimed: claim !== null, matches: claim === (current?.generation ?? 'none')};
  backend.asked.push(call);
  if (path === '/returning') {
    const html = pages['/'];
    return new Response(new ReadableStream({
      start(controller) {
        controller.enqueue(new TextEncoder().encode(html.slice(0, html.lastIndexOf('<script'))));
      },
    }), {headers: {'content-type': 'text/html', 'content-security-policy': policyOf(html)}});
  }
  const page = pages[url.pathname === '/index.html' ? '/' : url.pathname];
  if (page) {
    // The strictest policy the page can run under: its inline scripts' digests and nothing else.
    return new Response(page, {headers: {
      'content-type': 'text/html; charset=utf-8', 'content-security-policy': policyOf(page),
    }});
  }
  if (url.pathname === '/auth/provider') {
    const token = signIn(url.searchParams.get('subject'));
    return new Response(null, {status: 302, headers: {location: url.searchParams.has('hold') ? '/returning' : '/', 'set-cookie': cookie(token)}});
  }
  if (path === '/authorize') return new Response('Continue');
  if (path === '/auth/session') return session(current);
  if (path.startsWith('/auth/') || path.startsWith('/api/')) {
    const accept = user => {
      backend.accepted.push(call);
      return handle(request, url, realm, path, user?.subject ?? '');
    };
    if (backend.seeds.has('skip comparison') && !call.matches) return accept(current);
    return withLogin(request, current, accept);
  }
  return new Response(null, {status: 404});
}

async function handle(request, url, realm, path, subject) {
  if (path === '/auth/sign-in' && request.method === 'POST') {
    if (!sameSite(request, 'exactSignIn')) return new Response(null, {status: 403});
    if (realm !== 'exact_session') return json(OUTCOME, {'set-cookie': cookie(signIn(backend.otherNext), false, realm)});
    if (backend.flow === 'redirect') return json({...OUTCOME, location: `/auth/provider?subject=${backend.next}`});
    if (backend.flow === 'to') return json({...OUTCOME, location: backend.location});
    const headers = {'set-cookie': cookie(signIn(backend.next))};
    if (!backend.signInBody) return json(OUTCOME, headers);
    const body = backend.signInBody;
    return new Response(new ReadableStream({
      async start(stream) {
        const encoder = new TextEncoder();
        stream.enqueue(encoder.encode('{'));
        await body.promise;
        stream.enqueue(encoder.encode(JSON.stringify(OUTCOME).slice(1)));
        stream.close();
      },
    }), {headers: {...headers, 'content-type': 'application/json'}});
  }
  if (path === '/auth/sign-out' && request.method === 'POST') {
    if (!sameSite(request, 'exactSignOut')) return new Response(null, {status: 403});
    if (backend.signOutHold) await backend.signOutHold.promise;
    backend.sessions.delete(tokenOf(request, realm));
    return json(OUTCOME, {'set-cookie': cookie('', true, realm)});
  }
  if (path === '/api/save' && request.method === 'POST') {
    backend.write?.started.release();
    if (backend.write) await backend.write.promise;
    return json({subject});
  }
  if (path === '/api/me') {
    if (!subject) return new Response(null, {status: 401});
    if (backend.hold) {
      backend.hold.started?.release();
      await backend.hold.promise;
    }
    return json({subject});
  }
  if (path === '/api/greeting') return json({subject: subject || 'anonymous'});
  // An ordinary send whose answer names a page on this origin: never a sign-in's continuation.
  if (path === '/api/ping' && request.method === 'POST') return json({...OUTCOME, location: `${url.origin}/ok`});
  return new Response(null, {status: 404});
}

// A promise the test releases.
function held() {
  let release;
  const promise = new Promise(resolve => { release = resolve; });
  return {promise, release};
}

// Publishes `source` with `manifest` against the backend's origin, whose declared sources name
// the origin that serves the page so the browser sends the session cookie with them, and the
// envelope the publisher records beside the site.
function publish(name, source, manifest, development = false) {
  const app = join(work, name + '-app');
  mkdirSync(app);
  writeFileSync(join(app, 'app.contract'), source.replaceAll('http://127.0.0.1:8787', server.url.origin));
  writeFileSync(join(app, 'app.json'), JSON.stringify(manifest));
  const out = join(work, name);
  const args = [publisher, '--static-web', 'build', app, '--out', out, '--json'];
  if (development) args.push('--dev');
  const run = Bun.spawnSync(args, {cwd: root});
  assert.equal(run.exitCode, 0, run.stdout.toString() + run.stderr.toString());
  writeFileSync(out + '.json', run.stdout);
  return out;
}

// Read a published document through its envelope.
const served = async (out, path = '/') => (await staticPublication(out)(path)).found.body.toString('utf8');

const published = {};
beforeAll(async () => {
  publisher = webPublisher(process.env.EXACT_BIN);
  work = realpathSync(mkdtempSync(join(root, 'target/auth-cookie-')));
  server = Bun.serve({hostname: '127.0.0.1', port: 0, fetch: serve});
  const source = readFileSync(join(fixture, 'app.contract'), 'utf8');
  assert.equal(source.split('http://127.0.0.1:8787').length, 4);
  published.out = publish('release', source, MANIFEST);
  published.release = await served(published.out);
  published.development = await served(publish('development', source, MANIFEST, true));
  published['/reading'] = await served(publish('reading', READING, MANIFEST));
  published['/leaving'] = await served(publish('leaving', LEAVING, MANIFEST), '/leaving');
  const other = structuredClone(MANIFEST);
  other.auth.issuer = OTHER_ISSUER;
  Object.assign(other.auth.web, {session: '/other/session', signIn: '/other/sign-in', signOut: '/other/sign-out'});
  published['/issuer'] = await served(publish('issuer', source.replaceAll('/api/', '/other/api/'), other));
  const routedSource = readFileSync(join(fixture, 'routed.contract'), 'utf8');
  for (const name of ['routes', 'routesDev']) {
    const out = publish(name, routedSource, MANIFEST, name === 'routesDev');
    published[name] = {'/': await served(out), '/profile': await served(out, '/profile')};
  }
}, 300000);
afterAll(() => {
  server?.stop(true);
  if (work) rmSync(work, {force: true, recursive: true});
});

// The directory the runtime derives for `subject` under `issuer`, as the page computes it.
function partitionOf(subject, issuer = ISSUER) {
  const key = JSON.stringify([issuer, subject]);
  return 'account-' + createHash('sha256').update(APP + '\n' + key).digest('hex').slice(0, 32);
}

// One edit of a published page, which must find its text exactly once.
function mutate(html, from, to) {
  assert.equal(html.split(from).length, 2, from);
  return html.replace(from, to);
}

// A new tab at `path`, `before(tab)` run before it loads.
async function openTab(context, violations, path = '/', before = async () => {}) {
  const tab = await context.newPage();
  await before(tab);
  const errors = [];
  tab.on('pageerror', error => errors.push(String(error)));
  // Requests the page gave up before their answers arrived.
  const dropped = [];
  tab.on('requestfailed', request => dropped.push(new URL(request.url()).pathname));
  await tab.exposeFunction('reportViolation', v => violations.push(v));
  await tab.addInitScript(() => document.addEventListener('securitypolicyviolation',
    e => window.reportViolation(`${e.violatedDirective} ${e.blockedURI}`)));
  await tab.goto(new URL(path, server.url).href);
  tabs.push(Object.assign(tab, {errors, dropped}));
  return tab;
}

const text = (tab, id) => tab.getByTestId(id).textContent();
const until = (tab, expected, id = 'state') => tab.waitForFunction(
  ([id, text]) => document.querySelector(`[data-testid="${id}"]`)?.textContent === text, [id, expected], {timeout: patience});
// The account handle on the app's root element, read by expressions Playwright evaluates
// outside the page's policy.
const HANDLE = "[...document.querySelectorAll('*')].find(n => n.exactAccount)?.exactAccount";
const account = (tab, call, ...args) => tab.evaluate(`${HANDLE}.${call}(...${JSON.stringify(args)})`);
// A call that settles to its value, or to the message it was refused with.
const settled = (tab, call, ...args) => {
  const result = tab.evaluate(`${HANDLE}.${call}(...${JSON.stringify(args)}).then(v => v ?? 'none', e => 'refused: ' + e.message)`);
  result.catch(() => {}); // A refused case closes the browser under it.
  return result;
};
// Waits for `tab`'s partition to be `name`, polling from outside the page: a predicate polled
// inside it would need `eval`, which the page's policy refuses.
async function opened(tab, name) {
  for (const end = Date.now() + patience; ;) {
    // A redirect sign-in navigates the tab under a poll; the next poll reads the new page.
    const partition = await tab.evaluate(`${HANDLE}?.partition()`).catch(error => {
      if (!/context was destroyed|navigat/i.test(error.message)) throw error;
    });
    if (partition === name) return;
    if (Date.now() > end) throw Error(`Timeout waiting for partition ${name}, found ${partition}`);
    await Bun.sleep(25);
  }
}
const directories = tab => tab.evaluate(async () => {
  const names = [];
  for await (const name of (await navigator.storage.getDirectory()).keys()) names.push(name);
  return names.sort();
});
const pageStorage = tab => tab.evaluate(() => ({local: localStorage.length, session: sessionStorage.length, cookie: document.cookie}));
// Holds the page's `method` on `prototype` (a global's name), past its first `skip` calls,
// until the test releases it; `window.<flag>` turns true once a call waits.
const hold = (tab, prototype, method, flag, skip = 0) => tab.evaluate(([prototype, method, flag, skip]) => {
  const proto = globalThis[prototype].prototype, original = proto[method];
  const wait = new Promise(resolve => { window['release' + flag] = resolve; });
  window[flag] = false;
  proto[method] = async function (...args) {
    if (skip-- > 0) return original.apply(this, args);
    window[flag] = true;
    await wait;
    proto[method] = original;
    return original.apply(this, args);
  };
}, [prototype, method, flag, skip]);
const release = (tab, flag) => tab.evaluate(flag => window['release' + flag](), flag);
const waiting = (tab, flag) => tab.waitForFunction(flag => window[flag] === true, flag, {timeout: patience});
// Records in `window.reads` the path of each request the page's script makes.
const recordFetches = page => page.addInitScript(() => {
  const send = window.fetch;
  window.reads = [];
  window.fetch = (url, options) => {
    window.reads.push(new URL(url, location).pathname);
    return send(url, options);
  };
});
// Resolves once `count` more requests of `tab` to `path` have ended, answered or failed. A tab
// that verifies reads the session once for each reader, and the confirming answer retires the rest.
function ended(tab, path, count) {
  const last = request => new URL(request.url()).pathname === path && --count === 0;
  const ends = ['requestfinished', 'requestfailed'].map(kind => tab.waitForEvent(kind, {predicate: last, timeout: patience}));
  return Promise.race(ends.map(end => end.catch(error => { if (count > 0) throw error; })));
}

async function signInAs(tab, subject) {
  backend.next = subject;
  backend.flow = 'json';
  await tab.getByTestId('sign-in').click();
  await until(tab, subject, 'subject');
  await opened(tab, partitionOf(subject));
}

// Runs `body(context, violations)` in a fresh browser with `seeds` weakening the backend and
// `html` (the page edits of a seed) applied to every page; nothing may violate the policy.
async function withBrowser(engine, edit, seeds, wait, body, development = false) {
  patience = wait;
  backend.reset();
  for (const seed of seeds) backend.seeds.add(seed);
  const documents = routedCases.has(body)
    ? Object.entries(development ? published.routesDev : published.routes)
    : [['/', development ? published.development : published.release], ...['/reading', '/leaving', '/issuer'].map(p => [p, published[p]])];
  pages = Object.fromEntries(documents.map(([path, html]) => [path, edit(html)]));
  const browser = await suiteBrowser(engine, engines[engine]);
  const violations = [];
  tabs = [];
  try {
    const context = await browser.newContext();
    await body(context, violations);
    assert.deepEqual(violations, []);
    assert.deepEqual(tabs.flatMap(tab => tab.errors), []);
  } catch (error) {
    const errors = tabs.flatMap(tab => tab.errors);
    if (errors.length) error.message += '\npage errors: ' + errors.join('\n');
    throw error;
  } finally {
    await browser.close();
  }
}

// Cold boot signed out, sign in Alice, keep a note across a reload, a second tab's sign-out
// fencing the first's held request and write, Bob through the redirect flow isolated from
// Alice and followed by the other tab, Alice's partition intact again with no trace of the
// refused write, and a switch to Carol from the other tab asking again what both tabs asked.
const scenario = development => async (context, violations) => {
  if (development) pages['/'] = published.development;
  const tab = await openTab(context, violations);
  // 1. Cold boot: signed out, no cookie, no page storage, no partition.
  await until(tab, 'signed-out');
  assert.deepEqual(await pageStorage(tab), {local: 0, session: 0, cookie: ''});
  assert.deepEqual(await directories(tab), []);
  assert.equal(await account(tab, 'partition'), null);
  // 2. Alice signs in through the JSON flow; both readers show her; her note is kept.
  await tab.getByTestId('sign-in').click();
  await until(tab, 'signed-in');
  assert.deepEqual([await text(tab, 'subject'), await text(tab, 'who')], ['alice', 'alice']);
  await tab.getByTestId('profile').waitFor();
  await opened(tab, partitionOf('alice'));
  await account(tab, 'write', 'note-1', 'Alice: groceries');
  await account(tab, 'write', 'note-1', 'Alice: groceries');
  assert.deepEqual(await pageStorage(tab), {local: 0, session: 0, cookie: ''});
  // 3. With the profile's answer held, the page reloads and a second tab opens; both wait
  // on their profile. The second signs out while the first is writing a note: the first
  // drops its request and its write at once and shows signed out.
  backend.hold = held();
  await tab.reload();
  await opened(tab, partitionOf('alice'));
  assert.deepEqual(await account(tab, 'list'), ['note-1']);
  assert.equal(await account(tab, 'read', 'note-1'), 'Alice: groceries');
  assert.deepEqual(await directories(tab), [partitionOf('alice')]);
  const other = await openTab(context, violations);
  await until(other, 'signed-in');
  await hold(tab, 'FileSystemWritableFileStream', 'write', 'Write');
  const writing = settled(tab, 'write', 'note-2', 'Alice: late');
  await waiting(tab, 'Write');
  const dropped = [tab, other].map(page => page.waitForEvent('requestfailed', {
    predicate: request => request.url().endsWith('/api/me'), timeout: patience,
  }));
  await other.getByTestId('sign-out').click();
  await Promise.all(dropped);
  await until(tab, 'signed-out');
  await until(other, 'signed-out');
  assert.equal(await text(tab, 'who'), '');
  await release(tab, 'Write');
  assert.equal(await writing, 'refused: signed out');
  backend.hold.release();
  backend.hold = null;
  // The held profile requests were the only app requests in flight.
  const apps = each => each.dropped.filter(path => path.startsWith('/api/'));
  assert.deepEqual([apps(tab), apps(other)], [['/api/me'], ['/api/me']]);
  assert.equal(await account(tab, 'partition'), null);
  assert.equal(await tab.getByTestId('profile').count(), 0);
  // 4. Bob signs in through the redirect flow and sees nothing of Alice's; the other tab
  // hears of it from the returning page and follows.
  backend.next = 'bob';
  backend.flow = 'redirect';
  await until(tab, 'anonymous', 'greeting');
  await tab.getByTestId('sign-in').click();
  await until(tab, 'bob', 'subject');
  await opened(tab, partitionOf('bob'));
  assert.deepEqual(await account(tab, 'list'), []);
  await until(other, 'bob', 'subject');
  await account(tab, 'write', 'note-1', 'Bob: tools');
  await tab.getByTestId('sign-out').click();
  await until(tab, 'signed-out');
  // Alice again: her note untouched, and nothing of Bob's or of the refused write.
  await signInAs(tab, 'alice');
  assert.deepEqual(await account(tab, 'list'), ['note-1']);
  assert.equal(await account(tab, 'read', 'note-1'), 'Alice: groceries');
  assert.equal(await account(tab, 'read', 'note-2'), null);
  assert.deepEqual(await directories(tab), [partitionOf('alice'), partitionOf('bob')].sort());
  assert.deepEqual(await pageStorage(tab), {local: 0, session: 0, cookie: ''});
  await tab.getByTestId('profile').waitFor();
  // 5. The other tab signs in as Carol over Alice, with no sign-out between: both tabs ask
  // again what they asked as Alice, and open Carol's partition.
  await until(other, 'alice', 'subject');
  backend.next = 'carol';
  await other.getByTestId('sign-in').click();
  for (const each of [other, tab]) await until(each, 'carol', 'profile');
  assert.equal(await text(tab, 'subject'), 'carol');
  await opened(tab, partitionOf('carol'));
  assert.deepEqual(await account(tab, 'list'), []);
  return [tab, other];
};

// Another tab's account switch through the redirect flow fences this tab at once, while its
// own session request is still held, and a failed session answer leaves it fenced. Before
// that, a malformed session answer must close the previous partition.
const switching = async (context, violations) => {
  const tab = await openTab(context, violations);
  await until(tab, 'signed-out');
  await signInAs(tab, 'alice');
  await account(tab, 'write', 'note-1', 'Alice: groceries');
  await tab.getByTestId('profile').waitFor();
  await tab.route('**/auth/session', async route => {
    const response = await route.fetch();
    return route.fulfill({response, json: {state: 'signed-in', subject: 'bob', error: 123}});
  });
  await pressed(tab, 'sign-in');
  await until(tab, 'error');
  assert.equal(await text(tab, 'subject'), '');
  assert.equal(await account(tab, 'partition'), null);
  await tab.unroute('**/auth/session');
  await tab.reload();
  await opened(tab, partitionOf('alice'));
  const verified = ended(tab, '/auth/session', 2);
  const other = await openTab(context, violations);
  await until(other, 'alice', 'subject');
  await verified;
  const asked = [];
  await tab.route('**/auth/session', route => { asked.push(route); });
  await hold(tab, 'Blob', 'text', 'Read');
  const reading = settled(tab, 'read', 'note-1');
  await waiting(tab, 'Read');
  backend.next = 'bob';
  backend.flow = 'redirect';
  await other.getByTestId('sign-in').click();
  await until(other, 'bob', 'subject');
  // Fenced before the session answers: signed out, Alice's answers gone, no partition.
  await until(tab, 'signed-out');
  assert.deepEqual([await text(tab, 'who'), await tab.getByTestId('profile').count()], ['', 0]);
  assert.equal(await account(tab, 'partition'), null);
  assert.equal(await settled(tab, 'write', 'note-2', 'Alice: late'), 'refused: signed out');
  await release(tab, 'Read');
  assert.equal(await reading, 'refused: signed out');
  // The held session request fails: the tab stays fenced.
  for (let i = 0; i < 250 && !asked.length; i++) await Bun.sleep(20);
  assert.ok(asked.length > 0);
  await Bun.sleep(200);
  for (const route of asked.splice(0)) await route.abort();
  await until(tab, 'error');
  assert.equal(await tab.getByTestId('profile').count(), 0);
  assert.equal(await account(tab, 'partition'), null);
  await tab.unroute('**/auth/session');
  // Asked again, the session names Bob, whose partition holds nothing of Alice's.
  await tab.reload();
  await until(tab, 'bob', 'subject');
  await opened(tab, partitionOf('bob'));
  assert.deepEqual(await account(tab, 'list'), []);
  return [tab, other];
};

// A sign-out asks nothing of an account-scoped source until its request settles and the
// session confirms the login: no greeting or profile request leaves with Alice's cookie, the
// answers she was shown are cleared, and a failed session answer keeps them cleared. A write
// fenced just before it commits leaves no file.
const leaving = async (context, violations) => {
  const tab = await openTab(context, violations);
  await until(tab, 'anonymous', 'greeting');
  await signInAs(tab, 'alice');
  await until(tab, 'alice', 'greeting');
  await until(tab, 'alice', 'profile');
  const verified = ended(tab, '/auth/session', 2);
  const peer = await openTab(context, violations);
  await verified;
  await until(peer, 'alice', 'greeting');
  await until(peer, 'alice', 'profile');
  await account(tab, 'write', 'note-1', 'Alice: groceries');
  await hold(tab, 'FileSystemWritableFileStream', 'close', 'Close');
  const writing = settled(tab, 'write', 'note-3', 'Alice: late');
  await waiting(tab, 'Close');
  backend.signOutHold = held();
  const mark = backend.asked.length;
  await tab.getByTestId('sign-out').click();
  await until(tab, 'signed-out');
  await until(peer, 'signed-out');
  assert.deepEqual([await text(tab, 'greeting'), await tab.getByTestId('profile').count()], ['', 0]);
  assert.equal(await account(tab, 'partition'), null);
  assert.equal(await account(peer, 'partition'), null);
  await release(tab, 'Close');
  assert.equal(await writing, 'refused: signed out');
  // Another tab names Alice's session, and an overlapping third tab starts and settles its own
  // sign-out first while this tab's sign-out POST is still pending: both the signing-out tab
  // and its peer keep the fence, ask nothing, open no partition, and send nothing.
  await tab.evaluate(([name, subject]) => {
    const c = new BroadcastChannel(name);
    c.postMessage({tab: 'another', subject, sure: true});
    c.postMessage({tab: 'third', subject: '', sure: false});
    c.postMessage({tab: 'third', subject, sure: true});
    c.close();
  }, [CHANNEL, 'alice']);
  await tab.getByTestId('ping').click();
  await peer.getByTestId('ping').click();
  await Bun.sleep(300);
  for (const path of ['/api/ping', '/api/greeting', '/api/me', '/auth/session']) assert.deepEqual(backend.askedSince(mark, path), [], path);
  assert.equal(await account(tab, 'partition'), null);
  assert.equal(await account(peer, 'partition'), null);
  assert.ok(!tab.dropped.includes('/auth/sign-out'), 'sign-out dropped');
  await peer.close();
  const failed = [];
  await tab.route('**/auth/session', route => { failed.push(route.request().url()); return route.abort(); });
  backend.signOutHold.release();
  for (let i = 0; i < 250 && !failed.length; i++) await Bun.sleep(20);
  assert.ok(failed.length > 0);
  await until(tab, 'error');
  assert.deepEqual([await text(tab, 'greeting'), await tab.getByTestId('profile').count()], ['', 0]);
  for (const path of ['/api/greeting', '/api/me']) assert.deepEqual(backend.askedSince(mark, path), [], path);
  await tab.unroute('**/auth/session');
  await tab.reload();
  await until(tab, 'anonymous', 'greeting');
  // Alice again: the fenced write left neither its name nor its stage.
  await signInAs(tab, 'alice');
  await until(tab, 'alice', 'greeting');
  assert.deepEqual(await account(tab, 'list'), ['note-1']);
  assert.equal(await account(tab, 'read', 'note-3'), null);
  const files = () => tab.evaluate(`(async () => { const names = []; for await (const name of (await (await navigator.storage.getDirectory()).getDirectoryHandle(${JSON.stringify(partitionOf('alice'))})).keys()) names.push(name); return names.sort(); })()`);
  assert.deepEqual(await files(), ['note-1']);
  // A write fenced while it moves into place, or, without `move`, while it writes or closes
  // the named file, is refused and leaves no file.
  const moves = await tab.evaluate(() => typeof FileSystemFileHandle.prototype.move === 'function');
  const races = [['FileSystemFileHandle', 'move', 0], ['FileSystemWritableFileStream', 'write', 1], ['FileSystemWritableFileStream', 'close', 1]];
  for (const [n, [prototype, method, skip]] of races.entries()) {
    if (method === 'move' && !moves) continue;
    if (method !== 'move') await tab.evaluate(() => { window.keptMove = FileSystemFileHandle.prototype.move; FileSystemFileHandle.prototype.move = undefined; });
    await hold(tab, prototype, method, 'Race', skip);
    const racing = settled(tab, 'write', `note-${4 + n}`, 'Alice: raced');
    await waiting(tab, 'Race');
    await tab.getByTestId('sign-out').click();
    await until(tab, 'signed-out');
    await release(tab, 'Race');
    assert.equal(await racing, 'refused: signed out', method);
    if (method !== 'move') await tab.evaluate(() => { FileSystemFileHandle.prototype.move = window.keptMove; });
    await signInAs(tab, 'alice');
    assert.deepEqual(await files(), ['note-1']);
    // Overwriting an existing note while fenced during move/write/close must preserve the original note.
    if (method !== 'move') await tab.evaluate(() => { window.keptMove = FileSystemFileHandle.prototype.move; FileSystemFileHandle.prototype.move = undefined; });
    await hold(tab, prototype, method, 'Race', skip);
    const overwriting = settled(tab, 'write', 'note-1', 'Alice: overwritten late');
    await waiting(tab, 'Race');
    await tab.getByTestId('sign-out').click();
    await until(tab, 'signed-out');
    await release(tab, 'Race');
    assert.equal(await overwriting, 'refused: signed out', `overwrite ${method}`);
    if (method !== 'move') await tab.evaluate(() => { FileSystemFileHandle.prototype.move = window.keptMove; });
    await signInAs(tab, 'alice');
    assert.deepEqual(await files(), ['note-1']);
    assert.equal(await account(tab, 'read', 'note-1'), 'Alice: groceries', `preserved ${method}`);
  }
  return [tab];
};

// A page with no reader numbers its session asks: a delayed answer naming Alice, asked as it
// loaded, never overrides a newer one naming Bob, nor opens Alice's directory.
const delayed = async (context, violations) => {
  const tab = await openTab(context, violations);
  await until(tab, 'signed-out');
  await signInAs(tab, 'alice');
  const asked = held();
  let late;
  const leaver = await openTab(context, violations, '/leaving', async page => {
    await page.addInitScript(() => {
      const open = FileSystemDirectoryHandle.prototype.getDirectoryHandle;
      // Deliver even if the session request has already been aborted.
      const send = window.fetch;
      window.fetch = (url, options) => send(url, {...options, signal: undefined});
      window.openedDirectories = [];
      FileSystemDirectoryHandle.prototype.getDirectoryHandle = function (name, ...rest) {
        window.openedDirectories.push(name);
        return open.call(this, name, ...rest);
      };
    });
    let first = true;
    await page.route('**/auth/session', async route => {
      if (!first) return route.continue();
      first = false;
      const response = await route.fetch();
      late = () => route.fulfill({response});
      asked.release();
    });
  });
  await asked.promise;
  // Bob signs in in the first tab, which tells the page: it asks again and opens his partition.
  await signInAs(tab, 'bob');
  await opened(leaver, partitionOf('bob'));
  await late();
  await Bun.sleep(300);
  assert.equal(await account(leaver, 'partition'), partitionOf('bob'));
  assert.deepEqual(await leaver.evaluate(() => window.openedDirectories), [partitionOf('bob')]);
  return [tab, leaver];
};

// Pages beside the fixture's: one that only reads the account follows the session and
// fences on another tab's sign-out; one that only signs out (no reader) asks the session
// itself, opens the partition, and fences every other tab before its request settles. A
// configuration with another issuer and session on the same origin keeps its own subject and
// partition, and neither configuration fences the other.
const variants = async (context, violations) => {
  const tab = await openTab(context, violations);
  await until(tab, 'signed-out');
  await signInAs(tab, 'alice');
  await account(tab, 'write', 'note-1', 'Alice: groceries');
  const reader = await openTab(context, violations, '/reading');
  await until(reader, 'alice', 'subject');
  await opened(reader, partitionOf('alice'));
  const leaver = await openTab(context, violations, '/leaving');
  await opened(leaver, partitionOf('alice'));
  const issuer = await openTab(context, violations, '/issuer');
  await until(issuer, 'signed-out');
  const signInOther = async () => {
    await issuer.getByTestId('sign-in').click();
    await until(issuer, 'dana', 'subject');
    await opened(issuer, partitionOf('dana', OTHER_ISSUER));
  };
  await signInOther();
  assert.deepEqual(await account(issuer, 'list'), []);
  // The other configuration's sign-out, held, fences none of this one's tabs.
  backend.signOutHold = held();
  await issuer.getByTestId('sign-out').click();
  await until(issuer, 'signed-out');
  await Bun.sleep(300);
  for (const each of [tab, reader]) assert.equal(await text(each, 'subject'), 'alice');
  for (const each of [tab, reader, leaver]) assert.equal(await account(each, 'partition'), partitionOf('alice'));
  backend.signOutHold.release();
  await until(issuer, 'anonymous', 'greeting');
  await signInOther();
  assert.deepEqual(await account(tab, 'list'), ['note-1']);
  // This configuration's sign-out-only page fences its tabs before its request settles, and
  // none of the other configuration's.
  backend.signOutHold = held();
  await leaver.getByTestId('sign-out').click();
  for (const each of [tab, reader]) await until(each, 'signed-out');
  assert.deepEqual([await text(tab, 'subject'), await text(tab, 'who')], ['', '']);
  for (const each of [tab, reader, leaver]) assert.equal(await account(each, 'partition'), null);
  backend.signOutHold.release();
  await Bun.sleep(300);
  for (const each of [tab, reader]) assert.equal(await text(each, 'state'), 'signed-out');
  assert.equal(await text(issuer, 'subject'), 'dana');
  assert.equal(await account(issuer, 'partition'), partitionOf('dana', OTHER_ISSUER));
  return [tab, reader, leaver, issuer];
};

// Only a sign-in that succeeded continues at another page, and only on the page's origin or
// the configured issuer's, at an HTTPS or loopback HTTP URL: an ordinary send's answer naming
// a page on this origin, a sign-in's naming an unconfigured origin, or a `blob:` URL inside
// the issuer's origin, navigates nowhere.
const continuing = async (context, violations) => {
  const elsewhere = [];
  await context.route('https://evil.example/**', route => {
    elsewhere.push(route.request().url());
    return route.fulfill({contentType: 'text/html', body: 'elsewhere'});
  });
  const tab = await openTab(context, violations);
  await until(tab, 'signed-out');
  await signInAs(tab, 'alice');
  const mark = backend.asked.length;
  await tab.getByTestId('ping').click();
  for (let i = 0; i < 250 && !backend.askedSince(mark, '/api/ping').length; i++) await Bun.sleep(20);
  await Bun.sleep(500);
  assert.deepEqual(backend.askedSince(mark, '/ok'), [], 'continued an ordinary send');
  assert.equal(tab.url(), server.url.href);
  // An unconfigured origin; a `blob:` URL whose inner origin is the configured issuer's; one
  // the page made itself, which the browser would open.
  const own = await tab.evaluate(() => URL.createObjectURL(new Blob(['<title>blob</title>'], {type: 'text/html'})));
  backend.flow = 'to';
  for (const location of ['https://evil.example/steal', `blob:${ISSUER}/7d1c0de0-0000-4000-8000-000000000000`, own]) {
    backend.location = location;
    const from = backend.asked.length;
    await tab.getByTestId('sign-in').click();
    for (let i = 0; i < 250 && !backend.askedSince(from, '/auth/sign-in').length; i++) await Bun.sleep(20);
    await Bun.sleep(500);
    assert.deepEqual(elsewhere, [], location);
    assert.equal(tab.url(), server.url.href, location);
    assert.equal(await text(tab, 'subject'), 'alice', location);
  }
  await until(tab, 'alice', 'subject');
  return [tab];
};

// A partition that cannot open is reported as storage unavailable, not as a sign-out.
const unavailable = async (context, violations) => {
  await context.addInitScript(() => {
    StorageManager.prototype.getDirectory = () => Promise.reject(new DOMException('denied', 'SecurityError'));
  });
  const tab = await openTab(context, violations);
  await until(tab, 'signed-out');
  backend.next = 'alice';
  await tab.getByTestId('sign-in').click();
  await until(tab, 'alice', 'subject');
  assert.match(await settled(tab, 'list'), /^refused: account storage is unavailable: denied/);
  assert.equal(await account(tab, 'partition'), null);
  return [tab];
};

// A URL-only profile read would qualify for early launch on a public page.
const routed = async (context, violations) => {
  const tab = await openTab(context, violations);
  await until(tab, 'anonymous', 'greeting');
  await signInAs(tab, 'first');
  await until(tab, 'first', 'greeting');
  assert.equal(backend.askedSince(0, '/api/greeting').at(-1).subject, 'first');
  await tab.evaluate(`window.firstHandle=${HANDLE},true`);
  const visit = async () => {
    backend.hold = {...held(), started: held()};
    const request = tab.waitForRequest('**/api/me');
    await tab.getByTestId('open').click();
    await until(tab, 'profile', 'route');
    assert.equal(await tab.evaluate(`window.firstHandle===${HANDLE}`), true);
    await backend.hold.started.promise;
    return request;
  };
  const dropped = async request => {
    backend.hold.release();
    backend.hold = null;
    assert.equal(await request.response(), null);
  };
  const back = async () => {
    await tab.goBack();
    await until(tab, 'home', 'route');
  };
  const cleared = async tab => {
    await until(tab, 'signed-out');
    assert.deepEqual(await Promise.all(['subject', 'greeting', 'profile'].map(id => text(tab, id))), ['', '', '']);
    assert.equal(await account(tab, 'partition'), null);
  };

  // Leaving the visit drops its request and keeps the document's login.
  const retired = await visit();
  await back();
  await dropped(retired);
  assert.equal(await text(tab, 'greeting'), 'first');

  // A direct entry waits for the session, then sends both reads with its cookie.
  const mark = backend.asked.length;
  let session = held();
  const verified = ended(tab, '/auth/session', 1);
  const peer = await openTab(context, violations, '/profile', async page => {
    await recordFetches(page);
    await page.route('**/auth/session', async route => { await session.promise; await route.continue(); });
  });
  await until(peer, 'profile', 'route');
  assert.deepEqual(await peer.evaluate(() => window.reads), ['/auth/session'], 'read before confirmation');
  session.release();
  await until(peer, 'first', 'profile');
  assert.equal(backend.askedSince(mark, '/api/me').at(-1).subject, 'first');
  await verified;

  // A cached document may miss a login change while it is suspended.
  await peer.evaluate(() => dispatchEvent(new PageTransitionEvent('pagehide', {persisted: true})));
  assert.equal(await text(peer, 'profile'), '', 'cached a private answer');
  await peer.evaluate(() => dispatchEvent(new PageTransitionEvent('pageshow', {persisted: true})));
  await until(peer, 'first', 'profile');

  // Hold confirmation on both sides of a switch in the other tab.
  const switched = await visit();
  const confirm = held();
  let checks = 0;
  tab.on('request', request => { if (new URL(request.url()).pathname === '/auth/session') checks++; });
  await tab.route('**/auth/session', async route => { await confirm.promise; await route.continue(); });
  session = held();
  backend.next = 'second';
  const checking = peer.waitForRequest('**/auth/session');
  await peer.getByTestId('sign-in').click();
  await checking;
  assert.equal(await text(peer, 'greeting'), '', 'sign-in retained a private answer');
  await cleared(peer);
  await cleared(tab);
  session.release();
  await until(peer, 'second', 'subject');
  await dropped(switched);
  await cleared(tab);
  confirm.release();
  await until(tab, 'second', 'profile');
  await until(tab, 'second', 'greeting');
  assert.equal(checks, 1, 'session confirmations for one account switch');
  await back();

  // Back cannot revive a held answer or start a request under the old cookie.
  const signedOut = await visit();
  backend.signOutHold = held();
  const leaving = backend.asked.length;
  await tab.getByTestId('sign-out').click();
  await cleared(tab);
  await cleared(peer);
  await back();
  await dropped(signedOut);
  await cleared(tab);
  assert.deepEqual(backend.asked.slice(leaving).map(r => r.path), ['/auth/sign-out']);
  backend.signOutHold.release();
  await until(tab, 'anonymous', 'greeting');
  await until(peer, 'anonymous', 'greeting');
  assert.equal(await text(tab, 'profile'), '');
};

// A peer must stop using its old answers before the browser can replace
// the cookie, even when the sign-in response has not finished downloading.
const changing = async (context, violations) => {
  const tab = await openTab(context, violations);
  await until(tab, 'signed-out');
  await signInAs(tab, 'first');
  await until(tab, 'first', 'greeting');
  const peer = await openTab(context, violations, '/profile');
  await until(peer, 'first', 'profile');
  await peer.getByTestId('copy').click();
  await until(peer, 'first', 'draft');
  await peer.getByTestId('remember').last().click();
  assert.equal(await peer.getByTestId('note').last().textContent(), 'first');
  const write = backend.write = {...held(), started: held()};
  const request = peer.waitForRequest('**/api/save');
  await peer.getByTestId('save').click();
  await write.started.promise;
  await peer.getByTestId('save').click();

  backend.next = 'second';
  const body = backend.signInBody = held();
  const headers = tab.waitForResponse('**/auth/sign-in');
  try {
    await tab.getByTestId('sign-in').click();
    await headers;
    const session = (await context.cookies()).find(c => c.name === 'exact_session');
    assert.equal(backend.sessions.get(session.value)?.subject, 'second');
    for (const page of [tab, peer]) {
      assert.equal(await text(page, 'greeting'), '', 'prior answer at cookie change');
      assert.equal(await text(page, 'draft'), '', 'prior draft at cookie change');
    }
    assert(!JSON.stringify(await peer.evaluate(() => navigation.entries().map(e => e.getState()))).includes('first'),
      'private draft in history');
    assert(!(await peer.getByTestId('note').allTextContents()).includes('first'), 'prior visit draft at cookie change');
    await peer.getByTestId('save').click();
    write.release();
    assert.equal(await (await request).response(), null);
  } finally {
    body.release();
    write.release();
  }
  await until(peer, 'second', 'profile');
  assert.equal(await text(peer, 'saved'), '');
  assert.equal(await text(peer, 'save-failure'), 'login-changed');
  assert.equal(backend.askedSince(0, '/api/save').length, 1);

  // A different subject in the peer's session reply cannot reopen its old login.
  await peer.evaluate(() => {
    const subject = document.querySelector('[data-testid="subject"]');
    const check = document.querySelector('[data-testid="check"]');
    const observer = new MutationObserver(() => {
      if (!subject.textContent && check.textContent !== 'failed') return;
      observer.disconnect();
      window.confirmed = subject.textContent;
    });
    observer.observe(document.body, {subtree: true, childList: true, characterData: true});
  });
  await peer.route('**/auth/session', async route => route.fulfill({
    response: await route.fetch(), json: {state: 'signed-in', subject: 'second', error: ''},
  }), {times: 1});
  const markPeer = backend.asked.length;
  backend.next = 'first';
  await tab.getByTestId('sign-in').click();
  await peer.waitForFunction(() => window.confirmed !== undefined, null, {timeout: patience});
  assert.equal(await peer.evaluate(() => window.confirmed), '', 'stale confirmation reopened the old login');
  assert.equal(await text(peer, 'check'), 'failed', 'contradictory confirmation');
  assert.deepEqual(backend.askedSince(markPeer, '/api/me'), []);
  await until(tab, 'first', 'subject');

  // A provider can continue at a same-origin path outside the route table.
  backend.flow = 'redirect';
  backend.next = 'third';
  await tab.getByTestId('sign-in').click();
  await until(tab, 'third', 'greeting');
  await until(peer, 'third', 'profile');

  // Opening a new tab after the broadcast misses the sign-out notice.
  backend.signOutHold = held();
  await tab.route('**/auth/session', route => route.fulfill({
    headers: {'Exact-Login': login('third').generation, 'Cache-Control': 'no-store'},
    json: {state: 'signed-in', subject: 'third', error: ''},
  }));
  const leaving = tab.waitForRequest('**/auth/sign-out');
  await tab.getByTestId('sign-out').click();
  await leaving;
  const mark = backend.asked.length;
  const direct = await openTab(context, violations, '/profile');
  await until(direct, 'profile', 'route');
  try {
    await direct.waitForFunction(async name =>
      document.querySelector('[data-testid="subject"]').textContent ||
      (await navigator.locks.query()).pending.some(lock => lock.name === name), CHANNEL, {timeout: patience});
    assert.deepEqual(backend.askedSince(mark, '/auth/session'), [], 'session asked during sign-out');
  } finally {
    backend.signOutHold.release();
  }
  await until(tab, 'failed', 'check');
  assert.equal(await text(tab, 'subject'), '', 'sign-out reopened the previous login');
  await until(direct, 'anonymous', 'greeting');
  assert.equal(await text(direct, 'profile'), '');
};

// The callback document can remain suspended indefinitely after Set-Cookie.
// Observe every render in the other tab, including the turn before rejection.
async function observe(tab) {
  await tab.addInitScript(() => {
    const get = id => document.querySelector('[data-testid="'+id+'"]')?.textContent;
    window.framesSeen = [];
    new MutationObserver(() => framesSeen.push(['subject', 'greeting', 'profile', 'saved'].map(get)))
      .observe(document, {subtree: true, childList: true, characterData: true});
  });
}

async function install(context, subject) {
  const value = signIn(subject);
  await context.addCookies([{name: 'exact_session', value, httpOnly: true, url: server.url.href}]);
  return value;
}

const pressed = (tab, id) => tab.getByTestId(id).click({timeout: patience});
const api = call => call.path.startsWith('/api/');
const sessions = () => backend.askedSince(0, '/auth/session');
const privateFrames = tab => tab.evaluate(() => framesSeen.filter(([subject, ...values]) =>
  values.some(v => v && v !== 'anonymous' && v !== subject)));

async function delayedCheck(context, violations, routed, redirect) {
  await install(context, 'first');
  const provider = redirect ? await openTab(context, violations) : await context.newPage();
  if (redirect) {
    await until(provider, 'first', 'greeting');
    backend.flow = 'to';
    backend.location = '/authorize';
    await Promise.all([provider.waitForURL('**/authorize', {timeout: patience}), pressed(provider, 'sign-in')]);
  }
  const checks = [], started = held(), replies = held(), write = held();
  const tab = await openTab(context, violations, routed ? '/profile' : '/', async page => {
    await observe(page);
    await page.route('**/auth/session', async route => {
      const response = await route.fetch();
      checks.push(() => route.fulfill({response}));
      if (checks.length === (routed ? 1 : 2)) started.release();
    });
    await page.route('**/api/**', async route => {
      const response = await route.fetch();
      if (route.request().method() === 'POST') write.release();
      await replies.promise;
      await route.fulfill({response});
    });
  });
  await started.promise;
  await tab.unroute('**/auth/session');
  assert.equal(backend.asked.filter(api).length, redirect ? (routed ? 1 : 2) : 0, 'read before confirmation');
  // The redirect sets a cookie but the destination cannot announce it.
  await provider.goto(new URL('auth/provider?subject=second&hold', server.url).href, {waitUntil: 'commit'});
  const mark = backend.asked.length;
  try {
    await Promise.all(checks.map(send => send()));
    await until(tab, 'first', 'subject');
    await pressed(tab, routed ? 'save' : 'ping');
    if (routed) await pressed(tab, 'save');
    await write.promise;
    const received = backend.asked.slice(mark).filter(api);
    assert.equal(received.length, 3, 'two reads and one write');
    assert(received.every(call => call.subject === 'second' && call.claimed && !call.matches));
    assert.equal(backend.accepted.filter(call => !call.matches).length, 0, 'applied stale work');
  } finally {
    replies.release();
  }
  await until(tab, 'second', 'profile');
  await until(tab, 'second', 'greeting');
  assert.deepEqual(await privateFrames(tab), [], 'mixed accounts');
  assert.equal(backend.accepted.filter(call => api(call) && call.method === 'POST').length, 0, 'replayed write');
  assert.equal(new URL(provider.url()).pathname, '/returning');
}

const redirectDuringCheck = (...args) => delayedCheck(...args, true, true);
const plainRedirect = (...args) => delayedCheck(...args, false, true);
const lateCheck = (...args) => delayedCheck(...args, true, false);

async function staleTab(context, violations, signOut, routed = true) {
  await install(context, 'first');
  const tab = await openTab(context, violations, routed ? '/profile' : '/', observe);
  await until(tab, 'first', 'profile');
  for (const via of signOut ? [false] : [false, true]) {
    if (!signOut) await pressed(tab, 'copy');
    if (via) await install(context, 'second');
    const current = await install(context, 'first');
    const path = signOut ? '/auth/sign-out' : '/api/save';
    const rejected = tab.waitForResponse('**' + path, {timeout: patience});
    await pressed(tab, signOut ? 'sign-out' : 'save');
    const response = await rejected;
    assert.equal(response.status(), 409, 'stale action');
    assert.equal(response.headers()['exact-login'], 'changed');
    assert.equal(response.headers()['cache-control'], 'no-store');
    assert.equal(backend.accepted.filter(call => call.method === 'POST').length, 0);
    assert((await context.cookies()).some(c => c.value === current), 'lost current login');
    if (routed) await until(tab, '', 'draft');
    await until(tab, 'first', 'profile');
  }
}
const repeatLogin = (context, violations) => staleTab(context, violations, false);
const staleSignOut = (context, violations) => staleTab(context, violations, true);
const plainSignOut = (context, violations) => staleTab(context, violations, true, false);

async function staleSession(context, violations) {
  let attempts = 0;
  const stale = signIn('old');
  await install(context, 'current');
  const tab = await openTab(context, violations, '/', async page => {
    await page.route('**/auth/session', route => {
      if (++attempts > 2) return route.abort();
      const record = backend.sessions.get(stale);
      return route.fulfill({headers: {'Exact-Login': record.generation, 'Cache-Control': 'no-store'},
        json: {state: 'signed-in', subject: record.subject, error: ''}});
    });
    await observe(page);
  });
  await until(tab, 'error');
  assert.equal(attempts, 2, 'retried rejected login');
  assert.equal(backend.asked.filter(api).length, 1);
  assert.equal(backend.accepted.length, 0);
  assert.deepEqual(await privateFrames(tab), []);
}

async function missingSession(context, violations) {
  const tab = await openTab(context, violations, '/profile', page =>
    page.route('**/auth/session', route => route.fulfill({
      headers: {'Cache-Control': 'no-store'}, json: {state: 'signed-in', subject: 'first', error: ''},
    })));
  await until(tab, 'error');
  assert.match(await text(tab, 'error'), /Exact-Login/);
  await pressed(tab, 'save');
  await pressed(tab, 'sign-out');
  assert.deepEqual(backend.asked.filter(call => api(call) || call.method === 'POST'), [], 'sent before Exact-Login confirmation');
}

async function wrongAnswer(context, violations, missing) {
  const old = await install(context, 'first');
  const tab = await openTab(context, violations, '/', observe);
  await until(tab, 'first', 'greeting');
  await signInAs(tab, 'second');
  await until(tab, 'second', 'greeting');
  await tab.route('**/api/me', route => route.fulfill({
    headers: missing ? {} : {'Exact-Login': backend.sessions.get(old).generation}, json: {subject: 'first'},
  }));
  await pressed(tab, 'open');
  await tab.waitForFunction(() => document.querySelector('[data-testid="state"]').textContent === 'error' ||
    document.querySelector('[data-testid="profile"]').textContent, null, {timeout: patience});
  assert.deepEqual(await privateFrames(tab), [], 'cached answer escaped');
  assert.equal(await text(tab, 'profile'), '');
  assert.equal(sessions().length, 3, 'unbounded session checks');
  assert.match(await text(tab, 'error'), /Exact-Login/);
}
const cachedAnswer = (context, violations) => wrongAnswer(context, violations, false);
const missingAnswer = (context, violations) => wrongAnswer(context, violations, true);

async function conflict(context, violations) {
  const token = await install(context, 'first');
  const tab = await openTab(context, violations);
  await until(tab, 'first', 'greeting');
  await tab.route('**/api/save', route => route.fulfill({
    status: 409, headers: {'Exact-Login': backend.sessions.get(token).generation}, body: 'conflict',
  }));
  await pressed(tab, 'save');
  await until(tab, 'error', 'save-failure');
  assert.equal(await text(tab, 'greeting'), 'first');
  assert.equal(sessions().length, 1, 'application conflict fenced the login');
}

async function signedOut(context, violations) {
  const tab = await openTab(context, violations, '/', observe);
  await until(tab, 'anonymous', 'greeting');
  await install(context, 'second');
  const check = tab.waitForResponse('**/api/me', {timeout: patience});
  await tab.route('**/auth/session', () => {});
  await pressed(tab, 'open');
  assert.equal((await check).status(), 409, 'signed-out read reached the handler');
  assert.deepEqual(await privateFrames(tab), []);
  assert.equal(await text(tab, 'profile'), '');
  assert.equal(backend.accepted.length, 1);
}

async function confined(context, violations) {
  const log = [];
  context.on('request', request => log.push(request.url()));
  context.on('console', message => log.push(message.text()));
  const tab = await openTab(context, violations, '/', page => page.addInitScript(() => {
    const post = BroadcastChannel.prototype.postMessage;
    window.messages = [];
    BroadcastChannel.prototype.postMessage = function (msg) {
      messages.push([this.name, msg]);
      return post.call(this, msg);
    };
  }));
  await until(tab, 'anonymous', 'greeting');
  await signInAs(tab, 'first');
  await until(tab, 'first', 'greeting');
  await pressed(tab, 'open');
  await until(tab, 'first', 'profile');
  await tab.goBack();
  await until(tab, 'home', 'route');
  await tab.goForward();
  await until(tab, 'first', 'profile');
  assert.equal(sessions().length, 2, 'extra session reads');
  assert(sessions().every(c => !c.claimed));
  assert.equal(backend.accepted.length, 5);
  assert(backend.accepted.every(c => c.matches));
  log.push(await tab.evaluate(() => [localStorage, sessionStorage, messages, document.cookie,
    navigation.entries().map(e => e.getState()), history.state, [...document.querySelectorAll('*')].find(n => n.exact)?.exact.work]));
  log.push(await directories(tab), await tab.evaluate(() => indexedDB.databases()));
  for (const {generation} of backend.sessions.values()) {
    assert(!JSON.stringify(log).includes(generation), 'generation escaped');
  }
}

// A document that opens under the same login leaves this tab's draft and outstanding write
// alone. Under the same subject with a new generation this tab's session read fences it. Under
// another subject this tab is fenced before its session read answers.
async function arriving(context, violations) {
  await install(context, 'first');
  const tab = await openTab(context, violations, '/profile', observe);
  await until(tab, 'first', 'profile');
  await pressed(tab, 'copy');
  await until(tab, 'first', 'draft');
  const write = backend.write = {...held(), started: held()};
  await pressed(tab, 'save');
  await write.started.promise;
  const verified = ended(tab, '/auth/session', 1);
  const same = await openTab(context, violations);
  await until(same, 'first', 'greeting');
  await verified;
  write.release();
  await until(tab, 'first', 'saved');
  assert.equal(await text(tab, 'draft'), 'first', 'a tab opening cleared the draft');
  await same.close();

  await install(context, 'first');
  const again = await openTab(context, violations);
  await until(again, 'first', 'greeting');
  await until(tab, '', 'draft');
  await until(tab, 'first', 'profile');
  await again.close();

  await install(context, 'second');
  const session = held();
  await tab.route('**/auth/session', async route => { await session.promise; await route.continue(); });
  const mark = backend.asked.length;
  const other = await openTab(context, violations);
  await until(other, 'second', 'greeting');
  await until(tab, '', 'profile');
  session.release();
  await until(tab, 'second', 'profile');
  assert.deepEqual(backend.asked.slice(mark).filter(call => call.claimed && !call.matches), [], 'sent stale work');
  assert.deepEqual(await privateFrames(tab), [], 'mixed accounts');
}

// Back, Forward and a restored document follow the rules of a direct entry. A visit read
// under a login that has since changed is rejected. A restored document shows nothing
// private and reads nothing before the session confirms the login.
async function restored(context, violations) {
  await install(context, 'first');
  const tab = await openTab(context, violations, '/', async page => {
    await observe(page);
    await recordFetches(page);
  });
  await until(tab, 'first', 'greeting');
  await pressed(tab, 'open');
  await until(tab, 'first', 'profile');
  await tab.goBack();
  await until(tab, 'home', 'route');
  await install(context, 'second');
  const stale = tab.waitForResponse('**/api/me', {timeout: patience});
  await tab.goForward();
  assert.equal((await stale).status(), 409, 'stale visit read');
  await until(tab, 'second', 'profile');
  await until(tab, 'second', 'greeting');
  await tab.evaluate(() => dispatchEvent(new PageTransitionEvent('pagehide', {persisted: true})));
  assert.deepEqual(await Promise.all(['subject', 'greeting', 'profile'].map(id => text(tab, id))), ['', '', ''],
    'cached a private answer');
  await install(context, 'third');
  const session = held();
  await tab.route('**/auth/session', async route => { await session.promise; await route.continue(); });
  const asking = tab.waitForRequest('**/auth/session', {timeout: patience});
  await tab.evaluate(() => { window.reads = []; dispatchEvent(new PageTransitionEvent('pageshow', {persisted: true})); });
  await asking;
  assert.deepEqual(await tab.evaluate(() => window.reads), ['/auth/session'], 'read before confirmation');
  session.release();
  await until(tab, 'third', 'profile');
  await until(tab, 'third', 'greeting');
  assert.equal(backend.accepted.filter(call => !call.matches).length, 0, 'applied stale work');
  assert.deepEqual(await privateFrames(tab), [], 'mixed accounts');
}

// A write in flight when a peer starts an account POST is retired at the fence: the answer
// the backend gave under the login that held is not applied and `then` does not run. The
// peer still confirms its POST after it hears another tab's notice.
async function fencedWrite(context, violations) {
  await install(context, 'first');
  const tab = await openTab(context, violations, '/profile');
  await until(tab, 'first', 'profile');
  const peer = await openTab(context, violations);
  await until(peer, 'first', 'greeting');
  const write = backend.write = {...held(), started: held()}, session = held();
  const answered = ended(tab, '/api/save', 1);
  await pressed(tab, 'save');
  await write.started.promise;
  backend.signOutHold = held();
  await pressed(peer, 'sign-out');
  await until(tab, 'login-changed', 'save-failure');
  write.release();
  await answered;
  await peer.route('**/auth/session', async route => { await session.promise; await route.continue().catch(() => {}); });
  const asking = peer.waitForRequest('**/auth/session', {timeout: patience});
  backend.signOutHold.release();
  await asking;
  await tab.evaluate(name => new BroadcastChannel(name).postMessage({tab: 'other', changed: true}), CHANNEL);
  session.release();
  await until(tab, 'anonymous', 'greeting');
  assert.deepEqual(await Promise.all(['saved', 'save-failure', 'receipt'].map(id => text(tab, id))),
    ['', 'login-changed', ''], 'applied a late answer');
}

// Without Web Locks a tab cannot place its session read after another tab's account POST: it
// reports that and asks nothing.
async function lockless(context, violations) {
  const tab = await openTab(context, violations, '/', page => page.addInitScript(() => {
    Object.defineProperty(Navigator.prototype, 'locks', {get: () => undefined});
  }));
  await until(tab, 'error');
  assert.match(await text(tab, 'error'), /Web Locks/);
  assert.deepEqual(backend.asked.filter(call => api(call) || call.path.startsWith('/auth/')), []);
}

const generationCases = {redirectDuringCheck, lateCheck, staleSession, repeatLogin, staleSignOut,
  signedOut, conflict, cachedAnswer, missingAnswer, missingSession, plainRedirect, plainSignOut, confined,
  arriving, restored, lockless, fencedWrite};

test('login comparison precedes the handler and preserves application conflicts', async () => {
  const user = login('first');
  let calls = 0;
  const conflict = () => { calls++; return new Response('conflict', {status: 409}); };
  for (const claim of [null, 'none', 'invalid', login('first').generation, user.generation]) {
    const headers = claim ? {'Exact-Login': claim} : {};
    const result = await withLogin(new Request('https://app.example', {headers}), user, conflict);
    const accepted = claim === user.generation;
    assert.equal(result.status, 409);
    assert.equal(result.headers.get('Exact-Login'), accepted ? claim : 'changed');
    assert.equal(await result.text(), accepted ? 'conflict' : '');
    assert.equal(calls, Number(accepted));
  }
});

const routedCases = new Set([changing, routed, ...Object.values(generationCases)]);
routedCases.delete(plainRedirect);
routedCases.delete(plainSignOut);
const cases = {
  ...generationCases,
  'blocks writes and fresh tabs throughout a routed login change': changing,
  'shares one cookie session across routes and retires private replies': routed,
  'keeps the session in an HttpOnly cookie and each account in its own partition': scenario(false),
  'fences a tab at once when another switches account through the redirect flow': switching,
  'asks no account-scoped source between a sign-out and the session confirming it': leaving,
  'keeps a newer session answer over a delayed one on a page with no reader': delayed,
  'fences pages that only read the account or only sign out, keyed by the configured issuer': variants,
  'continues a sign-in only on the page origin or the configured issuer': continuing,
  'reports a partition that cannot open as storage unavailable': unavailable,
};

for (const engine of Object.keys(engines)) {
  for (const [name, body] of Object.entries(cases)) {
    for (const development of routedCases.has(body) || body === plainRedirect || body === plainSignOut ? [false, true] : [false]) {
      test(`${engine} ${development ? 'development ' : ''}${name}`,
        () => withBrowser(engine, html => html, [], 10000, body, development), 90000);
    }
  }
  test(`${engine} development keeps the session in an HttpOnly cookie and each account in its own partition`,
    () => withBrowser(engine, html => html, [], 10000, scenario(true)), 90000);

  // The publication host serves only the bytes the publisher's envelope records, and a script
  // changed in flight under the policy of the recorded document never runs.
  test(`${engine} refuses a tampered script against the publisher's record`, async () => {
    backend.reset();
    const document = join(published.out, 'index.html'), recorded = readFileSync(document);
    const envelope = JSON.parse(readFileSync(published.out + '.json', 'utf8'));
    const revision = envelope.artifacts.find(a => a.path.endsWith('/index.html')).revision;
    assert.equal(createHash('sha256').update(recorded).digest('hex'), revision);
    const tampered = mutate(recorded.toString('utf8'), 'const accountApp=', 'const accountApp=0||');
    try {
      writeFileSync(document, tampered);
      assert.throws(() => staticPublication(published.out), /Publication file has changed: index\.html/);
    } finally {
      writeFileSync(document, recorded);
    }
    const policy = policyOf(await served(published.out));
    const browser = await suiteBrowser(engine, engines[engine]);
    try {
      const context = await browser.newContext();
      const tab = await context.newPage();
      const violations = [];
      await tab.exposeFunction('reportViolation', v => violations.push(v));
      await tab.addInitScript(() => document.addEventListener('securitypolicyviolation',
        e => window.reportViolation(e.violatedDirective)));
      await tab.route(server.url.href, route => route.fulfill({
        body: tampered, headers: {'content-type': 'text/html; charset=utf-8', 'content-security-policy': policy},
      }));
      await tab.goto(server.url.href);
      await Bun.sleep(500);
      assert.notEqual(await tab.getByTestId('state').textContent(), 'signed-out');
      assert.ok(violations.some(v => v.startsWith('script-src')), violations.join('\n'));
      assert.deepEqual(backend.askedSince(0, '/auth/session'), []);
    } finally {
      await browser.close();
    }
  }, 30000);

  const edit = (...pairs) => html => {
    for (let i = 0; i < pairs.length; i += 2) html = mutate(html, pairs[i], pairs[i + 1]);
    return html;
  };
  const bypass = ['skip comparison'];
  const generationSeeds = [
    [redirectDuringCheck, edit(), bypass, /applied stale work/],
    [plainRedirect, edit(), bypass, /applied stale work/],
    [lateCheck, edit(), bypass, /applied stale work/],
    [lateCheck, edit('if(gen===accountGen&&!options.signal.aborted){', 'if(false){'), [], /Timeout/],
    [redirectDuringCheck, edit('active:[],waiting:[],due:Infinity,next:Infinity,', 'active:[],'), [], /replayed write/],
    [repeatLogin, edit(), bypass, /stale action/],
    [staleSignOut, edit(), bypass, /stale action/],
    [plainSignOut, edit(), bypass, /stale action/],
    [signedOut, edit(), bypass, /signed-out read reached the handler/],
    [staleSession, edit('if(login===accountRejected)throw', 'if(false)throw'), [], /retried rejected login/],
    [cachedAnswer, edit('else if(value!==request.login)', 'else if(false)'), [], /cached answer escaped/],
    [missingAnswer, edit('else if(value!==request.login)', 'else if(value&&value!==request.login)'), [], /cached answer escaped/],
    [conflict, edit('else if(value!==request.login)', 'else if(response.status===409||value!==request.login)'), [], /Timeout/],
    [confined, edit('subject:seen.subject,sure:true', 'subject:seen.subject,leak:accountLogin,sure:true'), [], /generation escaped/],
    [confined, edit('const send=()=>fetch(url.href,options);',
      "const send=()=>fetch(url.href+'?leak='+accountLogin,options);"), [], /generation escaped/],
    [missingSession, edit('if(!value||!', 'if(!', 'request.login=value;', "request.login=value||'a'.repeat(22);"),
      [], /sent before Exact-Login/],
    [confined, edit('accountLogin=login;', 'accountLogin=login;localStorage.setItem("leak",login);'), [], /generation escaped/],
    [arriving, edit('if(!accountHold&&data.subject===accountSubject){accountVerify=true;return accountAsk();}', ''), [], /Timeout|cleared the draft/],
    [arriving, edit('accountVerify=true;return accountAsk();', 'return;'), [], /Timeout/],
    [arriving, edit('if(moved&&!accountHold){accountFence();accountTell=!accountVerify;}', ''), [], /Timeout/],
    [arriving, edit('if(!accountHold&&data.subject===accountSubject){', 'if(!accountHold){'), [], /Timeout/],
    [fencedWrite, edit("if(entry.status==='Pending'&&!wanted.includes(entry))",
      "if(entry.status==='Pending'&&!wanted.includes(entry)&&entry.mutation===undefined)"), [], /applied a late answer/],
    [fencedWrite, edit('if(accountTell!==true)accountTell=false;', 'accountTell=false;'), [], /Timeout/],
    [lockless, edit('(locks?locks.request(', '(true?locks.request('), [], /Timeout/],
    [restored, edit(), bypass, /stale visit read/],
    [restored, edit('else accountFenceTurn();', ''), [], /cached a private answer/],
    [restored, edit('if(e.persisted){accountPaused=false;accountAsk();}', ''), [], /Timeout/],
  ];
  for (const [i, [body, page, weakened, named]] of generationSeeds.entries()) {
    for (const dev of [false, true]) {
      test(`${engine} detects ${body.name} without guard ${i + 1} in ${dev ? 'development' : 'release'}`, async () => {
        await assert.rejects(withBrowser(engine, page, weakened, 3000, body, dev), error => named.test(error.message));
      }, 30000);
    }
  }

  // Each seed weakens one behaviour, and the case that passes on the real page refuses it at
  // the step that checks that behaviour: the case, the seed's page edit, the backend seeds it
  // adds, and what the refusal names.
  const seeds = {
    'routed reads before confirmation': [routed, edit('accountHold=true,accountPart', 'accountHold=false,accountPart'),
      [], /read before confirmation/],
    'routed history preserves a private answer': [routed, edit('else accountFenceTurn();', ''),
      [], /cached a private answer/],
    'routed sign-in keeps prior answers': [changing, edit('    accountFence();\n    request.change=true;', '    request.change=true;'), [], /prior answer at cookie change/],
    'routed sign-in commits its buffered draft': [changing, edit('if(!accountLeaving(true))', ''),
      [], /prior draft at cookie change/],
    'routed sign-in keeps a private draft': [changing, edit('restore(initial);', ''),
      [], /prior draft at cookie change/],
    'routed sign-in reuses a cached visit': [changing, edit('bindingVersions=bindingVersions.map(v=>v+1);', 'void 0;'),
      [], /prior visit draft at cookie change/],
    'routed sign-in accepts a stale confirmation': [changing, edit('if(accountWait!==null', 'if(false'),
      [], /stale confirmation reopened the old login/],
    // (a) A token a script can read: the backend drops HttpOnly, or the page keeps a token.
    'script-readable cookie': [scenario(false), edit(), ['script-cookie'], /exact_session=/],
    'token in page storage': [scenario(false), edit('function accountSeen(raw,login){',
      "function accountSeen(raw,login){if(raw&&raw.subject)localStorage.setItem('exact.token',raw.subject);"), [], /local: 1/],
    // (b) Every account in the first account's directory, or the page origin for the issuer.
    'shared partition': [scenario(false), edit("encode(accountApp+'\\n'+key)",
      "encode(accountApp+'\\n'+JSON.stringify([accountIssuer,'alice']))"), [], /Timeout/],
    'partition keyed by the page origin': [variants, edit('JSON.stringify([accountIssuer,subject])',
      'JSON.stringify([location.origin,subject])'), [], /Timeout/],
    // (c) No cross-tab fence; a write or read that completes after the login changed; a write
    // that names its file before it commits; answers kept across a switch.
    'no cross-tab fence': [scenario(false), edit('accountChannel.onmessage=e=>accountHeard(e.data);', ''), [], /Timeout/],
    'unfenced write': [scenario(false), edit('try{await out.write(text);accountStill(gen);await out.close();}',
      'try{await out.write(text);await out.close();}', 'await put(file);\n      accountStill(gen);', 'await put(file);',
      '\n      }\n      accountStill(gen);\n    }catch', '\n      }\n    }catch'), [], /none/],
    'unchecked once in place': [leaving, edit('\n      }\n      accountStill(gen);\n    }catch', '\n      }\n    }catch'), [], /move|close/],
    'empty file left by a refused write': [leaving, edit('placed=prior===null;',
      'placed=false;'), [], /note-5/],
    'unfenced read': [switching, edit('accountStill(gen);\n    return text;', 'return text;'), [], /read|Alice: groceries/],
    'refused write keeps its name': [leaving, edit('const file=await part.dir.getFileHandle(stage,{create:true});',
      'await part.dir.getFileHandle(name,{create:true});const file=await part.dir.getFileHandle(stage,{create:true});'), [], /note-3/],
    'kept answers across a switch': [changing, edit('value:accountBlank[i]', 'value:resources[i].value'),
      [], /prior answer at cookie change/],
    // (d) A returning redirect sign-in told to no tab; a heard switch that waits on the session.
    'redirect unannounced': [changing, edit('if(accountTell)accountChannel.postMessage', 'if(accountTell===true)accountChannel.postMessage'),
      [], /Timeout/],
    'heard switch unfenced': [changing, edit('    accountFenceTurn();\n    accountRelease();', '    accountRelease();'), [], /prior answer at cookie change/],
    'sources asked during a sign-out': [leaving, edit('request.change=true;',
      'request.change=true;if(request.url.endsWith("/sign-out")){accountHold=false;accountLogin=request.login;for(const i of accountScoped)forced.add(i);}'), [], /greeting|alice|api/],
    'one reader fenced': [variants, edit("for(const i of accountRows){",
      "for(const i of raw.state==='signed-out'?accountRows.slice(0,1):accountRows){"), [], /alice/],
    'sign-out unannounced': [variants, edit("accountChannel.postMessage({tab:accountTab,subject:'',sure:false});",
      ''), [], /Timeout/],
    'heard during a sign-out': [leaving, edit('||accountLeaving()||accountPaused', '||accountPaused'),
      [], /\/api\/|\/auth\/session|sign-out dropped/],
    'sends during a sign-out': [leaving, edit("if(accountHold)throw Error('login changed');", "if(accountHold&&request.method!=='POST')throw Error('login changed');"), [], /\/api\/ping/],
    'obsolete session answer': [delayed, edit('if(request.ask!==accountAsked)return;', ''), [], /account-/],
    // One channel for every configuration on the origin.
    'one channel across issuers': [variants, edit("new BroadcastChannel('exact-auth:'+accountApp+':'+accountIssuer)",
      "new BroadcastChannel('exact-auth:'+accountApp)"), [], /alice|signed out/],
    // (f) An account answer applied before its record is checked.
    'unchecked account answer': [switching, edit('    accountValid(raw);', ''), [], /Timeout|bob/],
    'continuation from any send': [continuing, edit('if(request.change){\n    if(entry.source===accountSignIn&&!answer.failure',
      'if(true){\n    if(!answer.failure'), [], /continued an ordinary send/],
    'continuation to any origin': [continuing, edit('(next.origin===location.origin||next.origin===issuer.origin)', '(true)'), [], /evil/],
    'continuation at any scheme': [continuing, edit("const web=next.protocol==='https:'||", 'const web=true||'), [], /blob/],
    // (h) A partition that cannot open, reported as a sign-out.
    'storage failure as sign-out': [unavailable, edit("}catch(error){throw Error('account storage is unavailable: '",
      "}catch(error){return null;throw Error('account storage is unavailable: '"), [], /signed out/],
  };
  for (const [name, [body, page, weakened, named]] of Object.entries(seeds)) {
    for (const dev of routedCases.has(body) ? [false, true] : [false]) {
      test(`${engine} ${dev ? 'development ' : ''}refuses the seed: ${name}`, async () => {
        await assert.rejects(withBrowser(engine, page, weakened, 5000, body, dev), error => named.test(error.message));
      }, 90000);
    }
  }
}
