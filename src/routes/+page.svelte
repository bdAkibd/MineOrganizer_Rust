<script lang="ts">
  import { appState } from '$lib/store.svelte';
  import NavigationRail from '$lib/components/NavigationRail.svelte';
  import TopBar from '$lib/components/TopBar.svelte';
  import ModLibraryView from '$lib/components/ModLibraryView.svelte';
  import InstancesView from '$lib/components/InstancesView.svelte';
  import ProfilesView from '$lib/components/ProfilesView.svelte';
  import ModrinthView from '$lib/components/ModrinthView.svelte';
  import DiagnosticsView from '$lib/components/DiagnosticsView.svelte';
  import SettingsView from '$lib/components/SettingsView.svelte';
  import ModDetailDrawer from '$lib/components/ModDetailDrawer.svelte';
  import VirtualizationModal from '$lib/components/VirtualizationModal.svelte';
  import ToastContainer from '$lib/components/ToastContainer.svelte';
  import ContextMenu from '$lib/components/ContextMenu.svelte';

  import { onMount } from 'svelte';
  import { issueText, t } from '$lib/i18n.svelte';
  import { getAppDataDir, openPathInExplorer } from '$lib/api';

  async function openDataFolder() {
    await openPathInExplorer(await getAppDataDir());
  }

  import { versionChecks } from '$lib/versionChecks.svelte';

  const report = versionChecks(() => appState.activeProfile, true,
    () => appState.activeTab === 'mods' || !!appState.selectedMod);

  onMount(() => {
    void appState.init();
    const timer = setInterval(() => void appState.refreshCatalog(), 60 * 60 * 1000);
    return () => clearInterval(timer);
  });
</script>

<svelte:window oncontextmenu={(e) => e.preventDefault()} />

<div class="flex h-screen w-screen overflow-hidden bg-[#09090b] text-zinc-100 font-sans select-none antialiased">
  {#if appState.storageError}
    <section role="alert" class="m-auto max-w-lg p-6 text-sm select-text">
      <h1 class="mb-3 text-base font-semibold">MineOrganizer · user_data.json</h1>
      <p class="break-words text-amber-200">{issueText(appState.storageError)}</p>
      <div class="mt-5 flex gap-4">
        <button class="rounded bg-zinc-700 px-4 py-2" onclick={() => location.reload()}>{t('Retry')}</button>
        <button class="underline" onclick={openDataFolder}>{t('Open folder')}</button>
      </div>
    </section>
  {:else if appState.storageReady}
  <!-- Left Navigation Rail (Vortex Style) -->
  <NavigationRail />

  <!-- Main Application Content Area -->
  <div class="flex-1 flex flex-col min-w-0 h-full relative">
    <!-- Top Action Bar -->
    <TopBar />
    {#if appState.recoveryNotice}
      <div role="status" class="flex items-center gap-4 bg-amber-950 px-5 py-3 text-sm text-amber-100">
        <p class="flex-1 break-all select-text">{issueText(appState.recoveryNotice)}</p>
        <button class="underline" onclick={openDataFolder}>{t('Open folder')}</button>
        <button onclick={() => appState.recoveryNotice = ''}>{t('Close')}</button>
      </div>
    {/if}

    <!-- Active View Content -->
    <main class="flex-1 overflow-hidden relative">
      {#if appState.activeTab === 'mods'}
        <ModLibraryView {report} />
      {:else if appState.activeTab === 'instances'}
        <InstancesView />
      {:else if appState.activeTab === 'profiles'}
        <ProfilesView />
      {:else if appState.activeTab === 'modrinth'}
        <ModrinthView />
      {:else if appState.activeTab === 'diagnostics'}
        <DiagnosticsView />
      {:else if appState.activeTab === 'settings'}
        <SettingsView />
      {/if}
    </main>

    <!-- Slide-over Drawer for Mod Details -->
    <ModDetailDrawer {report} />

    <!-- Virtualization Preview & Confirmation Dialog -->
    <VirtualizationModal />

    <!-- Notification Toasts -->
    <ToastContainer />

    <!-- Custom Right-Click Context Menu -->
    <ContextMenu />
  </div>
  {/if}
</div>
