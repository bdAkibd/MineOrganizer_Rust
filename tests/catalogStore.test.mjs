import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { registerHooks } from 'node:module';
import ts from 'typescript';
import { compileModule } from 'svelte/compiler';
import { effect_root, flush } from 'svelte/internal/client';
import { bundledCatalog } from '../src/lib/minecraftVersions.ts';

// Compile the actual Svelte store and compatibility effect in Node. Only IPC
// and the locale service are replaced. No WebView or external network needed.
const lib = new URL('../src/lib/', import.meta.url);
const hooks = registerHooks({
  resolve(id, context, next) {
    if (context.parentURL?.startsWith(lib.href) && id.startsWith('./')) {
      return { shortCircuit: true, url: new URL(id + '.ts', lib).href };
    }
    return next(id, context);
  },
  load(url, context, next) {
    if (!url.startsWith(lib.href)) return next(url, context);
    const module = source => ({ format: 'module', source, shortCircuit: true });
    if (url.endsWith('/api.ts')) return module(
      'export const { scanLibraryMods, lookupPublications, refreshMinecraftVersions, checkLibraryCompatibility, saveProfileItem } = globalThis.mockApi;'
    );
    if (url.endsWith('/i18n.svelte.ts')) return module('export const i18n = {};');
    if (!url.endsWith('.svelte.ts')) return next(url, context);
    const js = ts.transpileModule(readFileSync(new URL(url), 'utf8'), {
      compilerOptions: { target: ts.ScriptTarget.ESNext, module: ts.ModuleKind.ESNext }
    }).outputText;
    return module(compileModule(js, { filename: url, generate: 'client' }).js.code);
  }
});

test('one catalog update reaches the shared selectors without changing profiles or re-scanning JARs', async t => {
  const settle = () => new Promise(resolve => setTimeout(resolve, 65));
  let scans = 0;
  let publicationLookups = 0;
  const checks = [];
  const saved = [];
  globalThis.mockApi = {
    async scanLibraryMods() {
      scans++;
      return Array.from({ length: 5_000 }, (_, i) => ({ sha1: String(i), metadata: { additional_mods: [] } }));
    },
    async lookupPublications() { publicationLookups++; return { publications: {} }; },
    async refreshMinecraftVersions() {
      return { ...bundledCatalog, source: 'Modrinth', versions: [
        ...bundledCatalog.versions,
        { version: '90.1', date: '2090-01-01T00:00:00Z', type: 'release' },
        { version: '90.2-snapshot-1', date: '2090-02-01T00:00:00Z', type: 'snapshot' }
      ] };
    },
    async checkLibraryCompatibility(items, context) {
      checks.push({ items, context });
      return items.map(() => ({}));
    },
    async saveProfileItem(profile) {
      saved.push(profile.enabled_mod_hashes);
      return profile;
    }
  };
  t.after(() => { hooks.deregister(); delete globalThis.mockApi; });
  const { appState: state } = await import('../src/lib/store.svelte.ts');
  const { versionChecks } = await import('../src/lib/versionChecks.svelte.ts');
  state.userData.profiles = [{ id: 'p', minecraft_version: '1.20.1', loader: 'Fabric',
    enabled_mod_hashes: [], active_mods: [] }];
  state.selectedMcVersion = '1.21.1';
  state.explicitModrinthVersion = '26.4';
  const profiles = JSON.stringify(state.userData.profiles);
  const cleanup = effect_root(() => { versionChecks(() => state.activeProfile, true); });
  t.after(cleanup);
  await state.refreshLibraryMods();
  flush();
  assert.ok(!state.catalogVersions.some(item => item.version === '90.1'));
  await state.refreshCatalog(true);
  flush();
  assert.equal(state.catalogVersions[0].version, '90.2-snapshot-1');
  assert.equal(state.latestRelease, '90.1');
  assert.equal(state.selectedMcVersion, '1.21.1');
  assert.equal(state.modrinthVersion, '26.4');
  await settle();
  const batch = checks.at(-1).items;
  assert.equal(batch.length, 5_000);
  const before = checks.length;
  for (const version of ['90.1', '26.4', 'all']) {
    state.selectedMcVersion = version;
    flush();
  }
  assert.equal(checks.length, before);
  await settle();
  assert.equal(checks.length, before + 1);
  assert.equal(checks.at(-1).context.filter_version, 'all');
  assert.equal(checks.at(-1).context.version, '1.20.1');
  assert.equal(checks.at(-1).items, batch);
  assert.equal(publicationLookups, 2);
  assert.equal(scans, 1);
  assert.equal(JSON.stringify(state.userData.profiles), profiles);
  assert.deepEqual(saved, []);
  await Promise.all([state.toggleModInActiveProfile('a'), state.toggleModInActiveProfile('b')]);
  assert.deepEqual(saved, [['a'], ['a', 'b']]);
});
