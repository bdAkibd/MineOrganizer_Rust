# MineOrganizer (MOrg) — Архитектура и базовый контекст (`MineOrganizer_Rust`)

Этот документ описывает базовую архитектуру десктопного приложения **MineOrganizer v2.0.0** на стеке **Rust + Tauri v2 + Svelte 5 (SvelteKit) + Tailwind CSS v4**, структуру модулей, инварианты безопасности, правила локализации/асинхронности, команды проверки и актуальный аудит проблемных мест.

---

## 1. Технологический стек и структура репозитория

- **Backend (`src-tauri/`)**: Rust (edition 2024), Tauri v2 (`tauri`, `tauri-plugin-opener`), `serde`/`serde_json`, `tokio`, `reqwest` (rustls-tls), `rayon`, `zip`, `sha1`, `sha2`, `toml`, `walkdir`, `regex`, `chrono`, `uuid`, `junction`.
- **Frontend (`src/`)**: SvelteKit (`@sveltejs/adapter-static`, SPA без SSR), Svelte 5 (руны `$state`, `$derived`, `$derived.by`, `$effect`), TypeScript, Tailwind CSS v4, `@lucide/svelte`.
- **Документация и справка (`docs/`)**: локализованные HTML-руководства `manual_*.html` (встраиваются в бинарник через `include_str!` в `commands/manual.rs`) и `docs/sync_manuals.py`.

### 1.1 Структура Rust-бэкенда (`src-tauri/src/`)

- `main.rs` — точка входа бинарника (вызывает `tauri_app_lib::run()`).
- `lib.rs` — инициализация `tauri::Builder`, регистрация плагинов и всех Tauri-команд через `tauri::generate_handler!`.
- `models/` — чистые структуры данных (`Serialize`, `Deserialize`):
  - `instance.rs` — `Instance`, `InstanceAssets`, `AssetItem`, `SaveItem`.
  - `mod_file.rs` — `ModDependency`, `ModMetadata`, `ModFile`.
  - `modpack.rs` — `ModpackExportOptions` (структура модели; также в `core/modpacks/modpack_service.rs` есть расширенная `ModpackExportOptions` с `selected_saves`).
  - `profile.rs` — `Profile` (`enabled_mod_hashes`, `enabled_resourcepack_hashes`, `enabled_shaderpack_hashes`, `active_mods`, `active_assets`, привязка к `instance_id` / `instance_path`, версия MC и загрузчик).
  - `user_data.rs` — `AppSettings`, `UserDataStore`.
- `core/` — бизнес-логика (полностью изолирована от Tauri):
  - `scanners/launchers.rs` — поиск и разбор окружений Prism Launcher (`instance.cfg`, `mmc-pack.json`), `.minecraft`, TLauncher, Legacy Launcher, CurseForge (`manifest.json`), а также пользовательских папок.
  - `scanners/mod_parser.rs` — параллельное сканирование `.jar` через `rayon` (`scan_mods_dir_parallel`), вычисление SHA-1 и SHA-256 (`parse_mod_jar`), извлечение метаданных (`plugin.yml`, `fabric.mod.json`, `quilt.mod.json`, `META-INF/neoforge.mods.toml`, `META-INF/mods.toml`, `mcmod.info`), извлечение base64-иконок и проверка совместимости (`check_mod_compatibility`, `version_matches`).
  - `virtualization/engine.rs` — разрешение целевой папки `mods/` (`find_mods_dir`), предпросмотр плана (`preview_profile`), транзакционное применение (`apply_profile`), откат (`rollback_last`), создание ссылок (`create_reference_link`: symlink → hardlink → copy) и атомарная запись JSON-манифестов (`RollbackManifest`).
  - `virtualization/rollback_guard.rs` — RAII-гард `RollbackGuard` для автоматического отката созданных и удаленных ссылок при сбое во время `apply_profile` и для исполнения отката в `rollback_last`.
  - `network/modrinth.rs` — асинхронный клиент Modrinth API v2 на `reqwest` (`search_modrinth`, `get_project_versions`, `check_mod_updates`, `download_file`).
  - `modpacks/modpack_service.rs` — инспекция архивов `.morgpack` / `.mrpack` / CurseForge / `.zip` (`inspect_modpack`), экспорт профиля (`export_profile_to_modpack`), асинхронный импорт (`import_modpack`), защита от path traversal (`is_safe_relative_path`).
  - `diagnostics/log_analyzer.rs` — поиск `crash-reports/crash-*.txt` и `logs/{latest,debug}.log`, безопасное чтение хвоста до 2 МБ (`read_log_text_safely`), классификация причин крашей (`analyze_log_content`, `analyze_instance_logs`).
  - `storage/user_data_service.rs` — загрузка и атомарная запись `user_data.json` (`load_user_data`, `save_user_data`, `save_profile`, `delete_profile`, `set_mod_tags`, `save_settings`).
- `commands/` — тонкие `#[tauri::command]`-обертки над `core/`:
  - `instances.rs`, `library.rs`, `virtualization.rs`, `diagnostics.rs`, `modrinth.rs`, `modpacks.rs`, `profiles.rs`, `manual.rs`.
- `tests/core_engine_tests.rs` — интеграционные тесты модулей `core/` (22 теста).

### 1.2 Структура фронтенда (`src/`)

- `routes/+layout.svelte`, `routes/+layout.ts`, `routes/+page.svelte` — корневой макет и переключение вкладок (`appState.activeTab`: `'mods' | 'instances' | 'profiles' | 'modrinth' | 'diagnostics' | 'settings'`).
- `lib/types.ts` — TypeScript-интерфейсы, зеркалящие Rust-модели.
- `lib/api.ts` — типизированные вызовы `invoke()` для всех команд Tauri.
- `lib/store.svelte.ts` — синглтон `appState` (`AppState`) на рунах Svelte 5: активная вкладка, список окружений, моды библиотеки, `userData`, активный профиль, фильтры библиотеки, состояние модалки виртуализации и toast-уведомлений.
- `lib/i18n.svelte.ts` (и реэкспорт `lib/i18n.ts`) + `src/locales/*.json` — реактивная локализация `t(key, params)` на базе `locales.json` (11 языков: `en`, `ru`, `de`, `es`, `fr`, `uk`, `it`, `zh_CN`, `zh_TW`, `ja`, `pt`).
- `lib/minecraftVersions.ts` — предгенерированный справочник `MINECRAFT_VERSIONS` (версии от `26.3` до ранних альфа/классических с разделением на `release`, `beta`, `alpha`, `snapshot`).
- `lib/contextMenu.svelte.ts` — менеджер контекстного меню.
- `lib/components/`:
  - `NavigationRail.svelte`, `TopBar.svelte`, `ToastContainer.svelte`, `ContextMenu.svelte` — каркас интерфейса.
  - `ModLibraryView.svelte`, `ModDetailDrawer.svelte` — библиотека модов, drag-and-drop/импорт файлов, теги, проверка обновлений для одного мода.
  - `InstancesView.svelte` — список игровых окружений и добавление пользовательских путей.
  - `ProfilesView.svelte`, `ProfileModSelectorModal.svelte`, `ExportModpackModal.svelte` — управление профилями, выбор модов/ресурспаков/шейдеров, экспорт `.morgpack`.
  - `VirtualizationModal.svelte` — предпросмотр `VirtualizationPlan` и подтверждение `applyProfile`.
  - `ModrinthView.svelte`, `MinecraftVersionSelect.svelte` — каталог Modrinth, фильтры по загрузчику и версии Minecraft, пагинация, быстрая установка и drawer выбора версий.
  - `DiagnosticsView.svelte` — просмотр и анализ логов/крашей.
  - `SettingsView.svelte`, `UserManualModal.svelte` — настройки (язык, пути, флаги) и встроенный просмотрщик руководства пользователя.

### 1.3 Хранение данных на диске

- Настройки и профили: `%LOCALAPPDATA%\MineOrganizer\user_data.json` (fallback: `%USERPROFILE%\.mineorganizer\user_data.json` или `./user_data.json`).
- Манифесты отката: `%LOCALAPPDATA%\MineOrganizer\rollback\<uuid>.json`.
- Библиотека модов по умолчанию (если `settings.library_dir` не задан): на фронтенде используется fallback `./mods_library`.

---

## 2. Архитектурные инварианты и правила разработки

1. **Изоляция `core/` и `models/` от Tauri**:
   - Модули в `src-tauri/src/core/` и `src-tauri/src/models/` не должны импортировать `tauri` или зависеть от UI/IPC. Вся интеграция с Tauri сосредоточена в `src-tauri/src/commands/` и `src-tauri/src/lib.rs`.
   - Фронтенд обращается к бэкенду исключительно через типизированные функции в `src/lib/api.ts`.
2. **Транзакционность и безопасность файловой системы**:
   - Запись `user_data.json` и rollback-манифестов выполняется атомарно через временный файл (`.tmp`) и `fs::rename`.
   - Операции модификации `mods/` в `apply_profile` защищены RAII-гардом `RollbackGuard` и пошагово фиксируются в rollback-манифесте.
   - Обычные пользовательские файлы в `mods/` (не являющиеся управляемыми ссылками/копиями из библиотеки) **никогда не удаляются и не перезаписываются** (`Keep external file` или `Conflict` при совпадении имени).
   - Извлечение архивов в директорию окружения должно проверять пути через `is_safe_relative_path`.
3. **Асинхронность и отзывчивость UI**:
   - Сетевые запросы (`core/network/modrinth.rs`, `import_modpack`) выполняются через `async fn` и `reqwest` (Tokio).
   - Тяжелые дисковые/CPU-операции (параллельный парсинг `.jar`, сканирование окружений, виртуализация, экспорт) не должны подвешивать UI-поток; в Tauri для ресурсоемких команд рекомендуется использовать `async fn` + `tokio::task::spawn_blocking` и дисковое кэширование.
4. **Локализация (`i18n`)**:
   - Все пользовательские строки на фронтенде должны обертываться в `t('...')` из `src/lib/i18n.svelte.ts` с каноническим английским ключом.
   - При добавлении или изменении ключей нужно обновлять минимум `src/locales/en.json` и `src/locales/ru.json` (и не ломать поддержку всех 11 локалей из `src/locales/locales.json`).
   - В бэкенде для структурированных статусов/действий желательно сохранять стабильные машиночитаемые коды или согласованные с `t(...)` ключи.
5. **Команды проверки и сборки**:
   - Тесты Rust: `cargo test --manifest-path src-tauri/Cargo.toml`
   - Проверка типов и Svelte-компонентов: `npm run check` (`svelte-kit sync && svelte-check --tsconfig ./tsconfig.json`)
   - Разработка / сборка: `npm run tauri dev`, `npm run tauri build`

---

## 3. Привязки ключевых подсистем к коду

### 3.1 Виртуализация и выбор модов профиля

- `src-tauri/src/core/virtualization/engine.rs`:
  - `preview_profile(...) -> VirtualizationPlan`
  - `apply_profile(...) -> Result<VirtualizationResult, String>`
  - `rollback_last(...) -> Result<String, String>`
  - `is_library_link(path, library_dir) -> bool` — проверяет symlink (через `canonicalize` в `library_dir`) или совпадение имени файла + длины + SHA-256 с файлом в `library_dir`.
  - `create_reference_link(source, destination) -> io::Result<String>` — пытается создать symlink, при неудаче hardlink, при неудаче `fs::copy`, возвращая `"symlink" | "hardlink" | "copy"`.
- `src-tauri/src/commands/virtualization.rs`:
  - `preview_profile_cmd`, `apply_profile_cmd`, `rollback_last_cmd`.
- UI:
  - `src/lib/components/ProfileModSelectorModal.svelte` — выбор модов (`enabled_mod_hashes`), ресурспаков и шейдеров для профиля.
  - `src/lib/components/VirtualizationModal.svelte` — отображение `appState.virtualizationPlan` (`actions`, `errors`, кнопка `Confirm & Deploy`).
  - `src/lib/components/ProfilesView.svelte` и `src/lib/components/TopBar.svelte` — вызов `previewProfile(...)` перед открытием `VirtualizationModal`.

### 3.2 Сеть, Modrinth Browser и версии Minecraft

- `src-tauri/src/core/network/modrinth.rs`:
  - `create_client()` — создает `reqwest::Client` с `APP_USER_AGENT`.
  - `search_modrinth`, `get_project_versions`, `check_mod_updates`, `download_file` — все возвращают `Result<..., String>`.
- `src-tauri/src/commands/modrinth.rs`:
  - `search_modrinth_cmd`, `get_project_versions_cmd`, `download_modrinth_file_cmd`, `check_mod_updates_cmd`.
- UI:
  - `src/lib/components/ModrinthView.svelte` — поиск, фильтры (`loaderFilter`, `versionFilter`), пагинация, быстрая установка (`handleQuickDownload`) и drawer версий (`handleOpenVersions`).
  - `src/lib/components/MinecraftVersionSelect.svelte` + `src/lib/minecraftVersions.ts` — выбор версии Minecraft (версия `"26.3"` уже присутствует первой в `MINECRAFT_VERSIONS`).
  - `src/lib/components/ModDetailDrawer.svelte` — проверка обновлений для выбранного мода (`handleCheckUpdate`).

### 3.3 Библиотека модов, профили и хранение

- `src-tauri/src/core/scanners/mod_parser.rs` — `parse_mod_jar`, `scan_mods_dir_parallel`, `check_mod_compatibility`.
- `src-tauri/src/core/storage/user_data_service.rs` — `load_user_data`, `save_user_data`, `save_profile`, `delete_profile`, `set_mod_tags`, `save_settings`.
- `src/lib/store.svelte.ts` — `appState` (хранение `libraryMods`, `userData`, `activeProfile`, фильтров библиотеки).

---

## 4. Аудит архитектуры и известные проблемы

Ниже перечислены фактические дефекты и архитектурные пробелы, выявленные в текущей кодовой базе `MineOrganizer_Rust`:

1. **Ложное срабатывание `"Remove link"` для hardlink и идентичных копий в `preview_profile()` (`engine.rs`)**:
   - В `src-tauri/src/core/virtualization/engine.rs` `is_library_link(&p, library_dir)` корректно распознает hardlink и копию с совпадающим SHA-256 как библиотечный файл.
   - Однако сразу после этого в ветке `if is_library_link(&p, library_dir)` сравнивается `fs::canonicalize(&p) == fs::canonicalize(&wanted.path)`. Для hardlink и копии канонический путь в `mods/` отличается от пути в `library_dir/`, поэтому условие всегда ложно и файл ошибочно помечается как `"Remove link"` (`"Managed link to a different library mod version"`).
   - Отсутствует режим инкрементального добавления только новых модов (`add_only_new`) без удаления уже присутствующих модов/ссылок в `mods/` и без визуального разделения в UI (`ProfileModSelectorModal.svelte` / `VirtualizationModal.svelte`) между уже развернутыми и новыми модами.

2. **Неточная запись `kind` в rollback-манифестах при удалении ссылок (`engine.rs`)**:
   - В `src-tauri/src/core/virtualization/engine.rs` при обработке `remove_actions` в `apply_profile()` поле `kind` вычисляется как `if is_symlink(&action.path) { "symlink" } else { "hardlink" }`. Копия (`"copy"`) не распознается и записывается как `"hardlink"`.
   - При наличии файла в `mods/`, не являющегося symlink, при восстановлении через `RollbackGuard` стоит точно различать hardlink (один и тот же файл / file ID) и copy.

3. **Отсутствие кэширования метаданных модов и синхронные блокирующие Tauri-команды**:
   - В проекте отсутствует дисковый кэш (аналог `ModCache`): `scan_mods_dir_parallel()` при каждом вызове `scan_library_mods`, `preview_profile_cmd`, `apply_profile_cmd` и `export_modpack_cmd` заново открывает каждый `.jar`, считает SHA-1/SHA-256 и извлекает иконки в base64.
   - Команды `scan_library_mods`, `preview_profile_cmd`, `apply_profile_cmd`, `scan_all_instances`, `export_modpack_cmd` объявлены как синхронные `#[command] pub fn ...` без `async` / `tokio::task::spawn_blocking`.

4. **Поведение `ModrinthView.svelte` при смене вкладок, дефолтная версия и сетевые ошибки**:
   - В `src/routes/+page.svelte` `ModrinthView` монтируется внутри `{:else if appState.activeTab === 'modrinth'}` и полностью уничтожается при переходе на другую вкладку. Вся его локальная state-логика (`query`, `loaderFilter`, `versionFilter = '1.20.1'`, `searchResults`, `totalHits`, `currentPage`) сбрасывается, а `$effect` при возврате заново запускает поиск с дефолтной версией `'1.20.1'`.
   - В `ModrinthView.svelte` отсутствует проверка подключения / единое offline-состояние с кнопкой «Повторить»: при сетевой ошибке показывается toast и пустой экран `"No results found"` (`searchResults.length === 0 && !isSearching`), а в `create_client()` (`core/network/modrinth.rs`) не задан явный timeout.
   - В разметке `ModrinthView.svelte` (в конце файла) **дважды продублирован** блок drawer'а версий `<!-- Drawer: Versions for Selected Project -->`.

5. **Устаревшие дефолты `'1.20.1'` и неполный цикл обновления модов**:
   - Хотя `'26.3'` уже добавлена в `src/lib/minecraftVersions.ts`, в `ModrinthView.svelte`, `store.svelte.ts` (`createNewProfile`), `ProfilesView.svelte`, `ProfileModSelectorModal.svelte`, `ModLibraryView.svelte` и `NavigationRail.svelte` остаются fallback-значения `'1.20.1'`.
   - `ModDetailDrawer.svelte` (`handleCheckUpdate`) только показывает текст changelog для одного мода; полноценной установки обновлений с заменой файла, обновлением `enabled_mod_hashes` / `active_mods` / `mod_tags` в профилях и очисткой устаревших записей кэша пока нет.

6. **Прочие технические долги**:
   - В `ProfileModSelectorModal.svelte` есть выбор ресурспаков и шейдеров (`enabled_resourcepack_hashes`, `enabled_shaderpack_hashes`), но `core/virtualization/engine.rs` работает только с `.jar` в `mods/`.
   - Fallback на относительные пути `'./mods_library'` и `'./exports'` в нескольких компонентах фронтенда при незаданном `settings.library_dir`.
   - Частичное расхождение регистра некоторых ключей локализации (например, `t('All Loaders')` в компонентах при наличии `"All loaders"` в `src/locales/en.json`), а также отсутствие части новых ключей из Svelte-компонентов в `locales/*.json`.
