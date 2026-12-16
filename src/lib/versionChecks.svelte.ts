import { checkLibraryCompatibility } from './api';
import { appState } from './store.svelte';
import type { CompatibilityContext, CompatibilityReport, ModFile, ModMetadata, Profile } from './types';

// The Rust evaluator needs only metadata. Exclude images, descriptions and paths from IPC.
function compact(m: ModMetadata): ModMetadata {
  const { icon_url, description, homepage, source_url, additional_mods, ...rest } = m;
  return { ...rest, additional_mods: additional_mods.map(compact) };
}

const metadata = $derived(appState.libraryMods.map(mod => ({
  hash: mod.sha256 || mod.sha1, sha1: mod.sha1, metadata: compact(mod.metadata),
})));
const items = $derived(metadata.map(item => ({
  ...item,
  publication: appState.publications[item.sha1],
  overrides: appState.userData.minecraft_version_overrides[item.hash] ??
    appState.userData.minecraft_version_overrides[item.sha1] ?? [],
})));

export function versionChecks(profile: () => Profile | null, filters = false, active = () => true) {
  let results = $state.raw<Map<string, CompatibilityReport>>(new Map());
  let pending = Promise.resolve();
  let checking = $state(false);

  $effect(() => {
    checking = false;
    if (!active()) return;
    const batch = items;
    const p = profile();
    const context: CompatibilityContext = {
      version: appState.profileVersion(p) ?? (!p ? appState.selectedMcVersion : null),
      loader: appState.profileLoader(p) ?? (!p ? appState.selectedLoader : null),
      loader_version: p?.loader_version,
      selected: p ? [...new Set([...p.enabled_mod_hashes, ...p.active_mods])] : undefined,
      filter_version: filters ? appState.selectedMcVersion : undefined,
      filter_loader: filters ? appState.selectedLoader : undefined,
    };
    results = new Map();
    if (!batch.length) return;
    checking = true;
    let stale = false;
    // Give the UI a frame to show the new selection before serializing the batch.
    const timer = setTimeout(() => {
      pending = pending.then(async () => {
        if (stale) return;
        try {
          const values = await checkLibraryCompatibility(batch, context);
          if (!stale) results = new Map(batch.map((item, i) => [item.sha1, values[i]]));
        } catch (error) {
          if (!stale) console.warn('Compatibility check failed', error);
        } finally {
          if (!stale) checking = false;
        }
      });
    }, 40);
    return () => { stale = true; clearTimeout(timer); };
  });
  return Object.assign((mod: ModFile) => results.get(mod.sha1), { checking: () => checking });
}
