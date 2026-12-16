<script lang="ts">
  import type { versionChecks } from '$lib/versionChecks.svelte';
  import CompatibilityBadge from '$lib/components/CompatibilityBadge.svelte';
  import MinecraftVersionSelect from '$lib/components/MinecraftVersionSelect.svelte';
  import { appState } from '$lib/store.svelte';
  import { t } from '$lib/i18n.svelte';
  import type { UpdateChannel } from '$lib/types';
  import { LatestRequest } from '$lib/modrinthSelection';
  import { checkModUpdates, isNetworkError } from '$lib/api';
  import {
    X,
    Boxes,
    Tag,
    Plus,
    Check,
    ExternalLink,
    RefreshCw,
    FolderOpen,
    Trash2,
    ShieldCheck,
    Layers,
    FileText,
  } from '@lucide/svelte';

  let newTagInput = $state('');
  let isCheckingUpdates = $state(false);
  let updateChangelog = $state<string | null>(null);

  const mod = $derived(appState.selectedMod);
  const modHash = $derived(mod?.sha256 || mod?.sha1 || '');
  const isActive = $derived(mod ? appState.isModActiveInProfile(mod) : false);
  const tags = $derived<string[]>(modHash ? (appState.userData.mod_tags[modHash] || []) : []);

  let { report }: { report: ReturnType<typeof versionChecks> } = $props();
  const publication = $derived(mod ? appState.publications[mod.sha1] : undefined);
  const overrideKey = $derived(mod && !appState.userData.minecraft_version_overrides[modHash] &&
    appState.userData.minecraft_version_overrides[mod.sha1] ? mod.sha1 : modHash);
  const overrides = $derived(appState.userData.minecraft_version_overrides[overrideKey] ?? []);
  let saving = $state(false);

  async function changeVersions(next: string[]) {
    if (!overrideKey || saving) return;
    saving = true;
    try {
      await appState.setVersionOverride(overrideKey, next);
    } finally {
      saving = false;
    }
  }

  function handleAddTag() {
    if (!newTagInput.trim() || !modHash) return;
    const current = [...tags];
    if (!current.includes(newTagInput.trim())) {
      current.push(newTagInput.trim());
      appState.setModTagsFor(modHash, current);
    }
    newTagInput = '';
  }

  function handleRemoveTag(tagToRemove: string) {
    if (!modHash) return;
    const current = tags.filter((t: string) => t !== tagToRemove);
    appState.setModTagsFor(modHash, current);
  }

  let channel = $state<UpdateChannel>('release');
  const targetVersion = $derived(appState.profileVersion(appState.activeProfile));
  const targetLoader = $derived(appState.profileLoader(appState.activeProfile));
  const updateKey = $derived(JSON.stringify([modHash, targetVersion, targetLoader, channel]));
  const checks = new LatestRequest();

  $effect(() => {
    void updateKey;
    checks.begin();
    isCheckingUpdates = false;
    updateChangelog = null;
  });

  async function handleCheckUpdate() {
    if (!mod) return;
    if (!targetVersion || !targetLoader || targetLoader === 'Mixed') {
      updateChangelog = t('unknown_target');
      return;
    }
    if (report(mod)?.status === 'wrong_loader') {
      updateChangelog = t('wrong_loader');
      return;
    }
    const current = checks.begin();
    isCheckingUpdates = true;
    updateChangelog = null;
    try {
      const [up] = await checkModUpdates([mod.sha1], targetLoader, targetVersion, channel);
      if (!current()) return;
      const labels = {
        current: 'You already have the latest version!',
        available: 'New Version Available',
        not_found: 'update_not_found',
        no_match: 'no_matching_files',
        network_error: 'No internet connection or Modrinth is unreachable.',
        unknown_target: 'unknown_target',
      };
      updateChangelog = up.status === 'available'
        ? t(labels.available) + ' · ' + up.current_version + ' → ' + up.new_version_number + '\n' + up.changelog
        : t(labels[up.status]);
    } catch (e) {
      if (current()) updateChangelog = t(isNetworkError(e)
        ? 'No internet connection or Modrinth is unreachable.' : 'Error checking for updates.');
    } finally {
      if (current()) isCheckingUpdates = false;
    }
  }
</script>

{#if mod}
  <!-- Backdrop -->
  <button
    type="button"
    aria-label="Close details"
    class="fixed inset-0 bg-black/50 backdrop-blur-xs z-30 transition-opacity w-full h-full border-0 cursor-default"
    onclick={() => (appState.selectedMod = null)}
  ></button>

  <!-- Slide-over Drawer -->
  <div class="fixed inset-y-0 right-0 w-full max-w-md bg-[#0c0d10] border-l border-[#27272a] shadow-2xl z-40 flex flex-col text-xs text-zinc-300">
    <!-- Header -->
    <div class="h-16 px-6 border-b border-[#27272a] flex items-center justify-between shrink-0 bg-[#09090b]/40">
      <div class="flex items-center gap-3 truncate">
        {#if mod.metadata.icon_url}
          <img
            src={mod.metadata.icon_url}
            alt={mod.metadata.name}
            class="w-8 h-8 rounded-lg object-contain bg-zinc-900 border border-zinc-800 shrink-0"
          />
        {:else}
          <div class="w-8 h-8 rounded-lg bg-zinc-800 border border-zinc-700 flex items-center justify-center shrink-0 text-zinc-400">
            <Boxes class="w-4 h-4" />
          </div>
        {/if}
        <div class="truncate">
          <h3 class="font-semibold text-zinc-100 truncate text-sm">
            {mod.metadata.name || mod.file_name}
          </h3>
          <p class="text-[11px] text-zinc-500 font-mono truncate">{mod.metadata.id}</p>
        </div>
      </div>

      <button
        onclick={() => (appState.selectedMod = null)}
        class="p-1.5 rounded-lg text-zinc-400 hover:text-zinc-200 hover:bg-zinc-800 transition-colors"
      >
        <X class="w-4 h-4" />
      </button>
    </div>

    <!-- Scrollable Body -->
    <div class="flex-1 overflow-y-auto p-6 space-y-6">
      <!-- Active Toggle in Profile -->
      <div class="p-3.5 rounded-xl bg-zinc-900/80 border border-zinc-800 flex items-center justify-between">
        <div>
          <div class="font-medium text-zinc-200">{t('Profile Status')}</div>
          <div class="text-[11px] text-zinc-400">
            {isActive ? t('Enabled in active profile') : t('Disabled in active profile')}
          </div>
        </div>

        <button
          onclick={() => appState.toggleModInActiveProfile(mod.sha256 || mod.sha1)}
          class="px-3.5 py-1.5 rounded-lg text-xs font-semibold transition-all {isActive
            ? 'bg-rose-500/15 text-rose-300 border border-rose-500/30 hover:bg-rose-500/20'
            : 'bg-violet-600 text-white hover:bg-violet-500 shadow-md shadow-violet-900/40'}"
        >
          {isActive ? t('Disable Mod') : t('Enable Mod')}
        </button>
      </div>

      <section>
        <CompatibilityBadge report={report(mod)} expanded />
      </section>
      {#if publication}
        <section class="space-y-2 text-xs">
          <h4 class="text-zinc-200 font-semibold">Modrinth · {publication.version_number} · {publication.version_type}</h4>
          <p class="text-zinc-400 break-words">{publication.loaders.join(', ')} · {publication.game_versions.join(', ')}</p>
          <p class="text-[11px] text-zinc-500">{t('Last successful update')} · {new Date(publication.checked_at).toLocaleString()}</p>
        </section>
      {/if}

      <section class="space-y-2">
        <h4 class="text-zinc-200 font-semibold">{t('manual_versions')}</h4>
        <div class="flex flex-wrap gap-1">
          {#each overrides as id}
            <button disabled={saving} class="inline-flex items-center gap-1 rounded bg-violet-500/15 text-violet-300 px-2 py-1"
              onclick={() => changeVersions(overrides.filter(v => v !== id))}>{id}<X class="w-3 h-3" /></button>
          {/each}
        </div>
        <div class="flex items-center gap-3">
          {#if !saving}
            {#key overrideKey + overrides.join(',')}
              <MinecraftVersionSelect profileMode placeholder={t('add_version')}
                onchange={v => v !== 'all' && !overrides.includes(v) && changeVersions([...overrides, v])} />
            {/key}
          {/if}
          {#if overrides.length}
            <button disabled={saving} class="text-violet-400 hover:underline" onclick={() => changeVersions([])}>
              {t('reset_versions')}
            </button>
          {/if}
        </div>
      </section>

      <!-- Description -->
      {#if mod.metadata.description}
        <div class="space-y-1.5">
          <div class="text-[11px] font-semibold text-zinc-400 uppercase tracking-wider">{t('Description')}</div>
          <div class="p-3 bg-zinc-900/50 border border-zinc-800/80 rounded-xl text-zinc-300 leading-relaxed">
            {mod.metadata.description}
          </div>
        </div>
      {/if}

      <!-- Metadata Properties Grid -->
      <div class="grid grid-cols-2 gap-3">
        <div class="p-3 bg-zinc-900/40 border border-zinc-800/60 rounded-xl space-y-1">
          <div class="text-[10px] text-zinc-500 uppercase">{t('Version')}</div>
          <div class="font-mono text-zinc-200 font-medium">{mod.metadata.version || publication?.version_number || t('Not detected')}</div>
          {#if mod.metadata.filename_only && mod.metadata.version}
            <span class="text-amber-400">{t('Inferred from filename')}</span>
          {/if}
        </div>
        <div class="p-3 bg-zinc-900/40 border border-zinc-800/60 rounded-xl space-y-1">
          <div class="text-[10px] text-zinc-500 uppercase">{t('Kind')}</div>
          <div class="text-zinc-200 font-medium capitalize">{mod.metadata.kind}</div>
        </div>
      </div>

      {#each mod.metadata.issues as issue}
        <p class="text-xs text-amber-400">{t(issue)}</p>
      {/each}
      {#each mod.metadata.additional_mods as extra}
        <p class="font-mono text-zinc-300">{extra.name} · {extra.version || t('Not detected')} · {extra.loaders.join(', ')}</p>
      {/each}

      <!-- Loaders -->
      <div class="space-y-1.5">
        <div class="text-[11px] font-semibold text-zinc-400 uppercase tracking-wider">{t('Loaders')}</div>
        <div class="flex flex-wrap gap-1.5">
          {#each mod.metadata.loaders as ldr}
            <span class="px-2 py-0.5 rounded-md bg-violet-500/10 text-violet-300 border border-violet-500/20 font-medium">
              {ldr}
            </span>
          {:else}
            <span class="text-zinc-500">{t('Not specified')}</span>
          {/each}
        </div>
      </div>

      <!-- Minecraft Versions -->
      <div class="space-y-1.5">
        <div class="text-[11px] font-semibold text-zinc-400 uppercase tracking-wider">{t('Minecraft Versions')}</div>
        <div class="flex flex-wrap gap-1.5">
          {#if mod.metadata.inferred_mc}
            <span class="text-amber-400">{t('Inferred from filename')}</span>
          {/if}
          {#each mod.metadata.mc_versions as mc}
            <span class="px-2 py-0.5 rounded-md bg-zinc-800 text-zinc-300 border border-zinc-700/60 font-mono text-[11px]">
              {mc}
            </span>
          {:else}
            <span class="text-zinc-500">{t('Not specified')}</span>
          {/each}
        </div>
      </div>

      <!-- Dependencies -->
      {#if mod.metadata.dependencies.length > 0}
        <div class="space-y-1.5">
          <div class="text-[11px] font-semibold text-zinc-400 uppercase tracking-wider">{t('Dependencies')}</div>
          <div class="space-y-1">
            {#each mod.metadata.dependencies as dep}
              <div class="p-2 bg-zinc-900/60 border border-zinc-800 rounded-lg flex items-center justify-between text-[11px]">
                <span class="font-mono text-zinc-200">{dep.id} {dep.version_requirement ?? ''}</span>
                <span class="px-1.5 py-0.5 rounded text-[10px] {dep.required ? 'bg-amber-500/10 text-amber-400 border border-amber-500/30' : 'bg-zinc-800 text-zinc-400'}">
                  {dep.incompatible ? t('Incompatible') : dep.required ? t('Required') : t('Optional')}
                </span>
              </div>
            {/each}
          </div>
        </div>
      {/if}

      <!-- Tags Section -->
      <div class="space-y-2">
        <div class="text-[11px] font-semibold text-zinc-400 uppercase tracking-wider flex items-center gap-1.5">
          <Tag class="w-3.5 h-3.5" />
          <span>{t('Tags')}</span>
        </div>

        <div class="flex flex-wrap gap-1.5">
          {#each tags as tag}
            <span class="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-zinc-800 text-zinc-300 border border-zinc-700 text-[11px]">
              <span>{tag}</span>
              <button
                onclick={() => handleRemoveTag(tag)}
                class="hover:text-rose-400 transition-colors ml-0.5"
              >
                <X class="w-3 h-3" />
              </button>
            </span>
          {/each}
        </div>

        <div class="flex gap-1.5">
          <input
            type="text"
            placeholder={t('Add tag...')}
            bind:value={newTagInput}
            onkeydown={(e) => e.key === 'Enter' && handleAddTag()}
            class="flex-1 px-3 py-1.5 bg-zinc-900 border border-zinc-700 rounded-lg text-xs text-zinc-100 placeholder-zinc-500 focus:outline-none focus:border-violet-500"
          />
          <button
            onclick={handleAddTag}
            class="px-3 py-1.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-lg text-xs font-medium transition-colors"
          >
            <Plus class="w-3.5 h-3.5" />
          </button>
        </div>
      </div>

      <!-- Links & Updates -->
      <div class="pt-4 border-t border-zinc-800/80 space-y-2">
        {#if mod.metadata.homepage}
          <a
            href={mod.metadata.homepage}
            target="_blank"
            class="w-full flex items-center justify-between p-2.5 bg-zinc-900/60 hover:bg-zinc-800/60 border border-zinc-800 rounded-lg text-zinc-300 transition-colors"
          >
            <span class="flex items-center gap-2">
              <ExternalLink class="w-3.5 h-3.5 text-violet-400" />
              <span>{t('Homepage')}</span>
            </span>
            <ExternalLink class="w-3.5 h-3.5 text-zinc-500" />
          </a>
        {/if}

        <div class="flex items-center justify-between gap-2 text-[11px] text-zinc-400">
          <span>{targetVersion || t('Not detected')} · {targetLoader || t('Not detected')}</span>
          <select aria-label={t('update_channel')} bind:value={channel}
            class="rounded-lg border border-zinc-700 bg-zinc-900 text-zinc-200 p-1.5">
            <option value="release">{t('Release')}</option>
            <option value="beta">{t('Release')} + {t('Beta')}</option>
            <option value="alpha">{t('Release')} + {t('Beta')} + {t('Alpha')}</option>
          </select>
        </div>
        <button
          onclick={handleCheckUpdate}
          disabled={isCheckingUpdates}
          class="w-full flex items-center justify-center gap-2 px-3 py-2 bg-zinc-900 hover:bg-zinc-800 border border-zinc-700 rounded-lg text-zinc-200 transition-colors"
        >
          <RefreshCw class="w-3.5 h-3.5 {isCheckingUpdates ? 'animate-spin text-violet-400' : ''}" />
          <span>{isCheckingUpdates ? t('Checking...') : t('Check for Updates')}</span>
        </button>

        {#if updateChangelog}
          <div class="p-3 bg-violet-950/20 border border-violet-800/40 rounded-xl text-violet-200 whitespace-pre-wrap text-[11px] font-mono">
            {updateChangelog}
          </div>
        {/if}
      </div>

      <!-- File Details -->
      <div class="text-[10px] font-mono text-zinc-500 space-y-1 pt-2">
        <div>SHA1: {mod.sha1}</div>
        {#if mod.sha256}
          <div class="truncate">SHA256: {mod.sha256}</div>
        {/if}
      </div>
    </div>
  </div>
{/if}
