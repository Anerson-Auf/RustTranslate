# Проверка сборки

Обычный набор тестов работает без интернета после подготовки зависимостей и моделей. Для перевода используется HTTP-заглушка на `127.0.0.1` без прокси. Проверки чтения подставляют синтетические кадры и рисуют подписи в памяти. Окно и захват экрана им не нужны.

В `tests/fixtures` лежат три строки на однотонном фоне, 350 × 120, по одному байту яркости на пиксель. Тест вертикального японского собирает колонку из знаков горизонтальной строки. Модель для проверки пути с кириллицей и тестовые настройки помещаются во временные папки.

Для проверки на вертикальном тексте использовались страницы 12–21 из [демо читалки](https://github.com/tokagemushi999/manga-viewer/tree/db5d7c8174c00db839795e3cf8b477a0d6431430/demo/pages) с первым томом **Give My Regards to Black Jack**, SHUHO SATO. [Оригинал и условия использования](https://densho810.com/free/). В репозиторий страницы не входят.

Для повторного прогона укажите в `MANGA_PAGES` каталог с файлами `12.gray` … `21.gray`. Формат — 1200 × 1698, 8 бит яркости на пиксель, строки сверху вниз без заголовка.

```powershell
$env:OMP_THREAD_LIMIT = '1'
cargo test --locked -p rusttranslate --bin rusttranslate -j 2 ocr::manga -- --ignored --nocapture
```

Тесты `translate::tests::online`, `checks::chapter` и `checks::live_overlay` обращаются к MyMemory и расходуют квоту. Последний открывает отдельное окно с фрагментом страницы 14, проверяет захват, перевод, отрисовку и паузу. Оставьте окно активным до завершения теста. Результат сохраняется в `proof.bmp` в папке с тестовыми данными.

### Проверка подписей на рисунке

Для локальной проверки нужны два кадра в папке `MANGA_PAGES`. Сохраните их как BGRA, по четыре байта на пиксель, строки сверху вниз без заголовка. Кадры и результаты остаются за пределами репозитория.

| Файл | Размер | Что проверяем |
| --- | --- | --- |
| `1.bgra` | 1191 × 802 | Четыре узких облачка с вертикальным японским текстом |
| `2.bgra` | 1289 × 791 | Цветная обложка, двухколоночное название и пять вертикальных полос |

`checks::captures` проверяет распознавание и повторный запрос из памяти. `checks::render_captures` передаёт распознанный текст в MyMemory, рисует перевод в памяти и записывает снимки `1.bmp` и `2.bmp`. Для оценки качества перевода и положения текста просмотрите оба снимка.

```powershell
cargo test --locked --release -p rusttranslate --bin rusttranslate -j 2 checks::captures -- --ignored --exact --nocapture
cargo test --locked --release -p rusttranslate --bin rusttranslate -j 2 checks::render_captures -- --ignored --exact --nocapture
```

### Локальные модели и выбор области

Тест `local::tests::install_models` загружает недостающие файлы OPUS-MT для трёх языковых пар в каталог приложения (до 340 МБ). После этого `local::tests::offline` проверяет перевод на CPU без сети. В приложении те же файлы можно загрузить из настроек отдельно для каждой пары.

Для тестов на NVIDIA скачайте Qwen3 в настройках. Установщик Windows не содержит саму модель. Тест `checks::direct_page` использует тот же кадр `wave.bgra`, что и `checks::offline_page`. Сравните первый перевод и повтор из кэша. Тест `translate::tests::measure_qwen` загружает модель один раз, перед вторым проходом очищает переводы и повторяет OCR. Не складывайте время распознавания и запуска CUDA в обычном режиме чтения — эти операции идут одновременно.

Тест `local::tests::verify_cuda_files` ожидает исходные архивы [llama.cpp b13722](https://github.com/ggml-org/llama.cpp/releases/tag/b13722) в `MANGA_PAGES`. Сохраните `llama-b13722-bin-win-cuda-12.4-x64.zip` как `cuda.zip`, а `cudart-llama-bin-win-cuda-12.4-x64.zip` как `cudart.zip`. Тест сверяет контрольную сумму модели и распакованных файлов во временной папке.

Для проверки коротких японских реплик положите в `MANGA_PAGES` файлы BGRA без заголовка. `checks::short_dialogue` использует `short.bgra` (1166 × 795), `checks::wave_dialogue` — `wave.bgra` (1109 × 799). Тест `checks::offline_page` дважды переводит второй кадр локально и сохраняет `offline1.bmp` и `offline2.bmp`.

Тест `checks::reading_speed` измеряет распознавание четырёх файлов в порядке `wave.bgra`, `short.bgra`, `1.bgra`, `2.bgra`. Для сравнения версий повторите в обратном порядке запуска сборок. Сравните время каждого кадра и распознанные строки. Этот тест не запускает переводчик.

`checks::artwork` рисует тестовые подписи на обложке в `colorClean.bmp`. Тест `checks::direct_page` сохраняет перевод в трёх вариантах оформления — `Overlay.bmp`, `Native.bmp` и `Clean.bmp`. Для отдельного каталога моделей задайте переменную `RUSTTRANSLATE_MODELS` с абсолютным путём.

На тех же четырёх кадрах `checks::auto_pages` проверяет автоопределение вертикального японского и количество распознанных фрагментов. Если длинные реплики занимают несколько частей, `checks::direct_page` сохраняет продолжения в `Clean.2.bmp`, `Clean.3.bmp` и так далее.

Для проверки горячих клавиш запустите по отдельности `checks::rebind_selected_area` и `checks::clean_paging_shortcut`. Они регистрируют временные сочетания на скрытых окнах и проверяют смену назначения, конфликт клавиш и перелистывание реплик.

Тест `checks::reselect_after_minimize` создаёт временное окно читалки и проверяет повторное выделение и возврат фокуса. Он меняет активное окно. Запускайте его отдельно на свободном рабочем столе.

## Выпуск Windows x64

1. Обновите версию в `Cargo.toml` и `Cargo.lock`. Проверьте тесты и Clippy. Отправьте проверенный commit в `main`, сверьтесь с `git ls-remote --tags origin` и отправьте новый тег `vX.Y.Z`.
2. Дождитесь успешного завершения Windows release для тега. Скачайте артефакт `windows-candidate` в новую папку вне репозитория и укажите её в `$candidate`. Сверьте SHA запуска с тегом и локальной ревизией. Для выпуска из публичного репозитория выполните команды ниже в PowerShell 7.4 на машине подписи.

```powershell
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$version = (cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json).packages[0].version
$head = git rev-parse HEAD
if ((git status --porcelain) -or (git rev-parse "v$version^{commit}") -cne $head) { throw 'Check tag and working tree' }
if ((Get-Content -Raw -LiteralPath "$candidate/commit.txt").Trim() -cne $head) { throw 'Wrong candidate' }
$file = (Get-Item -LiteralPath "$candidate/RustTranslate-$version-windows-x64-setup.exe").FullName
gh attestation verify $file -R Anerson-Auf/RustTranslate --source-ref "refs/tags/v$version" --source-digest $head --signer-workflow Anerson-Auf/RustTranslate/.github/workflows/windows-release.yml --deny-self-hosted-runners
./packaging/sign.ps1 -Installer $file -Version $version
gh release create "v$version" $file "$file.sig" --repo Anerson-Auf/RustTranslate --verify-tag --generate-notes
```

### Проверка локальной упаковки

Для локальной проверки установите Inno Setup 6 с русской локализацией. Подтверждение сборки GitHub относится только к исходному файлу из `windows-candidate`.

```powershell
./packaging/runtime.ps1
cargo build --locked --release -p rusttranslate --bin rusttranslate --target x86_64-pc-windows-msvc -j 2
$target = $env:CARGO_TARGET_DIR ?? 'target'
./packaging/package.ps1 -Binary "$target/x86_64-pc-windows-msvc/release/rusttranslate.exe"
Get-ChildItem dist/*-windows-x64-setup.exe
```

Ключ выпуска защищён Windows DPAPI и хранится в `%LOCALAPPDATA%\RustTranslate\Signing\release.dpapi`. Для подписи требуется исходный профиль Windows. В репозитории лежат открытый ключ и подпись тестовых данных. Потеря ключа потребует ручной установки версии с новым открытым ключом.
