import changelogSource from '../../../CHANGELOG.md';

export interface ChangelogSection {
  title: string;
  items: string[];
}

export interface ChangelogEntry {
  version: string;
  date: string;
  sections: ChangelogSection[];
}

/** Parse the top entries of the bundled CHANGELOG.md. Keeps the UI independent from GitHub. */
export function parseChangelog(source: string, limit = 5): ChangelogEntry[] {
  const entries: ChangelogEntry[] = [];
  let entry: ChangelogEntry | null = null;
  let section: ChangelogSection | null = null;
  for (const raw of source.split(/\r?\n/)) {
    const line = raw.trim();
    const heading = /^##\s+v?([0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?)(?:\s+[—–-]\s+(.+))?$/.exec(line);
    if (heading) {
      if (entries.length >= limit) break;
      entry = { version: heading[1], date: (heading[2] ?? '').trim(), sections: [] };
      entries.push(entry);
      section = null;
      continue;
    }
    if (!entry) continue;
    const sub = /^###\s+(.+)$/.exec(line);
    if (sub) {
      section = { title: sub[1].trim(), items: [] };
      entry.sections.push(section);
      continue;
    }
    if (line.startsWith('- ') && section) {
      section.items.push(line.slice(2).trim());
    }
  }
  return entries;
}

export const CHANGELOG_ENTRIES: ChangelogEntry[] = parseChangelog(changelogSource, 5);
