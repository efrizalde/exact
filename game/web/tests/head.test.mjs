import { readFile } from 'node:fs/promises';
import assert from 'node:assert/strict';
import { test } from 'bun:test';
import { startEarly } from '../build.mjs';
import { placeStart, readHead } from '../head.mjs';
import { patternPlace } from './start.mjs';

const C = '<!doctype html><html lang="en"><meta charset="utf-8">', REST = '<title>t</title><canvas></canvas>';
const POLICY = `<meta http-equiv="Content-Security-Policy" content="script-src 'self'">`;
// Each head, and the text the start follows in it, or the reason it cannot be placed with confidence.
const CASES = {
  'a byte-order mark': [`\uFEFF${C}${REST}`, `\uFEFF${C}`],
  'foreign SVG text': [`${C}<template><svg><![CDATA[x> </template><base href="/x/">]]></svg></template>${REST}`, /foreign content/],
  'foreign MathML text': [`${C}<template><math><![CDATA[x> </template><base href="/x/">]]></math></template>${REST}`, /foreign content/],
  'none of them': [`${C}${REST}`, C],
  'a base after the charset': [`${C}<base href="../">${REST}`, `${C}<base href="../">`],
  'a policy by meta': [`${C}${POLICY}${REST}`, `${C}${POLICY}`],
  'a base and a policy, the last of each': [`${C}${POLICY}<base href="/x/"><meta name="viewport" content="width=1">${POLICY.toLowerCase()}${REST}`, `${C}${POLICY}<base href="/x/"><meta name="viewport" content="width=1">${POLICY.toLowerCase()}`],
  'a policy with spaces around =': [`${C}<meta http-equiv = "Content-Security-Policy" content="script-src 'self'">${REST}`, `script-src 'self'">`],
  'a base in an author\'s string': [`${C}<script type="module">const previewHead = '<base href="/assets/">';</script>${REST}`, C],
  'a base in a comment': [`${C}<!-- <base href="/x/"> -->${REST}`, C],
  'a base in a template': [`${C}<template><base href="/x/"><div></div></template>${REST}`, C],
  'a base and a body in a quoted value': [`${C}<meta name="x" content="<base href='/x/'> <body>"><base href="/y/">${REST}`, '<base href="/y/">'],
  'a base in a style\'s text': [`${C}<style>/* <base href="/x/"> */</style>${REST}`, C],
  'a base in the body': [`<!doctype html><html><head><meta charset="utf-8"></head><body><base href="/y/"></body></html>`, '<meta charset="utf-8">'],
  'a comment that does not end': [`${C}<!-- <base href="/x/">${REST}`, /a comment that does not end/],
  'a script that does not end': [`${C}<script>const head = '<base href="/x/">';${REST}`, /a <script> whose text does not end/],
  'a template that does not end': [`${C}<template><base href="/x/">${REST}`, /a template that does not end/],
  'a head whose end is not found': [`${C}<base href="/x/"><title>t</title>`, /the head's end is not found/],
  'a script that holds a comment and a script': [`${C}<script><!-- <script></script> --></script>${REST}`, /a script whose text holds/],
};
/** The cases a placement gets wrong: where it puts the start, or that it puts one where none is certain. */
const misread = (place = placeStart) => Object.entries(CASES).filter(([, [html, want]]) => {
  const position = place(html);
  if (position.missingCharset) return true;
  const said = [], built = startEarly(html, reason => said.push(reason), () => position);
  if (want instanceof RegExp) return built !== html || said.length !== 1 || !want.test(said[0]);
  const at = html.indexOf(want) + want.length, start = readHead(built).tags.find(tag => tag.name === 'script' && 'data-worker' in tag.attributes);
  // The start is placed where wanted, as an element of the head's own, not inside another element's text.
  return said.length || !built.startsWith('<link rel="modulepreload"', at) || built.slice(0, at) !== html.slice(0, at) || !start;
}).map(([name]) => name);

test('the head is read as HTML reads it, and a head it cannot read gets no early start', () => {
  assert.deepEqual(misread(), []);
  // The seed: a pattern over the head's text, which misreads every input that is not plain tags.
  assert.deepEqual(misread(patternPlace), [ 'foreign SVG text', 'foreign MathML text', 'a policy with spaces around =', 'a base in an author\'s string', 'a base in a comment', 'a base in a template', 'a base and a body in a quoted value', 'a base in a style\'s text',
    'a comment that does not end', 'a script that does not end', 'a template that does not end', 'a head whose end is not found', 'a script that holds a comment and a script']);
});

for (const [name, from, to, failures] of [
  ['BOM', 'html.charCodeAt(0) === 0xfeff ? 1 : 0', '0', ['a byte-order mark']],
  ['foreign content', "if (depth && (tag === 'svg' || tag === 'math'))", 'if (false)', ['foreign SVG text', 'foreign MathML text']],
]) test(`the ${name} mutation is refused through the head table`, async () => {
  const source = await readFile(new URL('../head.mjs', import.meta.url), 'utf8');
  assert(source.includes(from));
  const placeStart = new Function(source.replace(from, to).replaceAll('export function', 'function') + '\nreturn placeStart;')();
  assert.deepEqual(misread(placeStart), failures);
});

test('the head’s UTF-8 declaration survives HTML formatting', () => {
  for (const tag of ['<meta charset="utf-8" />', '<meta charset="UTF-8">', "<META CHARSET = 'utf-8'>", '<meta charset=utf-8>', '<meta charset="\tUTF-8\r\n">']) {
    const prefix = `<!doctype html><head>${tag}`;
    assert(startEarly(prefix + REST).startsWith(prefix + '<link rel="modulepreload"'), tag);
    const governed = prefix + POLICY + '<base href="./">';
    assert(startEarly(governed + REST).startsWith(governed + '<link rel="modulepreload"'), tag);
    const open = prefix + '<!-- unfinished', reasons = [];
    assert.equal(startEarly(open, reason => reasons.push(reason)), open);
    assert.deepEqual(reasons, ['a comment that does not end']);
  }
});

test('only a declaration in the head counts, even when the exact text occurs elsewhere', () => {
  const tag = '<meta charset="utf-8">';
  for (const html of [`<!-- ${tag} -->`, `<script>const text = '${tag}'</script>`, `<template>${tag}</template>`, `<body>${tag}`, '<meta charset="iso-8859-1">']) {
    assert.throws(() => startEarly(html + REST), /no <meta charset="utf-8">/, html);
  }
});

test('the first encoding declaration must identify UTF-8 unambiguously', () => {
  for (const head of [
    '<meta charset="\u00a0utf-8">',
    '<meta charset="utf-8\v">',
    '<meta charset="UTF-8" charset="iso-8859-1">',
    '<meta charset="iso-8859-1"><meta charset="UTF-8" />',
    '<meta http-equiv="Content-Type" content="text/html; charset=windows-1252"><meta charset="UTF-8" />',
  ]) assert.throws(() => startEarly(head + REST), /no <meta charset="utf-8">/, head);
});
