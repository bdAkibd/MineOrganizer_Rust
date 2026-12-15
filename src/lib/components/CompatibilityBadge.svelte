<script lang="ts">
  import { AlertTriangle, CheckCircle2, HelpCircle, Server, XCircle } from '@lucide/svelte';
  import { t } from '$lib/i18n.svelte';
  import type { CompatibilityReport, CompatibilityStatus } from '$lib/types';

  let { report, expanded = false }: { report?: CompatibilityReport; expanded?: boolean } = $props();
  const labels: Record<CompatibilityStatus, string> = {
    supported: 'author_support', likely: 'Likely compatible', incompatible: 'Incompatible',
    unknown: 'insufficient_data', missing: 'missing_mods', dependency_version: 'dependency_version',
    wrong_loader: 'wrong_loader', conflict: 'mod_conflict', plugin: 'Server plugin', damaged: 'damaged_file',
  };
  const status = $derived(report?.status ?? 'unknown');
  const positive = $derived(status === 'supported' || status === 'likely');
  const warning = $derived(status === 'missing' || status === 'dependency_version' || !!report?.warnings.length);
  const Icon = $derived(warning ? AlertTriangle : positive ? CheckCircle2 :
    status === 'plugin' ? Server : status === 'unknown' ? HelpCircle : XCircle);
  const color = $derived(warning ? 'bg-amber-500/10 text-amber-400 border-amber-500/30'
    : positive ? 'bg-emerald-500/10 text-emerald-400 border-emerald-500/30'
    : status === 'plugin' ? 'bg-blue-500/10 text-blue-400 border-blue-500/30'
    : status === 'unknown' ? 'bg-zinc-800 text-zinc-400 border-zinc-700'
    : 'bg-rose-500/10 text-rose-400 border-rose-500/30');
  const sources = { manual: 'manual_versions', modrinth: 'Modrinth', jar: 'JAR',
    filename: 'Inferred from filename', profile: 'Profile', none_known: 'Unknown' };
  const reason = $derived(report ? [
    [t(report.reason), report.detail].filter(Boolean).join(' · '),
    t('Source') + ' · ' + t(sources[report.source]),
    ...report.warnings.map(key => t(key)),
  ].join('\n') : t('Unknown'));
</script>

<span title={reason} class="inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[10px] font-medium border {color}">
  <Icon class="w-3 h-3 shrink-0" />
  {t(labels[status])}
</span>
{#if expanded}
  <p class="mt-1 text-[11px] leading-relaxed text-zinc-400 whitespace-pre-line break-words">{reason}</p>
{/if}
