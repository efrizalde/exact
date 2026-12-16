import { existsSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';

export function promptOf(dir: string, source: string, sourceRef = source): { text: string; fromFolder: boolean } {
  const own = join(dir, source);
  const folder = dirname(source);
  const fallback = folder === '.' ? null : join(dir, `${folder}.md`);
  const file = existsSync(own) ? own : fallback && existsSync(fallback) ? fallback : null;
  if (!file) return { text: '', fromFolder: false };
  const text = readFileSync(file, 'utf8').trim().replaceAll('{{SOURCE}}', () => sourceRef);
  return { text: `${text}\n\n`, fromFolder: file === fallback };
}
