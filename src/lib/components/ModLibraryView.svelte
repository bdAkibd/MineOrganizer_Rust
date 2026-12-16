<script lang="ts">
  import CompatibilityBadge from '$lib/components/CompatibilityBadge.svelte';
  import MinecraftVersionSelect from '$lib/components/MinecraftVersionSelect.svelte';
  import type { versionChecks } from '$lib/versionChecks.svelte';
  import { appState } from '$lib/store.svelte';
  import { t } from '$lib/i18n.svelte';
  import type { ModFile, ModpackImportResult } from '$lib/types';
  import {
    Boxes,
    Filter,
    Tag,
    AlertCircle,
    ExternalLink,
    ChevronRight,
    FileBox,
    Plus,
    Upload,
    FolderOpen,
    Trash2,
    Copy,
    Layers,
    Check,
    X,
  } from '@lucide/svelte';
  import { contextMenu } from '$lib/contextMenu.svelte';
  import {
    deleteModFile,
    importFilesToLibrary,
    openPathInExplorer,
    saveBinaryToLibrary,
  } from '$lib/api';

  const loaders = ['all', 'Fabric', 'Forge', 'NeoForge', 'Quilt'];
  let fileInputRef = $state<HTMLInputElement | null>(null);
  let isDraggingOver = $state(false);

  $effect(() => {
    let unlisten: (() => void) | undefined;
    (async () => {
      try {
        const { getCurrentWebview } = await import('@tauri-apps/api/webview');
        unlisten = await getCurrentWebview().onDragDropEvent((event) => {
          if (event.payload.type === 'enter' || event.payload.type === 'over') {
            isDraggingOver = true;
          } else if (event.payload.type === 'leave') {
            isDraggingOver = false;
          } else if (event.payload.type === 'drop') {
            isDraggingOver = false;
            if (event.payload.paths && event.payload.paths.length > 0) {
              handleImportPaths(event.payload.paths);
            }
          }
        });
      } catch (e) {
        // Fallback for non-tauri or browser dev
      }
    })();

    return () => {
      if (unlisten) unlisten();
    };
  });

  type Receipt = Pick<ModpackImportResult, 'imported' | 'reused' | 'skipped' | 'errors'>;
  let receipt = $state<Receipt | null>(null);
  const groups = ['imported', 'reused', 'skipped', 'errors'] as const;
  let importing = false;

  async function runImport(inputs: (File | string[])[]) {
    if (importing || !inputs.length) return;
    importing = appState.isLoading = true;
    const library = appState.userData.settings.library_dir || './mods_library';
    const result: Receipt = { imported: [], reused: [], skipped: [], errors: [] };
    try {
      for (const input of inputs) {
        try {
          const outcome = Array.isArray(input)
            ? await importFilesToLibrary(input, library)
            : await saveBinaryToLibrary(input.name, new Uint8Array(await input.arrayBuffer()), library);
          for (const key of groups) result[key].push(...outcome[key]);
          if (!outcome.success && !outcome.errors.length && !outcome.skipped.length) {
            result.skipped.push(Array.isArray(input) ? input.join(', ') : input.name);
          }
        } catch (e) {
          result.errors.push(String(e));
        }
      }
      receipt = result;
      await appState.refreshLibraryMods();
    } finally {
      importing = appState.isLoading = false;
    }
  }

  function handleImportPaths(paths: string[]) {
    return runImport([paths]);
  }

  function handleFileInputChange(e: Event) {
    const input = e.target as HTMLInputElement;
    const files = Array.from(input.files || []);
    input.value = '';
    return runImport(files);
  }

  function handleHtmlDrop(e: DragEvent) {
    e.preventDefault();
    isDraggingOver = false;
    return runImport(Array.from(e.dataTransfer?.files || []));
  }

  function handleModContextMenu(e: MouseEvent, mod: ModFile) {
    const isActive = appState.isModActiveInProfile(mod);
    const hash = mod.sha256 || mod.sha1;

    contextMenu.open(e, [
      {
        label: isActive ? 'Disable in Active Profile' : 'Enable in Active Profile',
        icon: isActive ? X : Check,
        action: () => appState.toggleModInActiveProfile(hash),
      },
      {
        label: 'View Mod Details',
        icon: Layers,
        action: () => (appState.selectedMod = mod),
      },
      {
        label: 'Open File in Explorer',
        icon: FolderOpen,
        action: () => {
          openPathInExplorer(mod.path);
        },
      },
      {
        label: 'Copy Mod Name',
        icon: Copy,
        action: () => {
          navigator.clipboard.writeText(mod.metadata.name || mod.file_name);
          appState.showToast('Copied mod name to clipboard', 'info');
        },
      },
      {
        label: 'Copy SHA256 Hash',
        icon: Copy,
        action: () => {
          navigator.clipboard.writeText(hash);
          appState.showToast('Copied hash to clipboard', 'info');
        },
      },
      { separator: true, label: '', action: () => {} },
      {
        label: 'Delete from Library',
        icon: Trash2,
        danger: true,
        action: async () => {
          try {
            await deleteModFile(mod.path);
            await appState.refreshLibraryMods();
            appState.showToast(`Deleted "${mod.file_name}"`, 'success');
          } catch (err: any) {
            appState.showToast(`Failed to delete: ${err?.message || err}`, 'error');
          }
        },
      },
    ]);
  }

  function formatBytes(bytes: number): string {
    if (bytes === 0) return '0 B';
    const k = 1024;
    const sizes = ['B', 'KB', 'MB', 'GB'];
    const i = Math.floor(Math.log(bytes) / Math.log(k));
    return parseFloat((bytes / Math.pow(k, i)).toFixed(1)) + ' ' + sizes[i];
  }

  let { report }: { report: ReturnType<typeof versionChecks> } = $props();
  const visibleMods = $derived.by(() => {
    if (appState.selectedMcVersion === 'all' && appState.selectedLoader === 'all') return appState.filteredMods;
    return appState.filteredMods.filter(mod => report(mod)?.filter_match ?? appState.includeUnknown);
  });
  const pageSize = 100;
  let page = $state(0);
  let table = $state<HTMLDivElement>();
  const lastPage = $derived(Math.max(0, Math.ceil(visibleMods.length / pageSize) - 1));
  const currentPage = $derived(Math.min(page, lastPage));
  const pageMods = $derived(visibleMods.slice(currentPage * pageSize, (currentPage + 1) * pageSize));
  const filtered = $derived(appState.selectedMcVersion !== 'all' || appState.selectedLoader !== 'all');
  const checking = $derived(filtered && report.checking());

  $effect(() => {
    // Reset when the result set changes, including after a new library scan.
    if (visibleMods) page = 0;
  });

  function changePage(next: number) {
    page = next;
    table?.scrollTo(0, 0);
  }
</script>

<div
  role="region"
  aria-label="Mod Library"
  class="flex-1 flex flex-col h-full bg-[#09090b] overflow-hidden relative"
  ondragover={(e) => {
    e.preventDefault();
    isDraggingOver = true;
  }}
  ondragleave={() => (isDraggingOver = false)}
  ondrop={handleHtmlDrop}
>
  <!-- Drag and drop overlay -->
  {#if isDraggingOver}
    <div class="absolute inset-0 z-40 bg-violet-950/80 backdrop-blur-xs border-2 border-dashed border-violet-400 rounded-xl flex flex-col items-center justify-center pointer-events-none p-6 text-center animate-in fade-in duration-150">
      <div class="w-16 h-16 rounded-2xl bg-violet-600/30 border border-violet-400 flex items-center justify-center text-violet-300 mb-4 shadow-xl">
        <Upload class="w-8 h-8 animate-bounce" />
      </div>
      <h3 class="text-base font-bold text-white mb-1">{t('Drop files to import into Library')}</h3>
      <p class="text-xs text-violet-200">{t('Supports .jar mods, .zip archives, and .mrpack / .morgpack packages')}</p>
    </div>
  {/if}

  {#if receipt}
    <section class="px-6 py-3 bg-zinc-900/80 border-b border-zinc-800 text-xs max-h-52 overflow-y-auto shrink-0" aria-live="polite">
      <div class="flex items-center justify-between mb-1">
        <strong class={receipt.errors.length || receipt.skipped.length ? 'text-amber-300' : 'text-emerald-300'}>
          {t(receipt.errors.length || receipt.skipped.length ? 'import_incomplete' : 'import_done')}
        </strong>
        <button aria-label={t('Close')} onclick={() => receipt = null}><X class="w-4 h-4 text-zinc-400" /></button>
      </div>
      {#each groups as key}
        {#if receipt[key].length}
          <details open={key === 'errors' || key === 'skipped'} class="text-zinc-300 py-1">
            <summary class="cursor-pointer">{t('import_' + key)} · {receipt[key].length}</summary>
            {#each receipt[key] as line}
              <div class="pl-4 leading-relaxed break-all">{line.split(' · ').map(part => t(part)).join(' · ')}</div>
            {/each}
          </details>
        {/if}
      {/each}
    </section>
  {/if}

  <!-- Filter Toolbar -->
  <div class="px-6 py-3 border-b border-[#27272a]/60 bg-[#0c0d10]/40 flex flex-wrap items-center justify-between gap-3 shrink-0">
    <!-- Filter pills -->
    <div class="flex flex-wrap items-center gap-2">
      <!-- Import / Add Files Button -->
      <button
        onclick={() => fileInputRef?.click()}
        class="flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-violet-600 hover:bg-violet-500 text-white text-xs font-semibold transition-all shadow-md shadow-violet-950/40"
      >
        <Plus class="w-3.5 h-3.5" />
        <span>{t('Import Mods')}</span>
      </button>

      <input
        type="file"
        multiple
        accept=".jar,.zip,.mrpack,.morgpack"
        class="hidden"
        bind:this={fileInputRef}
        onchange={handleFileInputChange}
      />

      <!-- Loader filter -->
      <div class="flex items-center bg-zinc-900 border border-zinc-700/60 rounded-lg p-0.5 text-xs">
        {#each loaders as ldr}
          <button
            onclick={() => (appState.selectedLoader = ldr)}
            class="px-2.5 py-1 rounded-md capitalize transition-colors {appState.selectedLoader === ldr ? 'bg-violet-600 text-white font-medium shadow-sm' : 'text-zinc-400 hover:text-zinc-200'}"
          >
            {ldr === 'all' ? t('All Loaders') : ldr}
          </button>
        {/each}
      </div>

      <!-- MC Version dropdown -->
      <MinecraftVersionSelect bind:value={appState.selectedMcVersion} />

      {#if appState.selectedMcVersion !== 'all' || appState.selectedLoader !== 'all'}
        <label class="inline-flex items-center gap-1.5 text-xs text-zinc-400 cursor-pointer">
          <input type="checkbox" class="accent-violet-600" bind:checked={appState.includeUnknown} />
          {t('include_unknown')}
        </label>
      {/if}

      <!-- Tag filter -->
      {#if appState.allTags.length > 0}
        <select
          bind:value={appState.selectedTag}
          class="bg-zinc-900 border border-zinc-700/60 text-xs text-zinc-300 rounded-lg px-2.5 py-1.5 focus:outline-none focus:border-violet-500"
        >
          <option value="all">{t('All Tags')}</option>
          {#each appState.allTags as tag}
            <option value={tag}>{tag}</option>
          {/each}
        </select>
      {/if}
    </div>

    <!-- Stats -->
    <div class="flex items-center gap-3 text-xs text-zinc-400">
      <div>
        <span>{t('Total')}:</span>
        <span class="font-mono font-semibold text-zinc-200">{appState.libraryMods.length}</span>
      </div>
      <div class="w-1 h-1 rounded-full bg-zinc-600"></div>
      <div>
        <span>{t('Filtered')}:</span>
        <span class="font-mono font-semibold text-violet-400">{visibleMods.length}</span>
      </div>
    </div>
  </div>

  {#if lastPage > 0 && !checking}
    <div class="flex items-center justify-end gap-3 px-5 py-2 text-xs">
      <button onclick={() => changePage(currentPage - 1)} disabled={currentPage === 0}
        class="rounded bg-zinc-800 px-3 py-1 disabled:opacity-40">{t('Previous page')}</button>
      <span>{currentPage + 1} / {lastPage + 1}</span>
      <button onclick={() => changePage(currentPage + 1)} disabled={currentPage === lastPage}
        class="rounded bg-zinc-800 px-3 py-1 disabled:opacity-40">{t('Next page')}</button>
    </div>
  {/if}
  <!-- Table Container -->
  <div class="flex-1 overflow-auto" bind:this={table} aria-busy={checking}>
    {#if checking}
      <p role="status" class="p-6 text-sm text-zinc-400">{t('Checking...')}</p>
    {:else if visibleMods.length === 0}
      <div class="h-full flex flex-col items-center justify-center text-center p-8 text-zinc-400">
        <FileBox class="w-12 h-12 text-zinc-600 mb-3" />
        <h3 class="text-sm font-semibold text-zinc-300 mb-1">{t('No mods found')}</h3>
        <p class="text-xs text-zinc-500 max-w-sm mb-4">
          {appState.searchQuery || appState.selectedLoader !== 'all'
            ? t('Try adjusting your search or filters.')
            : t('Drop .jar files here, click "Import Mods", or install from Modrinth.')}
        </p>
        <div class="flex items-center gap-3">
          <button
            onclick={() => fileInputRef?.click()}
            class="px-4 py-2 rounded-lg bg-zinc-800 hover:bg-zinc-700 border border-zinc-700 text-xs font-semibold text-white transition-all"
          >
            {t('Import Mods')}
          </button>
          <button
            onclick={() => (appState.activeTab = 'modrinth')}
            class="px-4 py-2 rounded-lg bg-violet-600 hover:bg-violet-500 text-xs font-semibold text-white transition-all shadow-md shadow-violet-900/40"
          >
            {t('Browse Modrinth')}
          </button>
        </div>
      </div>
    {:else}
      <table class="w-full text-left border-collapse text-xs">
        <thead class="bg-[#0c0d10] text-zinc-400 border-b border-[#27272a] sticky top-0 z-10 select-none">
          <tr>
            <th class="py-2.5 px-4 w-12 text-center">{t('Status')}</th>
            <th class="py-2.5 px-4">{t('Mod Name')}</th>
            <th class="py-2.5 px-3 w-28">{t('Version')}</th>
            <th class="py-2.5 px-3 w-32">{t('Loaders')}</th>
            <th class="py-2.5 px-3 w-32">{t('Compatibility')}</th>
            <th class="py-2.5 px-3 w-24 text-right">{t('Size')}</th>
            <th class="py-2.5 px-4 w-10"></th>
          </tr>
        </thead>
        <tbody class="divide-y divide-[#27272a]/40 text-zinc-300">
          {#each pageMods as mod (mod.path)}
            {@const isActive = appState.isModActiveInProfile(mod)}
            {@const isSelected = appState.selectedMod?.file_name === mod.file_name}

            <tr
              onclick={() => (appState.selectedMod = mod)}
              oncontextmenu={(e) => handleModContextMenu(e, mod)}
              class="group hover:bg-zinc-800/40 cursor-pointer transition-colors {isSelected ? 'bg-violet-950/20 hover:bg-violet-950/30' : ''}"
            >
              <!-- Enable / Disable Toggle -->
              <td class="py-2.5 px-4 text-center" onclick={(e) => e.stopPropagation()}>
                <input
                  type="checkbox"
                  checked={isActive}
                  onchange={() => appState.toggleModInActiveProfile(mod.sha256 || mod.sha1)}
                  class="w-4 h-4 rounded border-zinc-700 bg-zinc-900 text-violet-600 focus:ring-0 focus:ring-offset-0 cursor-pointer accent-violet-600"
                  title={isActive ? t('Disable in Profile') : t('Enable in Profile')}
                />
              </td>

              <!-- Mod Info & Icon -->
              <td class="py-2.5 px-4">
                <div class="flex items-center gap-3">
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

                  <div class="truncate max-w-xs md:max-w-md">
                    <div class="font-medium text-zinc-100 truncate group-hover:text-violet-300 transition-colors">
                      {mod.metadata.name || mod.file_name}
                    </div>
                    <div class="text-[11px] text-zinc-500 font-mono truncate">
                      {mod.file_name}
                    </div>
                  </div>
                </div>
              </td>

              <!-- Version -->
              <td class="py-2.5 px-3 font-mono text-zinc-300">
                <span class="px-1.5 py-0.5 rounded bg-zinc-900 border border-zinc-800 text-[11px]">
                  {mod.metadata.version || appState.publications[mod.sha1]?.version_number || t('Not detected')}
                </span>
              </td>

              <!-- Loaders -->
              <td class="py-2.5 px-3">
                <div class="flex flex-wrap gap-1">
                  {#each appState.publications[mod.sha1]?.loaders ?? mod.metadata.loaders as ldr}
                    <span class="px-1.5 py-0.5 rounded text-[10px] font-medium bg-zinc-800/80 text-zinc-300 border border-zinc-700/50">
                      {ldr}
                    </span>
                  {:else}
                    <span class="text-zinc-600 text-[11px]">—</span>
                  {/each}
                </div>
              </td>

              <!-- Status Badge -->
              <td class="py-2.5 px-3">
                <CompatibilityBadge report={report(mod)} />
              </td>

              <!-- Size -->
              <td class="py-2.5 px-3 text-right font-mono text-zinc-400 text-[11px]">
                {formatBytes(mod.size)}
              </td>

              <!-- Detail arrow -->
              <td class="py-2.5 px-4 text-zinc-600 group-hover:text-zinc-300 transition-colors">
                <ChevronRight class="w-4 h-4" />
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
  </div>
</div>
