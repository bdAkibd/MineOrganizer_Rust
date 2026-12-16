import { bundledCatalog, detectedVersion, latestRelease, searchVersion, type MinecraftCatalog } from './minecraftVersions';
import { LatestRequest } from './modrinthSelection';
import * as api from './api';
import { i18n } from './i18n.svelte';
import type {
  AppSettings,
  Instance,
  ModFile,
  ModrinthSearchResult,
  Profile, Publication,
  UserDataStore,
  VirtualizationPlan,
} from './types';

export interface Toast {
  id: string;
  message: string;
  type: 'success' | 'error' | 'info';
}

class AppState {
  activeTab = $state<'mods' | 'instances' | 'profiles' | 'modrinth' | 'diagnostics' | 'settings'>('mods');
  isLoading = $state<boolean>(false);
  instances = $state<Instance[]>([]);
  libraryMods = $state<ModFile[]>([]);
  userData = $state<UserDataStore>({
    version: 1,
    active_profile_id: null,
    mod_tags: {},
    minecraft_version_overrides: {},
    profiles: [],
    settings: {
      locale: 'en',
      prism_data_dir: null,
      library_dir: null,
      custom_game_dirs: [],
      close_launcher_on_apply: false,
      modrinth_lookup: true,
    },
  });

  publications = $state.raw<Record<string, Publication>>({});
  lookupBusy = $state(false);
  lookupError = $state<string | null>(null);
  includeUnknown = $state(false);
  private lookupId = 0;
  private scanId = 0;

  async resolvePublications(force = false) {
    const id = ++this.lookupId;
    const hashes = [...new Set(this.libraryMods.map(m => m.sha1))];
    this.lookupBusy = true;
    this.lookupError = null;
    try {
      if (!hashes.length) {
        this.publications = {};
        return;
      }
      const cached = await api.lookupPublications(hashes, false, false);
      if (id !== this.lookupId) return;
      this.publications = cached.publications;
      if (!this.userData.settings.modrinth_lookup) return;
      const result = await api.lookupPublications(hashes, true, force);
      if (id !== this.lookupId) return;
      this.publications = result.publications;
      this.lookupError = result.error;
    } catch (e) {
      if (id === this.lookupId) this.lookupError = 'lookup_failed';
      console.warn('Publication lookup failed', e);
    } finally {
      if (id === this.lookupId) this.lookupBusy = false;
    }
  }

  async setVersionOverride(hash: string, versions: string[]) {
    try {
      await api.setMinecraftOverride(hash, versions);
      if (versions.length) this.userData.minecraft_version_overrides[hash] = versions;
      else delete this.userData.minecraft_version_overrides[hash];
    } catch (e) {
      if (e === 'invalid_override') this.showToast(i18n.t('override_failed'), 'error');
      else this.storageFailure(e);
    }
  }

  // Selection
  selectedMod = $state<ModFile | null>(null);
  selectedInstance = $state<Instance | null>(null);

  // Filters
  searchQuery = $state<string>('');
  selectedLoader = $state<string>('all');
  selectedMcVersion = $state<string>('all');
  selectedTag = $state<string>('all');

  // Virtualization Dialog
  virtualizationModalOpen = $state<boolean>(false);
  virtualizationPlan = $state<VirtualizationPlan | null>(null);
  virtualizationLoading = $state<boolean>(false);
  virtualizationProfile = $state<Profile | null>(null);
  virtualizationAddOnlyNew = $state<boolean>(false);

  // Modrinth Browser Session State (persists across tab switches)
  modrinthQuery = $state<string>('');
  readonly searches = new LatestRequest();
  explicitModrinthLoader = $state<string | null>(null);
  modrinthLoader = $derived.by(() => {
    const loader = this.profileLoader(this.activeProfile)?.toLowerCase();
    return this.explicitModrinthLoader ?? (loader && ['fabric', 'forge', 'quilt', 'neoforge'].includes(loader) ? loader : 'fabric');
  });
  catalog = $state.raw<MinecraftCatalog>(bundledCatalog);
  catalogBusy = $state(false);
  catalogFailed = $state(false);
  catalogCached = $state(false);
  explicitModrinthVersion = $state<string | null>(null);
  lastSearchFilters = $state<string | null>(null);
  catalogVersions = $derived([...this.catalog.versions].sort(
    (a, b) => Date.parse(b.date) - Date.parse(a.date)
  ));
  latestRelease = $derived(latestRelease(this.catalog.versions));
  modrinthVersion = $derived.by(() => searchVersion(
    this.explicitModrinthVersion, this.profileVersion(this.activeProfile), this.latestRelease
  ));

  private linkedInstance(profile: Profile) {
    return this.instances.find(i => i.id === profile.instance_id) ??
      this.instances.find(i => i.path === profile.instance_path);
  }

  profileVersion(profile: Profile | null) {
    if (!profile) return null;
    return detectedVersion(profile.minecraft_version) ?? detectedVersion(this.linkedInstance(profile)?.minecraft_version);
  }

  profileLoader(profile: Profile | null) {
    if (!profile) return null;
    const loader = detectedVersion(profile.loader);
    return loader && loader !== 'Mixed' ? loader : detectedVersion(this.linkedInstance(profile)?.loader);
  }

  async loadCatalog() {
    this.catalogBusy = true;
    try {
      this.catalog = await api.loadMinecraftVersions();
      this.catalogCached = this.catalog.source !== 'bundled';
    } catch (error) {
      console.warn('Could not read Minecraft cache', error);
    } finally {
      this.catalogBusy = false;
    }
    void this.refreshCatalog();
  }

  async refreshCatalog(force = false) {
    if (this.catalogBusy) return;
    this.catalogBusy = true;
    try {
      const updated = await api.refreshMinecraftVersions(force);
      if (updated) {
        this.catalog = updated;
        this.catalogCached = false;
        this.catalogFailed = false;
      }
    } catch (error) {
      this.catalogFailed = true;
      this.catalogCached = this.catalog.source !== 'bundled';
      console.warn('Minecraft catalog refresh failed', error);
    } finally {
      this.catalogBusy = false;
    }
  }

  modrinthResults = $state<ModrinthSearchResult[]>([]);
  modrinthTotalHits = $state<number>(0);
  modrinthPage = $state<number>(1);
  modrinthInitialized = $state<boolean>(false);
  modrinthIsSearching = $state<boolean>(false);
  modrinthIsOffline = $state<boolean>(false);
  modrinthError = $state<string | null>(null);

  // Notifications
  toasts = $state<Toast[]>([]);

  // Computed
  activeProfile = $derived.by<Profile | null>(() => {
    if (!this.userData.active_profile_id) {
      return this.userData.profiles[0] || null;
    }
    return this.userData.profiles.find((p) => p.id === this.userData.active_profile_id) || this.userData.profiles[0] || null;
  });

  filteredMods = $derived.by<ModFile[]>(() => {
    return this.libraryMods.filter((mod) => {
      // Search text
      if (this.searchQuery.trim()) {
        const q = this.searchQuery.toLowerCase();
        const matchesName = mod.file_name.toLowerCase().includes(q) || mod.metadata.name.toLowerCase().includes(q);
        const matchesId = mod.metadata.id.toLowerCase().includes(q);
        const matchesDesc = mod.metadata.description?.toLowerCase().includes(q) || false;
        if (!matchesName && !matchesId && !matchesDesc) {
          return false;
        }
      }

      // Tag
      if (this.selectedTag !== 'all') {
        const hash = mod.sha256 || mod.sha1;
        const tags = this.userData.mod_tags[hash] || [];
        if (!tags.includes(this.selectedTag)) {
          return false;
        }
      }

      return true;
    });
  });

  allTags = $derived.by<string[]>(() => {
    const set = new Set<string>();
    for (const tags of Object.values(this.userData.mod_tags)) {
      for (const t of tags) {
        set.add(t);
      }
    }
    return Array.from(set).sort();
  });

  showToast(message: string, type: 'success' | 'error' | 'info' = 'info') {
    const id = Math.random().toString(36).substring(2, 9);
    this.toasts = [...this.toasts, { id, message, type }];
    setTimeout(() => {
      this.toasts = this.toasts.filter((t) => t.id !== id);
    }, 4500);
  }

  storageError = $state('');
  recoveryNotice = $state('');
  storageReady = $state(false);

  private storageFailure(error: unknown) {
    const message = error instanceof Error ? error.message : String(error);
    if (!this.storageError) {
      this.storageError = message.startsWith('data_') ? message : 'data_write|' + message;
    }
  }

  async init() {
    this.isLoading = true;
    try {
      // 1. Load User Data
      const [snapshot] = await Promise.all([api.loadUserData(), this.loadCatalog()]);
      const { data, status, preserved_path } = snapshot;
      if (status.startsWith('recovered_')) {
        this.recoveryNotice = [status, preserved_path].filter(Boolean).join('|');
      }
      this.storageReady = true;
      this.userData = data;

      // Sync language with store setting if set
      if (data.settings.locale) {
        i18n.setLocale(data.settings.locale);
      }

      // 2. Scan instances
      await this.refreshInstances();

      // 3. Scan library mods
      await this.refreshLibraryMods();
    } catch (e: any) {
      this.storageFailure(e);
    } finally {
      this.isLoading = false;
    }
  }

  async refreshInstances() {
    try {
      const prismPath = this.userData.settings.prism_data_dir || null;
      const customPaths = this.userData.settings.custom_game_dirs || [];
      const insts = await api.scanAllInstances(prismPath, customPaths);
      this.instances = insts;

      if (!this.selectedInstance && insts.length > 0) {
        this.selectedInstance = insts[0];
      }
    } catch (e: any) {
      this.showToast(`Failed to scan instances: ${e?.message || e}`, 'error');
    }
  }

  async refreshLibraryMods() {
    const id = ++this.scanId;
    try {
      const libDir = this.userData.settings.library_dir || './mods_library';
      const mods = await api.scanLibraryMods(libDir);
      if (id !== this.scanId) return;
      this.libraryMods = mods;
      if (this.selectedMod) {
        this.selectedMod = mods.find(m => m.sha1 === this.selectedMod?.sha1) ?? null;
      }
      void this.resolvePublications();
    } catch (e: any) {
      console.warn('Library scan warning:', e);
    }
  }

  private toggles = Promise.resolve();

  toggleModInActiveProfile(hash: string) {
    const profileId = this.activeProfile?.id;
    this.toggles = this.toggles.then(() => this.toggleMod(profileId, hash));
    return this.toggles;
  }

  private async toggleMod(profileId: string | undefined, modSha256OrSha1: string) {
    const prof = this.userData.profiles.find(p => p.id === profileId);
    if (!prof) {
      this.showToast('Please create or select a profile first.', 'info');
      return;
    }

    const currentHashes = new Set(prof.enabled_mod_hashes);
    if (currentHashes.has(modSha256OrSha1)) {
      currentHashes.delete(modSha256OrSha1);
    } else {
      currentHashes.add(modSha256OrSha1);
    }

    const updatedProfile: Profile = {
      ...prof,
      enabled_mod_hashes: Array.from(currentHashes),
      active_mods: Array.from(currentHashes),
    };

    try {
      const saved = await api.saveProfileItem(updatedProfile);
      this.userData.profiles = this.userData.profiles.map((p) => (p.id === saved.id ? saved : p));
    } catch (e: any) {
      this.storageFailure(e);
    }
  }

  isModActiveInProfile(mod: ModFile): boolean {
    const prof = this.activeProfile;
    if (!prof) return false;
    const hash = mod.sha256 || mod.sha1;
    return prof.enabled_mod_hashes.includes(hash) || prof.active_mods.includes(hash);
  }

  async saveProfileItem(profile: Profile): Promise<Profile | null> {
    try {
      const saved = await api.saveProfileItem(profile);
      const idx = this.userData.profiles.findIndex((p) => p.id === saved.id);
      if (idx !== -1) {
        this.userData.profiles[idx] = saved;
      } else {
        this.userData.profiles.push(saved);
      }
      return saved;
    } catch (e: any) {
      this.storageFailure(e);
      return null;
    }
  }

  async setActiveProfile(profileId: string) {
    try {
      await api.setActiveProfileItem(profileId);
      this.userData.active_profile_id = profileId;
    } catch (e: any) {
      this.storageFailure(e);
    }
  }

  private previewSequence = 0;
  deployment = $state.raw<api.Deployment | null>(null);
  async openVirtualizationPreview(profile: Profile, addOnlyNew = this.virtualizationAddOnlyNew, destination?: string | null) {
    const request = ++this.previewSequence;
    const instancePath = profile.instance_path || this.selectedInstance?.path;
    if (!instancePath) {
      this.showToast(i18n.t('Please link an environment/instance to this profile first.'), 'error');
      return;
    }

    const libraryDir = this.userData.settings.library_dir || './mods_library';
    this.virtualizationPlan = null;
    this.virtualizationProfile = profile;
    this.virtualizationAddOnlyNew = addOnlyNew;
    this.virtualizationLoading = true;
    this.virtualizationModalOpen = true;

    try {
      const requestData: api.Deployment = {
        instancePath, profileName: profile.name, desiredHashes: [...profile.enabled_mod_hashes],
        libraryDir, mcVersion: this.profileVersion(profile), loader: this.profileLoader(profile),
        addOnlyNew, destination, loaderVersion: profile.loader_version
      };
      const plan = await api.previewProfile(requestData);
      if (request === this.previewSequence) {
        this.deployment = { ...requestData, destination: plan.mods_dir };
        this.virtualizationPlan = plan;
      }
    } catch (e: any) {
      if (request !== this.previewSequence) return;
      this.showToast(`${i18n.t('Preview failed')}: ${e?.message || e}`, 'error');
      this.virtualizationModalOpen = false;
    } finally {
      if (request === this.previewSequence) this.virtualizationLoading = false;
    }
  }

  async createNewProfile(name: string, instance?: Instance | null, version?: string | null) {
    const newProf: Profile = {
      id: '',
      name: name.trim() || 'New Profile',
      instance_id: instance?.id || null,
      instance_path: instance?.path || null,
      minecraft_version: detectedVersion(version) ?? detectedVersion(instance?.minecraft_version),
      loader: instance?.loader || null,
      loader_version: instance?.loader_version || null,
      enabled_mod_hashes: [],
      enabled_resourcepack_hashes: [],
      enabled_shaderpack_hashes: [],
      active_mods: [],
      active_assets: [],
      created_at: '',
      updated_at: '',
    };

    try {
      const saved = await api.saveProfileItem(newProf);
      this.userData.profiles.push(saved);
      this.userData.active_profile_id = saved.id;
      this.showToast(`Profile "${saved.name}" created!`, 'success');
    } catch (e: any) {
      this.storageFailure(e);
    }
  }

  async deleteProfile(profileId: string) {
    try {
      await api.deleteProfileItem(profileId);
      this.userData.profiles = this.userData.profiles.filter((p) => p.id !== profileId);
      if (this.userData.active_profile_id === profileId) {
        this.userData.active_profile_id = this.userData.profiles[0]?.id || null;
      }
      this.showToast('Profile deleted', 'info');
    } catch (e: any) {
      this.storageFailure(e);
    }
  }

  async setModTagsFor(sha256: string, tags: string[]) {
    try {
      await api.setModTags(sha256, tags);
      this.userData.mod_tags[sha256] = tags;
      this.showToast('Tags saved', 'success');
    } catch (e: any) {
      this.storageFailure(e);
    }
  }

  async saveSettings(newSettings: AppSettings) {
    try {
      newSettings = $state.snapshot(newSettings);
      await api.saveAppSettings(newSettings);
      const changedDir = this.userData.settings.library_dir !== newSettings.library_dir;
      const changedLookup = this.userData.settings.modrinth_lookup !== newSettings.modrinth_lookup;
      this.userData.settings = { ...newSettings };
      if (changedDir) void this.refreshLibraryMods();
      else if (changedLookup) void this.resolvePublications();
      i18n.setLocale(newSettings.locale);
      this.showToast('Settings saved', 'success');
      return true;
    } catch (e: any) {
      this.storageFailure(e);
      return false;
    }
  }
}

export const appState = new AppState();
