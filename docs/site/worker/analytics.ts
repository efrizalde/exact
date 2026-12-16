// Cookieless analytics. assets/analytics.js posts each event to EVENT_PATH, and the worker forwards it to GA4
// through the Measurement Protocol (https://developers.google.com/analytics/devguides/collection/protocols/ga4).
// The browser stores and reads nothing, and loads nothing from Google. The worker names the visitor by a
// digest of the day, the IP address and the User-Agent, keyed by the API secret, so a visitor counts once
// a day and cannot be followed across days. Google receives the digest and a coarse location, not the address.

export const EVENT_PATH = '/_event';
const MEASUREMENT_ID = 'G-L6GVXZ5W6J';
const COLLECT = `https://www.google-analytics.com/mp/collect?measurement_id=${MEASUREMENT_ID}&api_secret=`;
const MAX_BODY = 4096;
// The parameters each event may carry; every event also carries page_location and page_title.
const EVENTS: Record<string, readonly string[]> = {
  page_view: ['page_referrer'],
  page_vote_up: ['event_category', 'value'],
  page_vote_down: ['event_category', 'value'],
  home_click: ['section', 'link_text', 'link_url'],
  home_section_view: ['section'],
  webmcp_tool_call: ['webmcp_tool_name', 'webmcp_outcome', 'webmcp_tool_page'],
};
// GA4's limits on a parameter's length; any other value is cut at 100 characters.
const LENGTHS: Record<string, number> = { page_location: 1000, page_referrer: 420, page_title: 300 };
// Clients that run the script but are not readers.
const AUTOMATED = /bot|crawl|spider|headless|lighthouse|pagespeed/i;

export type AnalyticsEnv = { GA4_API_SECRET?: string };
type Wait = { waitUntil(promise: Promise<unknown>): void };
type Location = { country?: string; regionCode?: string; city?: string };

const noContent = () => new Response(null, { status: 204, headers: { 'Cache-Control': 'no-store' } });

// A URL without its query and fragment: a referrer's query can carry what the visitor typed elsewhere.
function bare(value: string): string | undefined {
  try {
    const url = new URL(value);
    return url.protocol === 'https:' || url.protocol === 'http:' ? url.origin + url.pathname : undefined;
  } catch { return undefined; }
}

export async function visitor(secret: string, day: string, address: string, agent: string): Promise<string> {
  const key = await crypto.subtle.importKey('raw', new TextEncoder().encode(secret), { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
  const digest = new DataView(await crypto.subtle.sign('HMAC', key, new TextEncoder().encode(`${day}\n${address}\n${agent}`)));
  return `${digest.getUint32(0)}.${digest.getUint32(4)}`;
}

// The Measurement Protocol body for one posted event, or null for one this site does not send.
export async function measurement(request: Request, body: string, host: string, secret: string, now = new Date()) {
  let posted: { name?: unknown; session?: unknown; params?: Record<string, unknown> };
  try { posted = JSON.parse(body); } catch { return null; }
  const allowed = typeof posted?.name === 'string' && Object.hasOwn(EVENTS, posted.name) ? EVENTS[posted.name] : null;
  const session = posted?.session;
  if (!allowed || !Number.isSafeInteger(session) || (session as number) < 1) return null;
  const params: Record<string, string | number> = { session_id: session as number, engagement_time_msec: 1 };
  for (const name of ['page_location', 'page_title', ...allowed]) {
    const raw = posted.params?.[name];
    if (typeof raw !== 'string' || !raw) continue;
    const value = name === 'page_referrer' ? bare(raw) : raw;
    if (value) params[name] = value.slice(0, LENGTHS[name] ?? 100);
  }
  let page: string | undefined;
  try { page = new URL(String(params.page_location)).host; } catch { return null; }
  if (page !== host) return null;
  const cf = ((request as { cf?: Location }).cf ?? {}) as Location;
  const address = request.headers.get('CF-Connecting-IP') ?? '';
  const agent = request.headers.get('User-Agent') ?? '';
  return {
    client_id: await visitor(secret, now.toISOString().slice(0, 10), address, agent),
    user_location: {
      country_id: cf.country,
      region_id: cf.country && cf.regionCode ? `${cf.country}-${cf.regionCode}` : undefined,
      city: cf.city,
    },
    events: [{ name: posted.name as string, params }],
  };
}

// Answers a posted event at once, and forwards it after the answer from the site's own host only.
export async function collect(request: Request, env: AnalyticsEnv, url: URL, host: string, wait?: Wait): Promise<Response> {
  if (request.method !== 'POST') return new Response(null, { status: 405, headers: { Allow: 'POST' } });
  const secret = env.GA4_API_SECRET;
  const agent = request.headers.get('User-Agent') ?? '';
  if (!secret || url.host !== host || !agent || AUTOMATED.test(agent)) return noContent();
  const body = await request.text();
  if (body.length > MAX_BODY) return noContent();
  const payload = await measurement(request, body, host, secret);
  if (payload) {
    const sent = fetch(COLLECT + encodeURIComponent(secret), { method: 'POST', body: JSON.stringify(payload) }).catch(() => {});
    if (wait) wait.waitUntil(sent); else await sent;
  }
  return noContent();
}
