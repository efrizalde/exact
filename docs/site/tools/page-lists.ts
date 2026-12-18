import type { ArchivedVersion } from '../constants/versions.ts';

export type ListedPage = { path: string; title: string; source: string; section: string };
export type OverviewPage = ListedPage & { description: string };

export function bySection<P extends ListedPage>(pages: P[], url: (p: P) => string, fields: (p: P) => string): string {
  const split = (p: P) => {
    const first = pages.find(q => q.source === p.source);
    return first !== undefined && first !== p && first.path !== '/';
  };
  return [...new Set(pages.map(p => p.section))]
    .map(section => [`## ${section}`, '', ...pages.filter(p => p.section === section).map(p => `${split(p) ? '    ' : ''}- [${p.title}](${url(p)})${fields(p)}`)].join('\n'))
    .join('\n\n');
}

export function siteOverview(
  pages: OverviewPage[],
  origin: string,
  info: { name: string; description: string },
  archived: readonly ArchivedVersion[] = [],
): string {
  const mdUrl = (p: OverviewPage) => `${origin}${p.path === '/' ? '/index' : p.path}.md`;
  const whenToUse = `Start with [Hello](${origin}/docs/start.md) or [build a website](${origin}/docs/start-site.md). [Agent resources](${origin}/docs/agents.md) says how to start.`;
  const source = 'The source is the [expo/exact](https://github.com/expo/exact) repository. Its [AGENTS.md](https://raw.githubusercontent.com/expo/exact/main/AGENTS.md) has the instructions for coding agents.';
  const footnote = archived.length
    ? `\nArchived versions: ${archived.map(v => `[${v.label}](${origin}/docs/${v.id}/llms.txt)`).join(', ')}.\n`
    : '';
  return `# ${info.name}\n\n> ${info.description}\n\n${whenToUse}\n\n${source}\n\n[sitemap.md](${origin}/sitemap.md) lists the same pages with each one's type, last change and prerequisites.\n\n${bySection(pages, mdUrl, p => `: ${p.description}`)}\n${footnote}`;
}

export const SITEMAP_SECTION_TYPES: Record<string, string> = {
  Home: 'Overview',
  'Get started': 'Tutorial',
  Learn: 'Guide',
  Platforms: 'Guide',
  Core: 'Guide',
  Modules: 'Guide',
  Games: 'Guide',
  Examples: 'Example',
  Delivery: 'How-to',
  Reference: 'Reference',
  'CLI & config': 'Reference',
  'Language & UI': 'Reference',
  'Web & games': 'Reference',
  'For AI agents': 'Reference',
};

export function checkSitemapSectionTypes(
  sections: readonly string[],
  types: Readonly<Record<string, string>> = SITEMAP_SECTION_TYPES,
): void {
  const untyped = [...new Set(sections)].filter(section => !Object.hasOwn(types, section));
  if (untyped.length) {
    throw new Error(`sitemap.md gives each page its section's type, and SITEMAP_SECTION_TYPES in tools/page-lists.ts has none for ${untyped.join(', ')}`);
  }
}

export function versionOverview(
  pages: OverviewPage[],
  origin: string,
  info: { name: string },
  version: Pick<ArchivedVersion, 'id' | 'label'>,
): string {
  const mdUrl = (p: OverviewPage) => `${origin}${p.path === '/' ? '/index' : p.path}.md`;
  return `# ${info.name} (${version.label}, archived)\n\n> Archived ${version.label} documentation. For the latest documentation, fetch ${origin}/llms.txt.\n\n${bySection(pages, mdUrl, p => `: ${p.description}`)}\n`;
}
