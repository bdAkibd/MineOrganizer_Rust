import { StorageSession } from './storageSession';
import { invoke } from '@tauri-apps/api/core';
import type { MinecraftCatalog } from './minecraftVersions';
import type {
  AppSettings,
  CrashAnalysis,
  DeployedModsInfo,
  Instance,
  InstanceAssets,
  ModFile,
  CompatibilityContext, CompatibilityInput, CompatibilityReport, Publication,
  ModpackExportReport,
  ModpackImportResult,
  ModpackInspectResult,
  ModrinthConnectivityStatus,
  ModrinthSearchResponse,
  ModrinthSearchResult,
  ModrinthVersion,
  ModUpdateInfo, UpdateChannel,
  Profile,
  SaveItem,
  AssetItem,
  UserDataStore,
  VirtualizationPlan,
  VirtualizationResult,
} from './types';

// ============================================================================
// Instances
// ============================================================================

export async function getDefaultCandidatePaths(): Promise<string[]> {
  return invoke<string[]>('get_default_candidate_paths');
}

export async function getDefaultPrismPath(): Promise<string | null> {
  return invoke<string | null>('get_default_prism_path');
}

export async function scanAllInstances(
  prismPath?: string | null,
  customPaths: string[] = []
): Promise<Instance[]> {
  return invoke<Instance[]>('scan_all_instances', {
    prismPath: prismPath || null,
    customPaths,
  });
}

export async function discoverInstanceEnvironments(path: string): Promise<Instance[]> {
  return invoke<Instance[]>('discover_instance_environments', { path });
}

export async function scanSingleDirectory(
  path: string,
  launcherOverride?: string | null
): Promise<Instance> {
  return invoke<Instance>('scan_single_directory', {
    path,
    launcherOverride: launcherOverride || null,
  });
}

// ============================================================================
// Library
// ============================================================================

export async function scanLibraryMods(dirPath: string): Promise<ModFile[]> {
  return invoke<ModFile[]>('scan_library_mods', { dirPath });
}

export async function parseSingleMod(filePath: string): Promise<ModFile> {
  return invoke<ModFile>('parse_single_mod', { filePath });
}

export async function importFilesToLibrary(
  sourcePaths: string[],
  libraryDir: string
): Promise<ModpackImportResult> {
  return invoke<ModpackImportResult>('import_files_to_library_cmd', {
    sourcePaths,
    libraryDir,
  });
}

export async function saveBinaryToLibrary(
  fileName: string,
  bytes: number[] | Uint8Array,
  libraryDir: string
): Promise<ModpackImportResult> {
  return invoke<ModpackImportResult>('save_binary_to_library_cmd', {
    fileName,
    bytes: Array.from(bytes),
    libraryDir,
  });
}

export async function deleteModFile(filePath: string): Promise<boolean> {
  return invoke<boolean>('delete_mod_file_cmd', { filePath });
}

// ============================================================================
// Virtualization
// ============================================================================

export interface Deployment {
  instancePath: string;
  profileName: string;
  desiredHashes: string[];
  libraryDir: string;
  mcVersion: string | null;
  loader: string | null;
  loaderVersion?: string | null;
  addOnlyNew: boolean;
  destination?: string | null;
}

export function previewProfile(deployment: Deployment) {
  return invoke<VirtualizationPlan>('preview_profile_cmd', { deployment });
}

export function applyProfile(deployment: Deployment, revision: string, backupDir?: string) {
  return invoke<VirtualizationResult>('apply_profile_cmd', { deployment, revision, backupDir });
}

export async function getDeployedModsInfo(
  instancePath: string,
  mcVersion?: string | null,
  loader?: string | null
): Promise<DeployedModsInfo> {
  return invoke<DeployedModsInfo>('get_deployed_mods_info_cmd', {
    instancePath,
    mcVersion: mcVersion || null,
    loader: loader || null,
  });
}

export async function rollbackLast(
  backupDir?: string | null,
  libraryDir?: string | null
): Promise<string> {
  return invoke<string>('rollback_last_cmd', {
    backupDir: backupDir || null,
    libraryDir: libraryDir || null,
  });
}

// ============================================================================
// Diagnostics & Logs
// ============================================================================

export async function listInstanceLogFiles(instancePath: string): Promise<[string, string][]> {
  return invoke<[string, string][]>('list_instance_log_files', { instancePath });
}

export async function readLogFileContent(filePath: string, maxBytes?: number | null): Promise<string> {
  return invoke<string>('read_log_file_content', {
    filePath,
    maxBytes: maxBytes || null,
  });
}

export async function analyzeCrashLogs(
  instancePath: string,
  knownModNames?: string[] | null
): Promise<CrashAnalysis | null> {
  return invoke<CrashAnalysis | null>('analyze_crash_logs', {
    instancePath,
    knownModNames: knownModNames || null,
  });
}

export async function analyzeRawLog(
  content: string,
  filePath: string,
  fileType: string,
  knownModNames?: string[] | null
): Promise<CrashAnalysis> {
  return invoke<CrashAnalysis>('analyze_raw_log', {
    content,
    filePath,
    fileType,
    knownModNames: knownModNames || null,
  });
}

// ============================================================================
// Modrinth Network Client
// ============================================================================

export function isNetworkError(error: unknown): boolean {
  const msg = (error instanceof Error ? error.message : String(error || '')).toUpperCase();
  return (
    msg.includes('[NETWORK_OFFLINE]') ||
    msg.includes('[NETWORK_TIMEOUT]') ||
    msg.includes('NETWORK UNREACHABLE') ||
    msg.includes('TIMED OUT') ||
    msg.includes('FAILED TO FETCH') ||
    msg.includes('DNS ERROR')
  );
}

export async function checkModrinthConnection(): Promise<ModrinthConnectivityStatus> {
  return invoke<ModrinthConnectivityStatus>('check_modrinth_connection_cmd');
}

export async function searchModrinth(
  query: string,
  loader: string = '',
  minecraftVersion: string = '',
  limit: number = 24,
  offset: number = 0
): Promise<ModrinthSearchResponse> {
  return invoke<ModrinthSearchResponse>('search_modrinth_cmd', {
    query,
    loader,
    minecraftVersion,
    limit,
    offset,
  });
}

export async function getProjectVersions(
  projectIdOrSlug: string,
  loader: string = '',
  minecraftVersion: string = ''
): Promise<ModrinthVersion[]> {
  return invoke<ModrinthVersion[]>('get_project_versions_cmd', {
    projectIdOrSlug,
    loader,
    minecraftVersion,
  });
}

export async function downloadModrinthFile(
  version: ModrinthVersion,
  filename: string,
  destinationDir: string
): Promise<string> {
  return invoke<string>('download_modrinth_file_cmd', {
    version,
    filename,
    destinationDir,
  });
}

export async function checkModUpdates(
  fileHashes: string[],
  loader: string,
  minecraftVersion: string,
  channel: UpdateChannel
): Promise<ModUpdateInfo[]> {
  return invoke<ModUpdateInfo[]>('check_mod_updates_cmd', {
    fileHashes,
    channel,
    loader,
    minecraftVersion,
  });
}

// ============================================================================
// Modpacks
// ============================================================================

export async function inspectModpack(archivePath: string): Promise<ModpackInspectResult> {
  return invoke<ModpackInspectResult>('inspect_modpack_cmd', { archivePath });
}

export async function exportModpack(
  profileId: string,
  libraryDir: string,
  outputPath: string,
  includeConfigs: boolean = true,
  includeResourcepacks: boolean = true,
  includeShaderpacks: boolean = true,
  includeSaves: boolean = false,
  selectedSaves?: string[] | null
): Promise<ModpackExportReport> {
  return invoke<ModpackExportReport>('export_modpack_cmd', {
    profileId,
    libraryDir,
    outputPath,
    options: {
      include_configs: includeConfigs,
      include_resourcepacks: includeResourcepacks,
      include_shaderpacks: includeShaderpacks,
      include_saves: includeSaves,
      selected_saves: selectedSaves ?? null,
    },
  });
}

export async function listInstanceAssets(instancePath: string): Promise<InstanceAssets> {
  return invoke<InstanceAssets>('list_instance_assets_cmd', { instancePath });
}

export async function importModpack(
  archivePath: string,
  libraryDir: string,
  targetInstancePath?: string | null
): Promise<ModpackImportResult> {
  return invoke<ModpackImportResult>('import_modpack_cmd', {
    archivePath,
    libraryDir,
    targetInstancePath: targetInstancePath || null,
  });
}

// ============================================================================
// User Data & Profiles
// ============================================================================

interface StorageSnapshot {
  data: UserDataStore;
  revision: string;
  status: 'ready' | 'first_run' | 'recovered_missing' | 'recovered_corrupt';
  preserved_path: string | null;
}

let session: StorageSession | undefined;

export async function loadUserData() {
  const snapshot = await invoke<StorageSnapshot>('load_user_data_cmd');
  session = new StorageSession(snapshot.revision);
  return snapshot;
}

async function save<T>(command: string, args: Record<string, unknown>) {
  if (!session) throw new Error('data_access');
  return session.save<T>(revision =>
    invoke<{ value: T; revision: string }>(command, { ...args, revision }));
}

export const saveProfileItem = (profile: Profile) =>
  save<Profile>('save_profile_cmd', { profile });

export const deleteProfileItem = (profileId: string) =>
  save<boolean>('delete_profile_cmd', { profileId });

export const saveAppSettings = (settings: AppSettings) =>
  save<void>('save_settings_cmd', { settings });

export const setModTags = (sha256: string, tags: string[]) =>
  save<void>('set_mod_tags_cmd', { sha256, tags });

export const setActiveProfileItem = (profileId: string | null) =>
  save<void>('set_active_profile_cmd', { profileId });

export async function getAppDataDir(): Promise<string> {
  return invoke<string>('get_app_data_dir_cmd');
}

export async function openPathInExplorer(path: string): Promise<boolean> {
  return invoke<boolean>('open_path_in_explorer_cmd', { path });
}

// ============================================================================
// User Manual
// ============================================================================

export async function getUserManual(locale?: string | null): Promise<string> {
  return invoke<string>('get_user_manual_cmd', { locale: locale || null });
}

export const loadMinecraftVersions = () => invoke<MinecraftCatalog>('load_minecraft_versions');
export const refreshMinecraftVersions = (force: boolean) =>
  invoke<MinecraftCatalog | null>('refresh_minecraft_versions', { force });
export const lookupPublications = (hashes: string[], online: boolean, force: boolean) =>
  invoke<{ publications: Record<string, Publication>; error: string | null }>(
    'lookup_publications', { hashes, online, force });
export const setMinecraftOverride = (hash: string, versions: string[]) =>
  save<void>('set_minecraft_override', { hash, versions });
export const checkLibraryCompatibility = (items: CompatibilityInput[], context: CompatibilityContext) =>
  invoke<CompatibilityReport[]>('check_library_compatibility', { items, context });
