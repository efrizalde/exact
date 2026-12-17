export type ArchivedVersion = {
  id: string;
  label: string;
  archived: true;
  commit: string;
};

export const LATEST_VERSION = 'latest';
export const LATEST_LABEL = 'Latest';
export const CURRENT_DOCS_VERSION = "exact3";

export const archivedVersions: ArchivedVersion[] = [
  { id: "exact2", label: "Exact 2", archived: true, commit: "6c5aa5ea7ce7436deecdc363df92dac5e390a3f2" },
];

export function versionPrefix(id: string): string {
  return id === LATEST_VERSION ? '/docs' : `/docs/${id}`;
}

export function versionOfPath(path: string, versions: readonly ArchivedVersion[] = archivedVersions): string {
  for (const version of versions) {
    const prefix = `/docs/${version.id}`;
    if (path === prefix || path.startsWith(`${prefix}/`)) return version.id;
  }
  return LATEST_VERSION;
}

export function slugFromPath(path: string, version: string): string {
  if (path === '/' || path === '/docs') return '';
  const prefix = versionPrefix(version);
  if (path === prefix) return '';
  if (path.startsWith(`${prefix}/`)) return path.slice(prefix.length);
  return '';
}

export function resolveLatestAlias(cleanPath: string): string | null {
  if (cleanPath === '/docs/latest') return '/docs';
  if (cleanPath.startsWith('/docs/latest/')) return `/docs${cleanPath.slice('/docs/latest'.length)}`;
  return null;
}

export function resolveArchivedIndexAlias(cleanPath: string, versions: readonly ArchivedVersion[] = archivedVersions): string | null {
  for (const version of versions) {
    if (cleanPath === `/docs/${version.id}`) return `/docs/${version.id}/start`;
  }
  return null;
}
