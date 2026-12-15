import bundled from './minecraftVersions.json' with { type: 'json' };

export type MinecraftVersionItem = {
  version: string;
  type: 'release' | 'beta' | 'alpha' | 'snapshot';
  date: string;
};

export interface MinecraftCatalog {
  source: 'bundled' | 'Modrinth' | 'Mojang';
  updated_at: string | null;
  versions: MinecraftVersionItem[];
}

export const bundledCatalog: MinecraftCatalog = {
  source: 'bundled', updated_at: null, versions: bundled as MinecraftVersionItem[],
};

export function detectedVersion(value?: string | null) {
  const id = value?.trim();
  return id && !/^(?:not detected|multiple versions\b.*|unknown|all|—)$/i.test(id) ? id : null;
}

export function latestRelease(items: MinecraftVersionItem[]) {
  let latest: MinecraftVersionItem | undefined;
  for (const item of items) {
    if (item.type === 'release' && (!latest || Date.parse(item.date) > Date.parse(latest.date))) {
      latest = item;
    }
  }
  return latest?.version;
}

export function searchVersion(explicit: string | null, profile: string | null, release?: string) {
  return explicit ?? detectedVersion(profile) ?? release ?? 'all';
}
