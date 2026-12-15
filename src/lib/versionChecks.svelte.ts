import { matchMinecraftVersions } from './api';
import type { ModFile, VersionRule } from './types';

// Bind a view's target version to the Rust predicates. Never send icons, paths or JARs.
export function versionChecks(target: () => string | null, library: () => ModFile[]) {
  let results = $state.raw<Map<ModFile, boolean | null>>(new Map());
  $effect(() => {
    const version = target();
    const mods = library();
    results = new Map();
    if (!version || version === 'all' || !mods.length) return;
    const rules = mods.map(({ metadata: m }): VersionRule =>
      m.mc_rule ?? { any: m.mc_versions.map(fabric => ({ fabric })) });
    let stale = false;
    matchMinecraftVersions(version, rules).then(values => {
      if (!stale) results = new Map(mods.map((mod, i) => [mod, values[i]]));
    }).catch(error => console.warn('Version check failed', error));
    return () => { stale = true; };
  });
  return (mod: ModFile) => results.get(mod) ?? null;
}
