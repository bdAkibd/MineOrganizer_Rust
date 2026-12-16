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
  - `scanners/mod_parser.rs` — параллельное сканирование `.jar` через `rayon` (`scan_mods_dir_parallel`), вычисление SHA-1 и SHA-256 (`parse_mod_jar`), извлечение метаданных (`plugin.yml`, `fabric.mod.json`, `quilt.mod.json`, `META-INF/neoforge.mods.toml`, `META-INF/mods.toml`, `mcmod.info`), извлечение base64-иконок.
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
- `lib/minecraftVersions.ts` — встроенный список для запуска офлайн и выбор стабильного релиза для Modrinth. Селекторы читают единый каталог из хранилища Svelte.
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
  - `src/lib/components/MinecraftVersionSelect.svelte` — общий селектор для библиотеки, профилей и Modrinth. При обновлении списка текущий выбор и сохранённые профили остаются прежними.
  - `core/network/minecraft_versions.rs` — Modrinth с резервным источником Mojang, встроенный список для офлайн-запуска и атомарно обновляемый `minecraft_versions.json`. При ошибке используется последний пригодный список. Автоматическое обновление пропускает кэш моложе 12 часов.
  - `core/network/publications.rs` — пакетный поиск по SHA-1, кэш совпадений и отсутствующих публикаций, пауза при ограничении запросов.
  - `src/lib/components/ModDetailDrawer.svelte` — проверка обновлений для выбранного мода (`handleCheckUpdate`).

### 3.3 Библиотека модов, профили и хранение

- `core/scanners/mod_parser.rs` — извлечение из JAR версии мода, требований Minecraft, загрузчиков и зависимостей.
- `core/versions/compatibility.rs` — общий расчёт для библиотеки, профиля и предварительного просмотра развёртывания. Учитывает ручные версии, требования Fabric, Quilt и Maven, публикации по точному хешу и зависимости. Статус профиля и совпадение с фильтром вычисляются отдельно.
- `core/scanners/mod_cache.rs` — дисковый кэш метаданных и хешей по пути, размеру и времени изменения. Смена фильтра работает с библиотекой в памяти. При изменении схемы `MOD_CACHE_VERSION` инвалидирует старые записи.
- `core/storage/user_data_service.rs` — чтение и восстановление профилей через `open_user_data`, изменение через `edit_user_data` с блокировкой и проверкой ревизии.
- `src/lib/store.svelte.ts` — `appState` (хранение `libraryMods`, `userData`, `activeProfile`, фильтров библиотеки).

---

## 4. Проверка производительности

- Проверка совместимости принимает компактный пакет метаданных по IPC. Rust обрабатывает его через `spawn_blocking`. Быстрые изменения фильтров объединяются, а результаты устаревшей проверки отбрасываются.
- Библиотека отображает до 100 строк на странице. При смене результатов таблица возвращается на первую страницу.
- `cargo test --manifest-path src-tauri/Cargo.toml --test versions compatibility_on_large_library -- --nocapture` измеряет обработку 5 000 записей, собранных из метаданных четырёх JAR. Замер охватывает вычисления Rust.
- `node --test tests/*.test.mjs` проверяет обновление каталога и смену фильтра на 5 000 записях. Тест подменяет IPC, проверяет повторное использование пакета и отсутствие нового сканирования или поиска публикаций при смене фильтра.
