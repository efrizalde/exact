// The UIKit fixture and its expected checkpoints come from the shared control model.
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { sequences } from '../../../../web/tests/controls/model/sequences.mjs';
import { RULE } from '../../../../web/tests/controls/model/session.mjs';
import { outcome } from '../../../../web/tests/controls/model/check.mjs';

const out = process.argv[2];
const native = new Set(['activate', 'focus', 'type', 'blur', 'turn', 'mount', 'remove', 'disable', 'enable', 'compose', 'commit', 'abandon']);
const browser = {
  reset: 'UIKit has no native form reset',
  reload: 'UIKit has no document reload lifecycle',
  return: 'UIKit has no browser history restore',
  restore: 'UIKit has no restored browser markup',
  freeze: 'UIKit has no kept browser document lifecycle',
  thaw: 'UIKit has no kept browser document lifecycle',
  synthetic: 'a dispatched DOM notification is not native input',
  silent: 'no real platform input was specified for the silent mutation',
};
const waiting = {
  cover: 'needs a retained native navigation fixture',
  uncover: 'needs a retained native navigation fixture',
  route: 'needs a native navigation fixture',
  timer: 'needs a native clock fixture',
  reply: 'needs a served resource reply',
  windowblur: 'needs a separate system foreground-loss driver',
  autofill: 'requires a system autofill suggestion',
  fill: 'requires an observed native autofill notification',
  paste: 'the sequence also needs spellcheck, dictation, datalist selection and drop',
  change: 'the simulator API cannot send a standalone user change notification',
};
function classification(q) {
  const kinds = [...new Set(Object.values(q.world.controls).map(c => c.kind ?? 'text'))].filter(k => k !== 'text');
  if (kinds.length) return { status: 'inapplicable', reason: `UIKit refuses ${kinds.join(', ')}` };
  if (q.events.some(([event]) => event === 'activate') && q.events[0][0] !== 'activate') {
    return { status: 'inapplicable', reason: 'the UIKit field mounts with the initial publication' };
  }
  const unavailable = q.events.find(([event]) => browser[event]);
  if (unavailable) return { status: 'inapplicable', reason: browser[unavailable[0]] };
  const marks = q.events.filter(([event]) => event === 'compose');
  const romaji = marks[0]?.[2] === 'k';
  if (marks.some(([, , text, replaces], i) => replaces ||
    (text !== 'か' && !(romaji && i === 0 && text === 'k')))) {
    return { status: 'awaited', reason: 'the installed input methods do not reproduce these marks in the specified order' };
  }
  const undriven = q.events.find(([event]) => !native.has(event));
  if (undriven) return { status: 'awaited', reason: waiting[undriven[0]] ?? `requires real UIKit ${undriven[0]} input` };
  return { status: 'driven', keyboard: marks.length ? (romaji ? 'romaji' : 'kana') : null };
}

const lit = JSON.stringify;
const witness = parts => ['Read', ...parts].join(' | ');
function fixture(q, number) {
  const { slots, controls } = q.world;
  const state = { ...slots, divisor: 0, refused: 0 };
  const actions = [], view = [], probes = Object.keys(slots).map(name => [name, name]);
  const handlers = [];
  for (const [name, c] of Object.entries(controls)) {
    const slot = c.unbound || c.derive || c.literal !== undefined ? null : c.bind ?? name;
    const mounts = c.absent || q.events.some(([e, n]) => ['mount', 'remove'].includes(e) && n === name) ||
      Object.values(c.on ?? {}).some(h => h?.[0] === 'gone');
    const locks = c.disabled || q.events.some(([e, n]) => ['disable', 'enable'].includes(e) && n === name) ||
      Object.values(c.on ?? {}).some(h => h?.[0] === 'lock');
    if (mounts) state[`show_${name}`] = !c.absent;
    if (locks) state[`lock_${name}`] = !!c.disabled;
    const props = [`aria-label="Field ${name}"`, 'width=240', 'height=32'];
    if (c.editable) props.push('readonly=false');
    if (locks) props.push(`disabled=lock_${name}`);
    if (!c.unbound) {
      const value = c.literal !== undefined ? lit(c.literal)
        : c.derive ? '`${' + `${c.derive[1]} > ${c.derive[2]} ? ${c.derive[2]} : ${c.derive[1]}` + '}`' : slot;
      props.push(`value=${value}`);
    }
    for (const [event, h] of Object.entries(c.on ?? {})) {
      const [word, a] = Array.isArray(h) ? h : [h];
      const id = `${name}_${event}`, payload = event === 'input' || event === 'change';
      const target = slot && payload ? [`${slot} = v`] : [];
      const body = {
        accept: target, refuse: [...target, 'refused = 1 / divisor'],
        set: [`${slot} = ${lit(a)}`], store: [`${a} = v`],
        gone: [...target, `show_${name} = false`], keep: [],
      }[word];
      if (!body) throw Error(`${q.id} cannot emit ${word}`);
      if (word !== 'refuse') {
        state[`${id}_n`] = 0;
        body.push(`${id}_n = ${id}_n + 1`);
        probes.push([`${id}_n`, `${id}_n`]);
        if (payload) {
          state[`${id}_v`] = '';
          body.push(`${id}_v = v`);
          probes.push([`${id}_v`, `${id}_v`]);
        }
        handlers.push({ name, event, id, payload });
      }
      actions.push(`  action ${id}${payload ? '(v: string)' : ''}`, ...body.map(line => '    ' + line));
      props.push(`${event}=${id}`);
    }
    if (mounts) view.push(`      if show_${name}`);
    view.push(`      ${mounts ? '  ' : ''}input ${props.join(' ')}`);
  }
  const expected = outcome(q, RULE).steps;
  // Above the controls: the page does not scroll, and a case with many controls is taller than the screen.
  const buttons = [];
  const steps = q.events.map(([kind, target, value], index) => {
    const model = expected[index], values = { ...model.slots };
    for (const { name, event, id, payload } of handlers) {
      const handler = model.ran[`${name}.${event}`];
      values[`${id}_n`] = handler?.n ?? 0;
      if (payload) values[`${id}_v`] = handler?.v ?? '';
    }
    if (['turn', 'mount', 'remove', 'disable', 'enable'].includes(kind)) {
      const id = `step${index}`;
      const body = kind === 'turn'
        ? target === 'refuse' ? ['refused = 1 / divisor'] : Object.entries(target).map(([k, v]) => `${k} = ${lit(v)}`)
        : [`${['mount', 'remove'].includes(kind) ? 'show' : 'lock'}_${target} = ${['mount', 'disable'].includes(kind)}`];
      actions.push(`  action ${id}`, ...body.map(line => '    ' + line));
      buttons.push(`      button press=${id} width=84 height=28`, `        text "Step ${index}"`);
    }
    return { kind, target: typeof target === 'string' ? target : null, value, host: model.host,
      read: witness(probes.map(([label]) => `${label}=${values[label]}`)) };
  });
  view.unshift(...buttons);
  view.unshift(`      text \`${witness(probes.map(([label, id]) => label + '=${' + id + '}'))}\` width=320 height=44`);
  view.unshift('      input aria-label="Blur field" width=240 height=32');
  return {
    id: q.id, controls: Object.keys(controls), steps, keyboard: classification(q).keyboard,
    source: [
      `component Case${number}`, ...Object.entries(state).map(([key, value]) => `  state ${key} = ${lit(value)}`),
      ...actions, '  view', '    column', ...view,
    ].join('\n'),
  };
}

const census = sequences.map(q => ({ id: q.id, ...classification(q) }));
const cases = sequences.filter((_, i) => census[i].status === 'driven').map(fixture);
const root = ['component App', '  state current = 0', '  action advance', '    current = current + 1',
  '  action readers', `    current = ${cases.length}`,
  '  action shortcut(name: string, key: KeyboardEvent)', '    if current == 0 && key.code == "KeyJ" && !key.repeat', '      readers()',
  '  view', '    column keydown=shortcut', '      row', '        button press=advance width=100 height=32', '          text "Next case"',
  '        button press=readers width=140 height=32', '          text "Native readers"'];
for (const [number, q] of cases.entries()) root.push(`      if current == ${number}`, `        Case${number}()`);
root.push(`      if current == ${cases.length}`, '        NativeReaders()');
const readers = readFileSync(new URL('readers.contract', import.meta.url), 'utf8');
writeFileSync(join(out, 'app.contract'), [...root, ...cases.map(q => q.source), readers].join('\n'));
writeFileSync(join(out, 'census.json'), JSON.stringify(census, null, 2));
writeFileSync(join(out, 'cases.swift'),
  'let controlCases = "' + Buffer.from(JSON.stringify(cases.map(({source, ...q}) => q))).toString('base64') + '"\n');
