import { existsSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

type Run = { id: string; text: string; code: boolean; strong: boolean; em: boolean; href: string };
type Token = { id: string; text: string; color: string };
type Line = { id: string; mark: string; tokens: Token[] };
type TreeRow = { id: string; depth: number; name: string; folder: boolean };
type CardItem = { id: string; title: string; description: string; href: string };
type TableCell = { id: string; runs: Run[] };
type TableRow = { id: string; header: boolean; cells: TableCell[] };
export type Block = {
  id: string;
  kind: string;
  depth: number;
  text: string;
  lang: string;
  title: string;
  href: string;
  width: number;
  height: number;
  group: string;
  runs: Run[];
  lines: Line[];
  rows: TableRow[];
  tree: TreeRow[];
  links: CardItem[];
};

const ICONS_DIR = resolve(import.meta.dir, '../assets/icons');
const ICON_FILES: Record<string, string> = {
  link: 'link-01.svg',
  copy: 'copy-03.svg',
  terminal: 'terminal.svg',
  magicwand: 'magic-wand-01.svg',
  chevronleft: 'chevron-left.svg',
  folder: 'folder.svg',
  file: 'file-04.svg',
  alert: 'alert-triangle.svg',
  stars: 'stars-02.svg',
  info: 'info-circle.svg',
  arrowright: 'arrow-right.svg',
};

const iconCache = new Map<string, string>();
function iconSvg(name: string, style: string): string {
  let raw = iconCache.get(name);
  if (raw === undefined) {
    const file = join(ICONS_DIR, ICON_FILES[name]);
    raw = existsSync(file)
      ? readFileSync(file, 'utf8')
          .replace(/<\?xml[^>]*\?>\s*/g, '')
          .replace(/\s+/g, ' ')
          .trim()
      : '';
    iconCache.set(name, raw);
  }
  return raw ? raw.replace('<svg ', `<svg aria-hidden="true" style="display:block;flex-shrink:0;${style}" `) : '';
}

const esc = (s: string) =>
  String(s)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');

function renderRuns(runs: Run[], weight: number): string {
  return runs
    .map(r => {
      const content = esc(r.text);
      if (r.code) {
        if (r.href) return `<a href="${esc(r.href)}" class="ex-ic ex-icl">${content}</a>`;
        return `<code class="ex-ic">${content}</code>`;
      }
      const cls: string[] = [];
      if (r.strong && weight < 600) cls.push('ex-b');
      if (r.em) cls.push('ex-em');
      if (r.href) {
        const attr = cls.length ? ` class="ex-a ${cls.join(' ')}"` : ' class="ex-a"';
        return `<a href="${esc(r.href)}"${attr}>${content}</a>`;
      }
      if (!cls.length) return content;
      return `<span class="${cls.join(' ')}">${content}</span>`;
    })
    .join('');
}

function renderLines(lines: Line[]): string {
  const rows = lines
    .map(l => {
      const cls = l.mark === 'add' ? 'ex-cl ex-cl-add' : l.mark === 'del' ? 'ex-cl ex-cl-del' : 'ex-cl';
      const tid = l.mark ? ` data-testid="diff-${esc(l.mark)}"` : '';
      const spans = l.tokens
        .map(t => (t.color ? `<span style="color:${esc(t.color)}">${esc(t.text)}</span>` : esc(t.text)))
        .join('');
      return `<div class="${cls}"${tid}>${spans || '\u200b'}</div>`;
    })
    .join('');
  return `<div class="ex-cb-lines">${rows}</div>`;
}

function copyButton(): string {
  return `<button type="button" class="ex-copy" aria-label="Copy" title="Copy" data-testid="copy">${iconSvg('copy', 'width:0.95rem;height:0.95rem;color:currentColor;')}</button>`;
}

function renderPermalink(pagePath: string, slug: string): string {
  return `<a href="${esc(pagePath)}#${esc(slug)}" aria-label="Link to this section" class="ex-anchor">${iconSvg('link', 'width:0.84em;height:0.84em;color:var(--color-icon-default);')}</a>`;
}

function renderBlock(block: Block, pagePath: string): string {
  const indent = block.depth > 0 ? ` style="margin-left:${block.depth * 24}px"` : '';
  switch (block.kind) {
    case 'heading': {
      const slug = esc(block.href);
      const inner = renderRuns(block.runs, 600);
      if (block.depth === 2) {
        return `<div class="ex-h2-row"><h2 id="${slug}" tabindex="-1" data-testid="h-${slug}" class="ex-h2">${inner}</h2>${renderPermalink(pagePath, block.href)}</div>`;
      }
      if (block.depth === 3) {
        return `<div class="ex-h3-row"><h3 id="${slug}" data-testid="h-${slug}" class="ex-h3">${inner}</h3>${renderPermalink(pagePath, block.href)}</div>`;
      }
      return `<div class="ex-h4-row"><h4 id="${slug}" data-testid="h-${slug}" class="ex-h4">${inner}</h4>${renderPermalink(pagePath, block.href)}</div>`;
    }
    case 'paragraph':
      return `<p class="ex-p"${indent}>${renderRuns(block.runs, 400)}</p>`;
    case 'item':
      return `<div class="ex-item"${indent}><span class="ex-item-bullet" data-markdown-ignore="true" aria-hidden="true">${esc(block.text)}</span><span class="ex-item-body">${renderRuns(block.runs, 400)}</span></div>`;
    case 'code': {
      if (block.lang === 'prompt') {
        return `<div class="ex-prompt-wrap"><div class="ex-prompt" data-testid="agent-prompt"><div class="ex-prompt-head"><div class="ex-prompt-info"><div class="ex-prompt-icon">${iconSvg('magicwand', 'width:1.05rem;height:1.05rem;color:var(--color-icon-default);')}</div><div class="ex-prompt-meta" data-markdown-ignore="true"><div class="ex-prompt-title">${esc(block.title)}</div><div class="ex-prompt-sub">Paste this prompt into your coding agent.</div></div></div><button type="button" class="ex-prompt-copy" data-testid="agent-prompt-copy">${iconSvg('copy', 'width:0.95rem;height:0.95rem;color:var(--color-icon-default);')}<span>Copy prompt</span></button></div><div class="ex-prompt-foot"><button type="button" aria-expanded="false" class="ex-prompt-toggle" data-site-action="prompt-toggle" data-testid="agent-prompt-toggle">${iconSvg('chevronleft', 'width:0.9rem;height:0.9rem;color:var(--color-icon-tertiary);transition:rotate 200ms ease;rotate:270deg;')}<span>Show prompt</span></button><div class="ex-prompt-text" style="display:none" data-testid="agent-prompt-text">${esc(block.text)}</div></div></div></div>`;
      }
      const label = esc(block.title || block.lang || 'text');
      return `<div class="ex-cb-wrap"${indent}><div class="ex-frame" data-testid="code-block"><div class="ex-bar"><span class="ex-bar-label" data-testid="code-title">${label}</span>${copyButton()}</div><div class="ex-body" data-testid="code-body">${renderLines(block.lines)}</div></div></div>`;
    }
    case 'terminal': {
      const label = esc(block.title || 'Terminal');
      return `<div class="ex-cb-wrap"${indent}><div class="ex-frame ex-terminal" data-testid="terminal"><div class="ex-bar ex-bar-term"><div class="ex-term-title">${iconSvg('terminal', 'width:14px;height:14px;color:var(--color-icon-default);')}<span class="ex-bar-label">${label}</span></div>${copyButton()}</div><div class="ex-body" data-testid="code-body">${renderLines(block.lines)}</div></div></div>`;
    }
    case 'collapsible': {
      const body =
        block.lang === 'prerequisites'
          ? `<span class="ex-disc-title">Prerequisites</span><span class="ex-disc-pill">${esc(block.text)}</span>`
          : `<span class="ex-disc-title">${esc(block.text)}</span>`;
      return `<button type="button" aria-expanded="false" class="ex-disc" data-testid="collapsible-${esc(block.href)}">${iconSvg('chevronleft', 'width:1rem;height:1rem;color:var(--color-icon-default);transition:rotate 200ms ease;rotate:180deg;')}${body}</button>`;
    }
    case 'step':
      return `<div class="ex-step"${indent} data-testid="step-${esc(block.text)}"><span class="ex-step-num">${esc(block.text)}</span><div class="ex-step-body">${renderRuns(block.runs, 600)}</div></div>`;
    case 'prerequisite':
      return `<div class="ex-prereq"><span class="ex-prereq-num">${esc(block.text)}.</span><div class="ex-p ex-prereq-body">${renderRuns(block.runs, 400)}</div></div>`;
    case 'filetree': {
      const rows = block.tree
        .map(r => {
          const icon = r.folder
            ? iconSvg('folder', 'width:1rem;height:1rem;color:var(--color-icon-default);')
            : iconSvg('file', 'width:1rem;height:1rem;color:var(--color-icon-tertiary);');
          const cls = r.folder ? 'ex-ft-name ex-ft-dir' : 'ex-ft-name';
          return `<div class="ex-ft-row" style="padding-left:${r.depth * 18}px">${icon}<span class="${cls}">${esc(r.folder ? `${r.name}/` : r.name)}</span></div>`;
        })
        .join('');
      return `<div class="ex-ft" data-testid="filetree">${rows}</div>`;
    }
    case 'callout': {
      const tone = block.lang === 'warning' || block.lang === 'caution' ? 'warn' : block.lang === 'tip' ? 'tip' : 'info';
      const iconName = tone === 'warn' ? 'alert' : tone === 'tip' ? 'stars' : 'info';
      const iconColor = tone === 'warn' ? 'var(--color-icon-warning)' : tone === 'tip' ? 'var(--color-text-success)' : 'var(--color-icon-info)';
      return `<div class="ex-callout ex-callout-${tone}"${indent} data-testid="callout-${esc(block.lang)}">${iconSvg(iconName, `width:1.15rem;height:1.15rem;margin-top:4px;color:${iconColor};`)}<div class="ex-p ex-callout-body">${renderRuns(block.runs, 400)}</div></div>`;
    }
    case 'quote':
      return `<blockquote class="ex-quote">${renderRuns(block.runs, 400)}</blockquote>`;
    case 'table': {
      const rows = block.rows
        .map((r, i) => {
          const last = i === block.rows.length - 1;
          const cells = r.cells
            .map((c, j) =>
              r.header
                ? `<th scope="col" class="ex-th"${j === 0 ? ' style="min-width:8.5rem"' : ''}>${renderRuns(c.runs, 600)}</th>`
                : `<td class="ex-td${last ? ' ex-td-last' : ''}">${renderRuns(c.runs, 400)}</td>`,
            )
            .join('');
          return `<tr>${cells}</tr>`;
        })
        .join('');
      return `<div class="ex-table-wrap"><table class="ex-table"><tbody>${rows}</tbody></table></div>`;
    }
    case 'tabs': {
      const labels = block.text.split('\n');
      const buttons = labels
        .map(
          (label, i) =>
            `<button type="button" role="tab" aria-selected="${i === 0 ? 'true' : 'false'}" class="${i === 0 ? 'ex-tab ex-tab-active' : 'ex-tab'}" data-testid="tab-${esc(block.href)}-${i}">${esc(label)}</button>`,
        )
        .join('');
      return `<div role="tablist" class="ex-tabs" data-testid="tabs-${esc(block.href)}">${buttons}</div>`;
    }
    case 'image': {
      const alt = esc(block.text);
      const src = esc(block.href);
      const widthAttr = block.width > 0 ? `width:${block.width}px;aspect-ratio:${block.width} / ${block.height};` : 'width:100%;aspect-ratio:auto;';
      const caption = block.title ? `<div class="ex-img-cap" data-testid="image-caption">${esc(block.title)}</div>` : '';
      const dialogLabel = esc(block.title || block.text);
      return `<div class="ex-img-wrap"${indent} data-testid="image"><button type="button" aria-label="Zoom in: ${alt}" class="ex-img-btn" data-testid="image-zoom"><img src="${src}" alt="${alt}" style="display:block;max-width:100%;height:auto;${widthAttr}"></button>${caption}<dialog id="zoom-${esc(block.id)}" aria-label="${alt}" tabindex="-1" class="ex-img-dialog" data-testid="image-dialog"><div class="ex-img-dialog-col"><img src="${src}" alt="${alt}" class="ex-img-dialog-img"><div class="ex-img-dialog-bar"><span class="ex-img-dialog-cap">${dialogLabel}</span><button type="button" class="ex-close-btn" data-testid="image-close">Close</button></div></div></dialog></div>`;
    }
    case 'cards': {
      const cards = block.links
        .map(
          c =>
            `<a href="${esc(c.href)}" class="ex-card" data-testid="card-${esc(c.title)}"><div class="ex-card-top">${iconSvg('file', 'width:18px;height:18px;color:var(--color-icon-default);')}${iconSvg('arrowright', 'width:13px;height:13px;color:var(--color-icon-tertiary);')}</div><div class="ex-card-title">${esc(c.title)}</div>${c.description ? `<div class="ex-card-desc">${esc(c.description)}</div>` : ''}</a>`,
        )
        .join('');
      return `<div class="ex-cards"${indent} data-testid="cards">${cards}</div>`;
    }
    default:
      return '<div class="ex-rule"></div>';
  }
}

export function renderBlocksHtml(blocks: Block[], pagePath = ''): string {
  return blocks
    .map(b => {
      const hidden = b.group !== '' && !b.group.endsWith('|0');
      const padLeft = b.group !== '' && !b.group.startsWith('tabs-');
      const tid = b.group === '' ? `block-${b.id}` : b.group.endsWith('|0') ? `open-${b.group}` : `grp-${b.group}-${b.id}`;
      const styles: string[] = [];
      if (hidden) styles.push('display:none');
      if (padLeft) styles.push('padding-left:16px');
      const styleAttr = styles.length ? ` style="${styles.join(';')}"` : '';
      return `<div data-testid="${esc(tid)}"${styleAttr}>${renderBlock(b, pagePath)}</div>`;
    })
    .join('');
}
