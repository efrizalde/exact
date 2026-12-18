import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';

const args = process.argv.slice(2);
const record = args.length === 1 && args[0] === '--record';
if (args.length && !record) throw Error('Pass --record to update the turn start-up fixtures');
const source = readFileSync(new URL('../turn/app.contract', import.meta.url), 'utf8');
const sizes = [8, 64];

function replaceOnce(text, anchor, replacement) {
  if (text.split(anchor).length !== 2) throw Error(`turn fixture requires exactly one ${anchor.trim()}`);
  return text.replace(anchor, replacement);
}

for (const size of sizes) {
  const dir = new URL(`./${size}/`, import.meta.url);
  const rows = Array.from({ length: size }, (_, i) => [
    '              column:',
    `                button press=increment testId="activation-${i}":`,
    '                  text `${count}`',
  ].join('\n')).join('\n');

  let fixture = replaceOnce(source, 'list virtualized=true estimated-item-height=40 ', 'list listStyle="none" ');
  fixture = replaceOnce(fixture, 'range(n).map', 'range(count >= 0 ? n : count).map');
  fixture = replaceOnce(fixture, '  action add:\n',
    '  action refuse:\n    count = -1\n  action add:\n');
  fixture = replaceOnce(fixture, '      button press=add',
    '      button press=refuse testId="refuse":\n        text "Refuse"\n      button press=add');
  // Append after the existing branches so both sizes preserve their plan identities.
  const searchEnd = '              text found.join(",") testId="found"\n';
  fixture = replaceOnce(fixture, searchEnd, `${searchEnd}            if e.name == "home":\n${rows}\n`);

  const name = `Turn start-up ${size}`;
  const manifest = { name, app: { id: `dev.exact.web.turn-startup-${size}`, name } };
  if (record) mkdirSync(dir, { recursive: true });
  for (const [name, bytes] of [['app.contract', fixture], ['app.json', JSON.stringify(manifest) + '\n']]) {
    const file = new URL(name, dir);
    if (record) writeFileSync(file, bytes);
    else if (readFileSync(file, 'utf8') !== bytes) throw Error(`${size}/${name} changed. Run the generator with --record.`);
  }
}
