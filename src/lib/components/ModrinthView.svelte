<script lang="ts">
  import { LatestRequest, installFile, matchingVersions } from '$lib/modrinthSelection';
  import { untrack } from 'svelte';
  import { appState } from '$lib/store.svelte';
  import { t } from '$lib/i18n.svelte';
  import {
    checkModrinthConnection,
    downloadModrinthFile,
    getProjectVersions,
    isNetworkError,
    searchModrinth,
  } from '$lib/api';
  import type { ModrinthSearchResult, ModrinthVersion } from '$lib/types';
  import MinecraftVersionSelect from '$lib/components/MinecraftVersionSelect.svelte';
  import { contextMenu } from '$lib/contextMenu.svelte';
  import {
    Search,
    Store,
    Download,
    Layers,
    X,
    ExternalLink,
    ChevronLeft,
    ChevronRight,
    Zap,
    Loader2,
    WifiOff,
    RefreshCw,
  } from '@lucide/svelte';

  const pageSize = 24;

  let resultsContainer = $state<HTMLDivElement | null>(null);

  let totalPages = $derived(Math.max(1, Math.ceil(appState.modrinthTotalHits / pageSize)));

  let visiblePages = $derived.by<(number | string)[]>(() => {
    const total = totalPages;
    const cur = appState.modrinthPage;
    if (total <= 7) {
      return Array.from({ length: total }, (_, i) => i + 1);
    }
    if (cur <= 4) {
      return [1, 2, 3, 4, 5, '...', total];
    }
    if (cur >= total - 3) {
      return [1, '...', total - 4, total - 3, total - 2, total - 1, total];
    }
    return [1, '...', cur - 1, cur, cur + 1, '...', total];
  });

  // Version selector drawer
  let selectedProject = $state<ModrinthSearchResult | null>(null);
  let projectVersions = $state<ModrinthVersion[]>([]);
  let isLoadingVersions = $state(false);
  let versionsError = $state<string | null>(null);
  let downloadingVersionId = $state<string | null>(null);
  let downloadingProjectIds = $state<string[]>([]);

  const filters = $derived(JSON.stringify([appState.modrinthVersion, appState.modrinthLoader]));
  const versionRequests = new LatestRequest();
  let showAllVersions = $state(false);

  function showEmptyVersions(project: ModrinthSearchResult) {
    versionRequests.begin();
    selectedProject = project;
    projectVersions = [];
    showAllVersions = false;
    versionsError = null;
    isLoadingVersions = false;
  }

  async function handleQuickDownload(project: ModrinthSearchResult) {
    if (downloadingProjectIds.includes(project.project_id)) return;
    downloadingProjectIds = [...downloadingProjectIds, project.project_id];

    try {
      const requested = filters;
      const loader = appState.modrinthLoader;
      const game = appState.modrinthVersion;
      const versions = await getProjectVersions(project.project_id, loader, game);
      if (requested !== filters) return;
      const [latestVer] = matchingVersions(versions, project.project_id, loader, game);
      const file = latestVer && installFile(latestVer);
      if (!file) {
        if (!selectedProject) showEmptyVersions(project);
        else appState.showToast(t('no_matching_files'), 'info');
        return;
      }

      const libDir = appState.userData.settings.library_dir || './mods_library';
      await downloadModrinthFile(latestVer, file.filename, libDir);

      appState.showToast(
        `${t('Downloaded')} "${project.title}" (${latestVer.version_number || latestVer.name})!`,
        'success'
      );
      await appState.refreshLibraryMods();
    } catch (e: any) {
      if (isNetworkError(e)) {
        appState.showToast(t('No internet connection or Modrinth is unreachable.'), 'error');
      } else {
        appState.showToast(`${t('Download failed')}: ${t(String(e?.message || e))}`, 'error');
      }
    } finally {
      downloadingProjectIds = downloadingProjectIds.filter((id) => id !== project.project_id);
    }
  }

  function handleCardContextMenu(e: MouseEvent, item: ModrinthSearchResult) {
    contextMenu.open(e, [
      {
        label: t('Quick Install'),
        icon: Zap,
        action: () => handleQuickDownload(item),
      },
      {
        label: t('Install / Versions'),
        icon: Layers,
        action: () => handleOpenVersions(item),
      },
      { separator: true, label: '', action: () => {} },
      {
        label: t('Open on Modrinth'),
        icon: ExternalLink,
        action: () => {
          if (typeof window !== 'undefined') {
            window.open(`https://modrinth.com/mod/${item.slug || item.project_id}`, '_blank');
          }
        },
      },
    ]);
  }

  async function handleSearch(newPage: number = 1, checkConnectivityFirst: boolean = false) {
    const current = appState.searches.begin();
    const query = appState.modrinthQuery;
    const loader = appState.modrinthLoader;
    const game = appState.modrinthVersion;
    appState.lastSearchFilters = filters;
    appState.modrinthPage = newPage;
    appState.modrinthIsSearching = true;
    appState.modrinthError = null;
    appState.modrinthIsOffline = false;

    try {
      if (checkConnectivityFirst) {
        const status = await checkModrinthConnection();
        if (!current()) return;
        if (!status.reachable) {
          appState.modrinthIsOffline = status.offline;
          appState.modrinthError = status.offline
            ? t('No internet connection or Modrinth is unreachable.')
            : status.message || t('Error connecting to Modrinth');
          appState.modrinthInitialized = true;
          return;
        }
      }

      const offset = (newPage - 1) * pageSize;
      const res = await searchModrinth(query, loader, game, pageSize, offset);
      if (!current()) return;
      appState.modrinthResults = res.hits;
      appState.modrinthTotalHits = res.total_hits;
      appState.modrinthError = null;
      appState.modrinthIsOffline = false;
      appState.modrinthInitialized = true;
    } catch (e: any) {
      if (!current()) return;
      const offline = isNetworkError(e);
      appState.modrinthIsOffline = offline;
      appState.modrinthError = offline
        ? t('No internet connection or Modrinth is unreachable.')
        : `${t('Error connecting to Modrinth')}: ${e?.message || e}`;
      appState.modrinthInitialized = true;
    } finally {
      if (current()) appState.modrinthIsSearching = false;
    }
  }

  async function handleRetry() {
    await handleSearch(appState.modrinthPage || 1, true);
  }

  async function handlePageChange(newPage: number) {
    if (newPage < 1 || newPage > totalPages || newPage === appState.modrinthPage) return;
    await handleSearch(newPage);
    if (resultsContainer) {
      resultsContainer.scrollTo({ top: 0, behavior: 'smooth' });
    }
  }

  async function handleOpenVersions(project: ModrinthSearchResult, all = false) {
    const current = versionRequests.begin();
    selectedProject = project;
    showAllVersions = all;
    isLoadingVersions = true;
    versionsError = null;
    projectVersions = [];
    const loader = all ? 'all' : appState.modrinthLoader;
    const game = all ? 'all' : appState.modrinthVersion;
    try {
      const versions = await getProjectVersions(project.project_id, loader, game);
      if (current()) projectVersions = matchingVersions(versions, project.project_id, loader, game);
    } catch (e: any) {
      if (!current()) return;
      versionsError = isNetworkError(e)
        ? t('No internet connection or Modrinth is unreachable.')
        : `${t('Error loading versions')}: ${e?.message || e}`;
    } finally {
      if (current()) isLoadingVersions = false;
    }
  }

  async function handleDownload(ver: ModrinthVersion) {
    const file = installFile(ver);
    if (!file) {
      appState.showToast(t('No downloadable file in latest version'), 'error');
      return;
    }

    const libDir = appState.userData.settings.library_dir || './mods_library';
    downloadingVersionId = ver.version_id;

    try {
      await downloadModrinthFile(ver, file.filename, libDir);
      appState.showToast(`${t('Downloaded')} "${file.filename}"!`, 'success');
      await appState.refreshLibraryMods();
    } catch (e: any) {
      if (isNetworkError(e)) {
        appState.showToast(t('No internet connection or Modrinth is unreachable.'), 'error');
      } else {
        appState.showToast(`${t('Download failed')}: ${t(String(e?.message || e))}`, 'error');
      }
    } finally {
      downloadingVersionId = null;
    }
  }

  $effect(() => {
    if (appState.lastSearchFilters !== filters) {
      untrack(() => {
        void handleSearch(1, !appState.modrinthInitialized);
        if (selectedProject && !showAllVersions) void handleOpenVersions(selectedProject);
      });
    }
  });
</script>

<div class="flex-1 flex flex-col h-full bg-[#09090b] overflow-hidden">
  <!-- Search & Filter Bar -->
  <div class="px-6 py-4 border-b border-[#27272a]/60 bg-[#0c0d10]/40 flex flex-wrap items-center justify-between gap-4 shrink-0">
    <div class="flex items-center gap-3 flex-1 max-w-lg">
      <div class="relative flex-1">
        <Search class="w-4 h-4 text-zinc-400 absolute left-3 top-1/2 -translate-y-1/2" />
        <input
          type="text"
          placeholder={t('Search Modrinth mods...')}
          bind:value={appState.modrinthQuery}
          onkeydown={(e) => e.key === 'Enter' && handleSearch(1)}
          class="w-full pl-9 pr-3 py-2 bg-zinc-900 border border-zinc-700/80 rounded-lg text-xs text-zinc-100 placeholder-zinc-500 focus:outline-none focus:border-violet-500"
        />
      </div>

      <button
        onclick={() => handleSearch(1)}
        class="px-4 py-2 bg-violet-600 hover:bg-violet-500 text-white rounded-lg text-xs font-semibold transition-colors shrink-0 shadow-md shadow-violet-950/40 disabled:opacity-60"
      >
        {appState.modrinthIsSearching ? t('Searching...') : t('Search')}
      </button>
    </div>

    <!-- Filter dropdowns -->
    <div class="flex items-center gap-2">
      <select
        value={appState.modrinthLoader}
        onchange={(e) => (appState.explicitModrinthLoader = e.currentTarget.value)}
        class="bg-zinc-900 border border-zinc-700 text-xs text-zinc-300 rounded-lg px-3 py-2 focus:outline-none focus:border-violet-500"
      >
        <option value="all">{t('All Loaders')}</option>
        <option value="fabric">Fabric</option>
        <option value="forge">Forge</option>
        <option value="neoforge">NeoForge</option>
        <option value="quilt">Quilt</option>
      </select>

      <MinecraftVersionSelect
        value={appState.modrinthVersion}
        onchange={(version) => (appState.explicitModrinthVersion = version)}
      />
    </div>
  </div>

  <!-- Results Grid / Offline State -->
  <div bind:this={resultsContainer} class="flex-1 overflow-y-auto p-6">
    {#if appState.modrinthError && !appState.modrinthIsSearching}
      <div class="h-72 flex flex-col items-center justify-center text-center p-8 text-zinc-300">
        <div class="w-14 h-14 rounded-2xl bg-amber-500/10 border border-amber-500/30 flex items-center justify-center text-amber-400 mb-4">
          <WifiOff class="w-7 h-7" />
        </div>
        <h4 class="text-sm font-semibold text-zinc-100 mb-1.5">
          {appState.modrinthIsOffline ? t('Offline Mode') : t('Error connecting to Modrinth')}
        </h4>
        <p class="text-xs text-zinc-400 max-w-md mb-5">
          {appState.modrinthError}
        </p>
        <button
          type="button"
          onclick={handleRetry}
          class="flex items-center gap-2 px-4 py-2 rounded-lg bg-violet-600 hover:bg-violet-500 text-white text-xs font-semibold transition-colors shadow-md shadow-violet-950/40"
        >
          <RefreshCw class="w-3.5 h-3.5" />
          <span>{t('Retry')}</span>
        </button>
      </div>
    {:else if appState.modrinthIsSearching && appState.modrinthResults.length === 0}
      <div class="h-64 flex flex-col items-center justify-center text-center p-8 text-zinc-400">
        <Loader2 class="w-8 h-8 text-violet-400 animate-spin mb-3" />
        <p class="text-xs text-zinc-400">{t('Searching...')}</p>
      </div>
    {:else if appState.modrinthResults.length === 0 && !appState.modrinthIsSearching}
      <div class="h-64 flex flex-col items-center justify-center text-center p-8 text-zinc-400">
        <Store class="w-12 h-12 text-zinc-600 mb-3" />
        <h4 class="text-sm font-semibold text-zinc-300 mb-1">{t('No results found')}</h4>
        <p class="text-xs text-zinc-500 max-w-sm">{t('Try modifying your search term or version filters.')}</p>
      </div>
    {:else}
      <div class="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-4">
        {#each appState.modrinthResults as item}
          {@const isQuickDownloading = downloadingProjectIds.includes(item.project_id)}
          <div
            role="article"
            oncontextmenu={(e) => handleCardContextMenu(e, item)}
            class="p-4 rounded-xl bg-zinc-900/60 border border-[#27272a] hover:border-zinc-700 hover:bg-zinc-900/90 transition-all flex flex-col justify-between"
          >
            <div class="space-y-3">
              <!-- Top Header: Icon & Title -->
              <div class="flex items-start gap-3">
                {#if item.icon_url}
                  <img
                    src={item.icon_url}
                    alt={item.title}
                    class="w-10 h-10 rounded-lg object-contain bg-zinc-800 border border-zinc-700 shrink-0"
                  />
                {:else}
                  <div class="w-10 h-10 rounded-lg bg-zinc-800 border border-zinc-700 flex items-center justify-center shrink-0 text-zinc-400">
                    <Store class="w-5 h-5" />
                  </div>
                {/if}

                <div class="truncate flex-1">
                  <h4 class="font-bold text-sm text-zinc-100 truncate hover:text-violet-300 transition-colors">
                    {item.title}
                  </h4>
                  <p class="text-[11px] text-zinc-500 truncate">by {item.author}</p>
                </div>
              </div>

              <!-- Description -->
              <p class="text-xs text-zinc-400 line-clamp-2 leading-relaxed">
                {item.description}
              </p>

              <!-- Tags / Categories -->
              <div class="flex flex-wrap gap-1">
                {#each item.loaders as ldr}
                  <span class="px-1.5 py-0.5 rounded text-[10px] font-medium bg-zinc-800 text-zinc-300 border border-zinc-700/60 uppercase">
                    {ldr}
                  </span>
                {/each}
              </div>
            </div>

            <!-- Footer: Downloads and Buttons -->
            <div class="pt-3 border-t border-zinc-800/60 flex items-center justify-between gap-2 mt-4 text-xs">
              <span class="text-zinc-500 font-mono text-[11px] truncate">
                {(item.downloads / 1000).toFixed(0)}k {t('downloads')}
              </span>

              <div class="flex items-center gap-1.5 shrink-0">
                <!-- Quick Download Button -->
                <button
                  type="button"
                  onclick={(e) => {
                    e.stopPropagation();
                    handleQuickDownload(item);
                  }}
                  disabled={isQuickDownloading}
                  title={t('Quick Download Latest Version')}
                  class="flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold bg-violet-600 hover:bg-violet-500 text-white shadow-md shadow-violet-950/40 transition-all disabled:opacity-50"
                >
                  {#if isQuickDownloading}
                    <Loader2 class="w-3.5 h-3.5 animate-spin" />
                    <span>{t('Downloading...')}</span>
                  {:else}
                    <Zap class="w-3.5 h-3.5 fill-current" />
                    <span>{t('Quick Install')}</span>
                  {/if}
                </button>

                <!-- Versions Drawer Button -->
                <button
                  type="button"
                  onclick={(e) => {
                    e.stopPropagation();
                    handleOpenVersions(item);
                  }}
                  title={t('Select specific version')}
                  class="flex items-center gap-1 px-2.5 py-1.5 rounded-lg text-xs font-medium text-zinc-300 hover:text-white hover:bg-zinc-800 border border-zinc-700/60 transition-colors"
                >
                  <Layers class="w-3.5 h-3.5 text-zinc-400" />
                  <span class="hidden sm:inline">{t('Versions')}</span>
                </button>
              </div>
            </div>
          </div>
        {/each}
      </div>
    {/if}
  </div>

  <!-- Pagination Bar -->
  {#if appState.modrinthTotalHits > 0 && !appState.modrinthError}
    <div class="px-6 py-3 border-t border-[#27272a]/60 bg-[#0c0d10]/80 flex flex-wrap items-center justify-between gap-3 shrink-0 select-none">
      <div class="text-xs text-zinc-400 font-mono">
        {t('Showing')} <span class="text-zinc-200 font-bold">{Math.min((appState.modrinthPage - 1) * pageSize + 1, appState.modrinthTotalHits)}</span>–<span class="text-zinc-200 font-bold">{Math.min(appState.modrinthPage * pageSize, appState.modrinthTotalHits)}</span> {t('of')} <span class="text-zinc-200 font-bold">{appState.modrinthTotalHits.toLocaleString()}</span> {t('mods')}
      </div>

      <div class="flex items-center gap-1.5">
        <button
          onclick={() => handlePageChange(appState.modrinthPage - 1)}
          disabled={appState.modrinthPage <= 1 || appState.modrinthIsSearching}
          class="p-1.5 rounded-lg border border-zinc-700/60 text-zinc-300 hover:bg-zinc-800 disabled:opacity-30 disabled:hover:bg-transparent transition-colors"
          title={t('Previous page')}
        >
          <ChevronLeft class="w-4 h-4" />
        </button>

        {#each visiblePages as p}
          {#if p === '...'}
            <span class="px-2 py-1 text-xs text-zinc-500 font-mono">…</span>
          {:else}
            <button
              onclick={() => handlePageChange(Number(p))}
              disabled={appState.modrinthIsSearching}
              class="min-w-8 h-8 px-2 rounded-lg text-xs font-mono font-semibold transition-all {appState.modrinthPage === p
                ? 'bg-violet-600 text-white shadow-md shadow-violet-950/40'
                : 'border border-zinc-700/60 text-zinc-300 hover:bg-zinc-800'}"
            >
              {p}
            </button>
          {/if}
        {/each}

        <button
          onclick={() => handlePageChange(appState.modrinthPage + 1)}
          disabled={appState.modrinthPage >= totalPages || appState.modrinthIsSearching}
          class="p-1.5 rounded-lg border border-zinc-700/60 text-zinc-300 hover:bg-zinc-800 disabled:opacity-30 disabled:hover:bg-transparent transition-colors"
          title={t('Next page')}
        >
          <ChevronRight class="w-4 h-4" />
        </button>
      </div>
    </div>
  {/if}
</div>

<!-- Drawer: Versions for Selected Project -->
{#if selectedProject}
  <button
    type="button"
    aria-label="Close version selector"
    class="fixed inset-0 bg-black/50 backdrop-blur-xs z-30 transition-opacity w-full h-full border-0 cursor-default"
    onclick={() => (selectedProject = null)}
  ></button>

  <div class="fixed inset-y-0 right-0 w-full max-w-lg bg-[#0c0d10] border-l border-[#27272a] shadow-2xl z-40 flex flex-col text-xs text-zinc-300">
    <div class="h-16 px-6 border-b border-[#27272a] flex items-center justify-between shrink-0 bg-[#09090b]/40">
      <div class="flex items-center gap-3 truncate">
        {#if selectedProject.icon_url}
          <img src={selectedProject.icon_url} alt="" class="w-8 h-8 rounded-lg object-contain bg-zinc-800 shrink-0" />
        {/if}
        <div class="truncate">
          <h3 class="font-bold text-sm text-zinc-100 truncate">{selectedProject.title}</h3>
          <p class="text-[11px] text-zinc-500 font-mono">{t(showAllVersions ? 'All Versions' : 'Releases & Versions')}</p>
        </div>
      </div>

      <button
        onclick={() => (selectedProject = null)}
        class="p-1.5 rounded-lg text-zinc-400 hover:text-zinc-200 hover:bg-zinc-800 transition-colors"
      >
        <X class="w-4 h-4" />
      </button>
    </div>

    <div class="flex-1 overflow-y-auto p-6 space-y-3">
      {#if isLoadingVersions}
        <div class="p-8 text-center text-zinc-400">{t('Loading versions...')}</div>
      {:else if versionsError}
        <div class="p-6 rounded-xl bg-amber-500/10 border border-amber-500/30 text-center space-y-3">
          <div class="flex justify-center text-amber-400">
            <WifiOff class="w-6 h-6" />
          </div>
          <p class="text-xs text-amber-200">{versionsError}</p>
          <button
            type="button"
            onclick={() => selectedProject && handleOpenVersions(selectedProject, showAllVersions)}
            class="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-violet-600 hover:bg-violet-500 text-white text-xs font-semibold transition-colors"
          >
            <RefreshCw class="w-3.5 h-3.5" />
            <span>{t('Retry')}</span>
          </button>
        </div>
      {:else if projectVersions.length === 0}
        <div class="p-8 text-center text-zinc-400 space-y-3">
          <p>{t(showAllVersions ? 'No versions available for download' : 'no_matching_files')}</p>
          {#if !showAllVersions && (appState.modrinthLoader !== 'all' || appState.modrinthVersion !== 'all')}
            <button class="px-3 py-2 rounded-lg bg-violet-600 hover:bg-violet-500 text-white text-xs"
              onclick={() => selectedProject && handleOpenVersions(selectedProject, true)}>
              {t('show_all_versions')}
            </button>
          {/if}
        </div>
      {:else}
        {#each projectVersions as ver}
          {@const isDownloading = downloadingVersionId === ver.version_id}
          <div class="p-4 rounded-xl bg-zinc-900/60 border border-zinc-800 space-y-2">
            <div class="flex items-center justify-between">
              <span class="font-bold text-zinc-100 text-xs font-mono">{ver.name || ver.version_number}</span>
              <span class="text-[10px] font-mono text-zinc-500">{ver.version_number}</span>
            </div>

            <div class="flex flex-wrap gap-1 text-[10px]">
              {#each ver.game_versions as gv}
                <span class="px-1.5 py-0.5 rounded bg-zinc-800 text-zinc-300 font-mono">{gv}</span>
              {/each}
              {#each ver.loaders as ldr}
                <span class="px-1.5 py-0.5 rounded bg-violet-500/10 text-violet-300">{ldr}</span>
              {/each}
            </div>

            <div class="pt-2 flex justify-end">
              <button
                onclick={() => handleDownload(ver)}
                disabled={isDownloading}
                class="flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold bg-violet-600 hover:bg-violet-500 text-white transition-all shadow-sm"
              >
                <Download class="w-3.5 h-3.5 {isDownloading ? 'animate-bounce' : ''}" />
                <span>{isDownloading ? t('Downloading...') : t('Download to Library')}</span>
              </button>
            </div>
          </div>
        {/each}
      {/if}
    </div>
  </div>
{/if}
