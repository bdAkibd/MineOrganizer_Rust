import { checkLibraryCompatibility } from './api';
import { appState } from './store.svelte';
import type { CompatibilityReport, ModFile, ModMetadata, Profile } from './types';

// The Rust evaluator needs only metadata. Exclude images, descriptions and paths from IPC.
function compact(m: ModMetadata): ModMetadata {
  const { icon_url, description, homepage, source_url, additional_mods, ...rest } = m;
  return { ...rest, additional_mods: additional_mods.map(compact) };
}

export function versionChecks(profile: () => Profile | null, filters = false, active = () => true) {
  let results = $state.raw<Map<string, CompatibilityReport>>(new Map());
  const items = $derived(appState.libraryMods.map(mod => {
    const hash = mod.sha256 || mod.sha1;
    return {
      hash, sha1: mod.sha1, metadata: compact(mod.metadata),
      publication: appState.publications[mod.sha1],
      overrides: appState.userData.minecraft_version_overrides[hash] ??
        appState.userData.minecraft_version_overrides[mod.sha1] ?? [],
    };
  }));
  $effect(() => {
    if (!active()) return;
    const batch = items;
    const p = profile();
    const context = {
      version: appState.profileVersion(p) ?? (!p ? appState.selectedMcVersion : null),
      loader: appState.profileLoader(p) ?? (!p ? appState.selectedLoader : null),
      loader_version: p?.loader_version,
      selected: p ? [...new Set([...p.enabled_mod_hashes, ...p.active_mods])] : undefined,
      filter_version: filters ? appState.selectedMcVersion : undefined,
      filter_loader: filters ? appState.selectedLoader : undefined,
    };
    results = new Map();
    if (!batch.length) return;
    let stale = false;
    checkLibraryCompatibility(batch, context).then(values => {
      if (!stale) results = new Map(batch.map((item, i) => [item.sha1, values[i]]));
    }).catch(error => console.warn('Compatibility check failed', error));
    return () => { stale = true; };
  });
  return (mod: ModFile) => results.get(mod.sha1);
}
