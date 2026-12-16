<script lang="ts">
  import { appState } from '$lib/store.svelte';
  import { t, issueText } from '$lib/i18n.svelte';
  import { applyProfile } from '$lib/api';
  import type { VirtualizationAction } from '$lib/types';
  import {
    Play,
    X,
    AlertTriangle,
    Layers,
    PlusCircle,
    CheckCircle2,
    Trash2,
  } from '@lucide/svelte';

  const plan = $derived(appState.virtualizationPlan);
  let isApplying = $state(false);

  const newActions = $derived<VirtualizationAction[]>(
    plan?.actions.filter((a) => a.action === 'Create link') || []
  );
  const removeActions = $derived<VirtualizationAction[]>(
    plan?.actions.filter((a) => a.action === 'Remove link') || []
  );
  const issueActions = $derived<VirtualizationAction[]>(
    plan?.actions.filter((a) => a.action === 'Conflict' || a.action === 'Not in library') || []
  );
  const existingActions = $derived<VirtualizationAction[]>(
    plan?.actions.filter(
      (a) => a.action === 'Keep link' || a.action === 'Keep external file' || a.action === 'No changes'
    ) || []
  );

  async function handleToggleAddOnlyNew() {
    const prof = appState.virtualizationProfile || appState.activeProfile;
    if (!prof) return;
    await appState.openVirtualizationPreview(prof, !appState.virtualizationAddOnlyNew, plan?.mods_dir);
  }

  async function handleConfirmApply() {
    if (!plan?.can_apply || !appState.deployment || isApplying) return;

    isApplying = true;
    try {
      const res = await applyProfile(appState.deployment, plan.revision);
      if (res.success) {
        appState.showToast(t('profile_applied'), 'success');
        appState.virtualizationModalOpen = false;
        await appState.refreshInstances();
      } else {
        appState.showToast(res.message, 'error');
      }
    } catch (e: any) {
      appState.showToast(issueText(String(e?.message || e)), 'error');
    } finally {
      isApplying = false;
    }
  }

  function getActionBadge(action: string) {
    switch (action) {
      case 'Create link':
        return { label: 'Create link', color: 'bg-emerald-500/10 text-emerald-400 border-emerald-500/30' };
      case 'Remove link':
        return { label: 'Remove link', color: 'bg-rose-500/10 text-rose-400 border-rose-500/30' };
      case 'Conflict':
        return { label: 'Conflict', color: 'bg-amber-500/10 text-amber-400 border-amber-500/30' };
      case 'Not in library':
        return { label: 'Not in library', color: 'bg-amber-500/10 text-amber-400 border-amber-500/30' };
      case 'Keep link':
        return { label: 'Keep link', color: 'bg-zinc-800 text-zinc-400 border-zinc-700' };
      case 'Keep external file':
        return { label: 'Keep external file', color: 'bg-zinc-800 text-zinc-400 border-zinc-700' };
      default:
        return { label: action, color: 'bg-zinc-800 text-zinc-400 border-zinc-700' };
    }
  }
</script>

{#if appState.virtualizationModalOpen}
  <div class="fixed inset-0 bg-black/70 backdrop-blur-xs z-50 flex items-center justify-center p-4">
    <div class="bg-[#121316] border border-zinc-700 rounded-2xl max-w-xl w-full flex flex-col max-h-[85vh] shadow-2xl text-xs text-zinc-300 overflow-hidden">
      <!-- Header -->
      <div class="px-6 py-4 border-b border-zinc-800 flex items-center justify-between shrink-0 bg-[#0c0d10]/50">
        <div class="truncate mr-3">
          <h3 class="text-sm font-bold text-zinc-100 flex items-center gap-2">
            <Layers class="w-4 h-4 text-violet-400 shrink-0" />
            <span>{t('Deploy Profile: Virtualization Preview')}</span>
          </h3>
          <p class="text-[11px] text-zinc-400 mt-0.5 break-all whitespace-normal">
            {plan?.profile_name || t('Active Profile')} &rarr; {plan?.mods_dir || plan?.instance_path || ''}
          </p>
        </div>

        <button
          onclick={() => (appState.virtualizationModalOpen = false)}
          class="p-1.5 rounded-lg text-zinc-400 hover:text-zinc-200 hover:bg-zinc-800 transition-colors shrink-0"
        >
          <X class="w-4 h-4" />
        </button>
      </div>

      <!-- Incremental Mode Toggle -->
      <div class="px-6 py-3 border-b border-zinc-800/70 bg-zinc-900/40 flex items-center justify-between gap-4 shrink-0">
        <label class="flex items-start gap-2.5 cursor-pointer select-none">
          <input
            type="checkbox"
            checked={appState.virtualizationAddOnlyNew}
            disabled={appState.virtualizationLoading || isApplying}
            onchange={handleToggleAddOnlyNew}
            class="mt-0.5 w-4 h-4 rounded border-zinc-700 bg-zinc-900 text-violet-600 focus:ring-0 accent-violet-600 cursor-pointer"
          />
          <div>
            <div class="font-semibold text-zinc-200 text-xs">
              {t('Add only new mods (keep existing)')}
            </div>
            <div class="text-[11px] text-zinc-400">
              {t('Deploy only missing mods without removing or redeploying mods already in mods/.')}
            </div>
          </div>
        </label>
      </div>

      <!-- Plan Body -->
      <div class="flex-1 overflow-y-auto p-6 space-y-4">
        {#if appState.virtualizationLoading}
          <div class="h-48 flex items-center justify-center text-zinc-400">
            {t('Analyzing filesystem differences...')}
          </div>
        {:else if plan}
          {#if plan.choices.length > 1}
            <fieldset class="space-y-2 break-all">
              <legend class="text-zinc-200 font-semibold">{t('choose_mods_dir')}</legend>
              {#each plan.choices as path}
                <label class="flex items-start gap-2 p-2 rounded-lg bg-zinc-900 cursor-pointer">
                  <input type="radio" name="destination" class="accent-violet-500" checked={path === plan.mods_dir}
                    disabled={isApplying}
                    onchange={() => appState.virtualizationProfile &&
                      appState.openVirtualizationPreview(appState.virtualizationProfile, appState.virtualizationAddOnlyNew, path)} />
                  <span>{path}</span>
                </label>
              {/each}
            </fieldset>
          {/if}
          {#if plan.warnings.length}
            <details class="rounded-xl border border-amber-500/30 p-3 text-amber-200">
              <summary class="cursor-pointer">{t('Warnings found: ')} {plan.warnings.length}</summary>
              {#each plan.warnings as warning}
                <p class="mt-1 break-all">{issueText(warning)}</p>
              {/each}
            </details>
          {/if}
          <!-- Warnings / Errors -->
          {#if plan.errors.length > 0}
            <div class="p-3.5 rounded-xl bg-amber-500/10 border border-amber-500/30 text-amber-300 space-y-1">
              <div class="font-bold flex items-center gap-1.5 text-xs">
                <AlertTriangle class="w-4 h-4" />
                <span>{t('Action Required')}</span>
              </div>
              <ul class="list-disc list-inside space-y-0.5 text-[11px] text-amber-200/80">
                {#each plan.errors as err}
                  <li class="break-all">{issueText(err)}</li>
                {/each}
              </ul>
            </div>
          {/if}

          <!-- Summary Pills -->
          <div class="flex flex-wrap items-center gap-2 text-[11px]">
            <span class="px-2.5 py-1 rounded-lg bg-emerald-500/10 border border-emerald-500/25 text-emerald-300 font-medium">
              {t('New mods to deploy')}: <strong class="font-mono">{newActions.length}</strong>
            </span>
            <span class="px-2.5 py-1 rounded-lg bg-zinc-800/80 border border-zinc-700/70 text-zinc-300 font-medium">
              {t('Already in mods/')}: <strong class="font-mono">{existingActions.filter((a) => a.action !== 'No changes').length}</strong>
            </span>
            {#if removeActions.length > 0}
              <span class="px-2.5 py-1 rounded-lg bg-rose-500/10 border border-rose-500/25 text-rose-300 font-medium">
                {t('To remove')}: <strong class="font-mono">{removeActions.length}</strong>
              </span>
            {/if}
          </div>

          <!-- Grouped Actions -->
          <div class="space-y-3">
            {#if newActions.length > 0}
              <div class="space-y-1.5">
                <div class="font-semibold text-emerald-400 uppercase tracking-wider text-[11px] flex items-center gap-1.5">
                  <PlusCircle class="w-3.5 h-3.5" />
                  <span>{t('New mods to deploy')} ({newActions.length})</span>
                </div>
                <div class="border border-emerald-500/25 rounded-xl divide-y divide-zinc-800/80 max-h-44 overflow-y-auto bg-emerald-950/10">
                  {#each newActions as act}
                    {@const badge = getActionBadge(act.action)}
                    <div class="p-2.5 flex items-center justify-between gap-3 text-xs">
                      <div class="truncate">
                        <div class="font-medium text-zinc-100 truncate">{act.filename}</div>
                        <div class="text-[10px] text-zinc-500 truncate">{act.details}</div>
                      </div>
                      <span class="inline-flex items-center px-2 py-0.5 rounded-md text-[10px] font-semibold border {badge.color} shrink-0">
                        {t(badge.label)}
                      </span>
                    </div>
                  {/each}
                </div>
              </div>
            {/if}

            {#if removeActions.length > 0}
              <div class="space-y-1.5">
                <div class="font-semibold text-rose-400 uppercase tracking-wider text-[11px] flex items-center gap-1.5">
                  <Trash2 class="w-3.5 h-3.5" />
                  <span>{t('To remove')} ({removeActions.length})</span>
                </div>
                <div class="border border-rose-500/25 rounded-xl divide-y divide-zinc-800/80 max-h-40 overflow-y-auto bg-rose-950/10">
                  {#each removeActions as act}
                    {@const badge = getActionBadge(act.action)}
                    <div class="p-2.5 flex items-center justify-between gap-3 text-xs">
                      <div class="truncate">
                        <div class="font-medium text-zinc-200 truncate">{act.filename}</div>
                        <div class="text-[10px] text-zinc-500 truncate">{t(act.details)}</div>
                      </div>
                      <span class="inline-flex items-center px-2 py-0.5 rounded-md text-[10px] font-semibold border {badge.color} shrink-0">
                        {t(badge.label)}
                      </span>
                    </div>
                  {/each}
                </div>
              </div>
            {/if}

            {#if issueActions.length > 0}
              <div class="space-y-1.5">
                <div class="font-semibold text-amber-400 uppercase tracking-wider text-[11px] flex items-center gap-1.5">
                  <AlertTriangle class="w-3.5 h-3.5" />
                  <span>{t('Conflicts & Missing')} ({issueActions.length})</span>
                </div>
                <div class="border border-amber-500/25 rounded-xl divide-y divide-zinc-800/80 max-h-40 overflow-y-auto bg-amber-950/10">
                  {#each issueActions as act}
                    {@const badge = getActionBadge(act.action)}
                    <div class="p-2.5 flex items-center justify-between gap-3 text-xs">
                      <div class="truncate">
                        <div class="font-medium text-zinc-200 truncate">{act.filename}</div>
                        <div class="text-[10px] text-zinc-400 truncate">{t(act.details)}</div>
                      </div>
                      <span class="inline-flex items-center px-2 py-0.5 rounded-md text-[10px] font-semibold border {badge.color} shrink-0">
                        {t(badge.label)}
                      </span>
                    </div>
                  {/each}
                </div>
              </div>
            {/if}

            {#if existingActions.length > 0}
              <div class="space-y-1.5">
                <div class="font-semibold text-zinc-400 uppercase tracking-wider text-[11px] flex items-center gap-1.5">
                  <CheckCircle2 class="w-3.5 h-3.5" />
                  <span>{t('Already in mods/')} ({existingActions.length})</span>
                </div>
                <div class="border border-zinc-800 rounded-xl divide-y divide-zinc-800/80 max-h-48 overflow-y-auto bg-zinc-900/40">
                  {#each existingActions as act}
                    {@const badge = getActionBadge(act.action)}
                    <div class="p-2.5 flex items-center justify-between gap-3 text-xs">
                      <div class="truncate">
                        <div class="font-medium text-zinc-300 truncate">{act.filename}</div>
                        <div class="text-[10px] text-zinc-500 truncate">{t(act.details)}</div>
                      </div>
                      <span class="inline-flex items-center px-2 py-0.5 rounded-md text-[10px] font-semibold border {badge.color} shrink-0">
                        {t(badge.label)}
                      </span>
                    </div>
                  {/each}
                </div>
              </div>
            {/if}
          </div>
        {/if}
      </div>

      <!-- Footer -->
      <div class="px-6 py-4 border-t border-zinc-800 flex items-center justify-between shrink-0 bg-[#0c0d10]/50">
        <div class="text-[11px] text-zinc-500">
          {t('Changes are recorded and can be undone at any time.')}
        </div>

        <div class="flex items-center gap-2">
          <button
            onclick={() => (appState.virtualizationModalOpen = false)}
            class="px-4 py-2 rounded-lg text-zinc-400 hover:text-zinc-200 transition-colors"
          >
            {t('Cancel')}
          </button>
          <button
            onclick={handleConfirmApply}
            disabled={!plan?.can_apply || isApplying || appState.virtualizationLoading}
            class="flex items-center gap-2 px-4 py-2 bg-gradient-to-r from-violet-600 to-indigo-600 hover:from-violet-500 hover:to-indigo-500 disabled:opacity-50 disabled:cursor-not-allowed text-white font-semibold rounded-lg transition-all shadow-lg shadow-violet-900/40"
          >
            <Play class="w-3.5 h-3.5 fill-current" />
            <span>
              {isApplying
                ? t('Applying...')
                : appState.virtualizationAddOnlyNew
                  ? t('Deploy New Mods')
                  : t('Confirm & Deploy')}
            </span>
          </button>
        </div>
      </div>
    </div>
  </div>
{/if}
