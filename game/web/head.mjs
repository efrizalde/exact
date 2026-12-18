// Only the head's own elements govern the early worker. Skip comments and raw text,
// track nested templates and leave the page untouched if placement is uncertain.
const RAW = new Set(['script', 'style', 'title', 'noscript', 'noframes', 'textarea', 'noembed', 'xmp', 'iframe']);
const HEAD = new Set(['html', 'head', 'base', 'basefont', 'bgsound', 'link', 'meta', 'title', 'noscript', 'noframes', 'style', 'script', 'template']);
const SPACE = /[\t\n\f\r ]/, ENDS_NAME = /[\t\n\f\r />]/;

/** The head's own start tags, each `{ name, attributes, end }` with `end` the index after its `>`, and the index where the
 * head ends. On uncertainty, keep the tags read so far and give the reason in `unsure`. */
export function readHead(html) {
  const tags = [];
  let i = html.charCodeAt(0) === 0xfeff ? 1 : 0, depth = 0;
  const unsure = reason => ({ tags, unsure: reason });
  const name = () => { const from = i; while (i < html.length && !ENDS_NAME.test(html[i])) i++; return html.slice(from, i).toLowerCase(); };
  // The first attribute wins. A repeated charset is ambiguous because a browser's
  // encoding scan can use a different occurrence from its HTML tokenizer.
  const attributes = () => {
    const read = {};
    for (;;) {
      while (i < html.length && (SPACE.test(html[i]) || html[i] === '/')) i++;
      if (i >= html.length) return null;
      if (html[i] === '>') return (i++, read);
      const from = i++;
      while (i < html.length && !/[\t\n\f\r />=]/.test(html[i])) i++;
      const key = html.slice(from, i).toLowerCase();
      while (i < html.length && SPACE.test(html[i])) i++;
      let value = '';
      if (html[i] === '=') {
        i++;
        while (i < html.length && SPACE.test(html[i])) i++;
        if (html[i] === '"' || html[i] === "'") {
          const close = html.indexOf(html[i], i + 1);
          if (close < 0) return null;
          value = html.slice(i + 1, close); i = close + 1;
        } else { const from = i; while (i < html.length && !/[\t\n\f\r >]/.test(html[i])) i++; value = html.slice(from, i); }
      }
      if (!(key in read)) read[key] = value;
      else if (key === 'charset') read[key] = null;
    }
  };
  while (i < html.length) {
    const lt = html.indexOf('<', i), text = html.slice(i, lt < 0 ? html.length : lt);
    // Text other than whitespace in the head ends it, as any element the head does not hold does.
    if (!depth && /[^\t\n\f\r ]/.test(text)) return { tags, end: i + text.search(/[^\t\n\f\r ]/) };
    if (lt < 0) break;
    i = lt;
    const next = html[i + 1] ?? '';
    if (html.startsWith('<!--', i)) {
      if (html.startsWith('<!-->', i) || html.startsWith('<!--->', i)) return unsure('a comment closed as it opens');
      const close = html.indexOf('-->', i + 4);
      if (close < 0) return unsure('a comment that does not end');
      if (html.slice(i + 4, close + 3).includes('--!>')) return unsure('a comment closed by "--!>"');
      i = close + 3;
    } else if (next === '!' || next === '?') {
      const close = html.indexOf('>', i);
      if (close < 0) return unsure('a declaration that does not end');
      i = close + 1;
    } else if (next === '/') {
      i += 2;
      if (!/[A-Za-z]/.test(html[i] ?? '')) return unsure('an end tag without a name');
      const tag = name();
      if (!attributes()) return unsure(`an end tag </${tag}> that does not end`);
      if (!depth && ['head', 'body', 'html', 'br'].includes(tag)) return { tags, end: lt };
      if (tag === 'template' && depth) depth--;
    } else if (/[A-Za-z]/.test(next)) {
      i++;
      const tag = name(), read = attributes();
      if (!read) return unsure(`a tag <${tag}> that does not end`);
      if (depth && (tag === 'svg' || tag === 'math')) return unsure('foreign content in a template');
      if (!depth && !HEAD.has(tag)) return { tags, end: lt };
      if (!depth) tags.push({ name: tag, attributes: read, end: i });
      if (tag === 'template') depth++;
      if (RAW.has(tag)) {
        const close = new RegExp(`</${tag}[\\t\\n\\f\\r />]`, 'ig');
        close.lastIndex = i;
        const found = close.exec(html);
        if (!found) return unsure(`a <${tag}> whose text does not end`);
        // A script's text that holds a comment's opening can hold its end tag too, which the reader does not model.
        if (tag === 'script' && /<!--[^]*<script[\t\n\f\r />]/i.test(html.slice(i, found.index))) return unsure('a script whose text holds "<!--" and "<script"');
        i = found.index;
      }
    } else if (!depth) return { tags, end: lt };
    else i++;
  }
  return unsure(depth ? 'a template that does not end' : 'the head\'s end is not found');
}

/** Place the worker after the charset, last base and last policy so the page's URL and policy apply. */
export function placeStart(html) {
  const { tags, unsure } = readHead(html);
  const meta = tags.filter(tag => tag.name === 'meta');
  const equiv = tag => tag.attributes['http-equiv']?.trim().toLowerCase();
  const charset = meta.find(tag => 'charset' in tag.attributes || equiv(tag) === 'content-type');
  if (!/^[\t\n\f\r ]*utf-8[\t\n\f\r ]*$/i.test(charset?.attributes.charset)) return { missingCharset: true };
  if (unsure) return { unsure };
  if (meta.some(tag => tag.attributes.charset?.includes('&') || equiv(tag)?.includes('&'))) return { unsure: 'a meta whose value holds a character reference' };
  const governs = tags.filter(tag => tag.name === 'base' || tag.name === 'meta' && equiv(tag) === 'content-security-policy');
  return { at: Math.max(charset.end, ...governs.map(tag => tag.end)) };
}
