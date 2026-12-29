<img src="docs/cover.png" width="100%" alt="RustTranslate">

<p align="center">
  <strong>Read manga in your own reader, in English or Russian.</strong><br>
  Select an area once. Translate each page automatically or with your own shortcut.
</p>

<p align="center">
  <a href="https://github.com/Anerson-Auf/RustTranslate/releases/latest"><img src="docs/download.svg" width="232" alt="Download for Windows"></a><br>
  <sub>Windows 10 version 2004 or later, Windows 11, x64, per-user installation</sub>
</p>

<p align="center">English, <a href="README.ru.md">Русский</a></p>

## Start reading

1. Open a chapter in your browser or reader. Zoom in until individual characters are clear.
2. Choose **Detect language** to identify the source on each page. To correct a guess, select **English**, **Japanese ↓** (vertical), **Japanese →** (horizontal) or **Korean**. Your selection stays in place. In **On key**, press the shortcut again after switching.
3. Click **Select area** and drag around the page inside one window. The panel minimizes. You can scroll and click through the overlay.
4. In **Auto**, wait for the page to settle. If another bubble fills in later, the app checks it again once the text stops changing. In **On key**, press your translation shortcut once per page.
5. Press **Ctrl + Alt + Z** to compare a translation with the original. Press it again to resume.

<p align="center"><img src="docs/panel.png" width="462" alt="Source language and reading controls"></p>

### Choose when to translate

**Auto** is the default. Use **On key** if your reader displays menus when you move the pointer. Click **Key** on the main panel and press an available function key such as **F8**, or a combination with Ctrl or Alt. Esc cancels. F12 is reserved. The app remembers your choice.

With **On key**, selecting an area only sets its bounds. Press the shortcut with the reader in front to capture one frame. A popup can hide the translation temporarily. The same translation returns when the popup closes. After scrolling, press the shortcut again to replace the old text. Pause hides it without capturing another frame.

| Action | Default shortcut |
| --- | --- |
| Select or replace the reading area | <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>S</kbd> |
| Pause or resume | <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>Z</kbd> |
| Translate once or retry in Auto | <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>R</kbd> |
| Start a new chapter | <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>N</kbd> |
| Stop and restore the panel | <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>X</kbd> |
| Cancel selection | <kbd>Esc</kbd> or right-click |

## Language settings

New profiles use local source detection. Existing profiles keep their saved language. The detector chooses one language for the page, so a mixed page or a short exclamation may need a manual choice. When it detects English and your target is English, the original stays visible.

**System** follows the Windows display language. Russian Windows starts in Russian. All other languages default to English. In **Settings**, choose the app language and translation language independently. Choosing an English source while translating into English switches the output to Russian. Preferences are saved in `%LOCALAPPDATA%\RustTranslate\settings.json`.

<p align="center"><img src="docs/settings.png" width="462" alt="App language and translation language settings"></p>

## Lettering

Open **Settings → Reading** to preview Segoe UI, Comic Sans MS or Georgia. Choose how the text sits on the page.

| Mode | What you see |
| --- | --- |
| **Overlay** | High-contrast captions on solid backgrounds. This is the default. |
| **Native** | Lines follow the bubble outline. Longer dialogue gets a wider caption to keep words together. |
| **Clean** | Text fits the detected outline. Narrow vertical bands keep their direction. Detailed artwork can show traces of the original. |

In **Clean**, long replies can span several parts. Follow the shortcut shown with the part number (usually **Ctrl + Alt + Space**) to read the next part inside the same bubble. No extra translation requests are needed. Zoom in if the original is too small to fit readable text.

<p align="center"><img src="docs/reading.png" width="462" alt="Reading settings with a live font preview"></p>

## Translation engines

Choose the source language on the main screen. Open **Settings → Translation engine** and choose a mode. The app remembers your choice. A first launch uses OPUS-MT if the required packs are installed, or MyMemory otherwise. Select Qwen3 explicitly to use your GPU.

| Mode | How it works |
| --- | --- |
| **OPUS-MT** | Lightweight CPU translation. Select a source to download just that route. With detection on, the download button covers all supported source languages. |
| **Qwen3 4B** | Direct translation on an NVIDIA GPU. Allow at least 4 GB of free video memory. Select **Download Qwen3** once (3.28 GB). |
| **MyMemory** | Sends recognized text and the language pair to [MyMemory](https://mymemory.translated.net/doc/spec.php). The anonymous [usage limit](https://mymemory.translated.net/doc/usagelimits.php) is 5,000 characters a day. Common short Japanese replies can be translated locally. |

If MyMemory rejects a batch because of a line or its length, the app requests the lines separately. A quota or service error stops further requests for the page. Cached translations and local replies remain available.

Both local modes work offline after download, with no daily quota. They never send dialogue to MyMemory. You can switch engines without changing your source or target language.

[Qwen3 4B Instruct](https://huggingface.co/unsloth/Qwen3-4B-Instruct-2507-GGUF) translates up to four bubbles at a time with [llama.cpp](https://github.com/ggml-org/llama.cpp/releases/tag/b13722). The app verifies the downloads and includes the CUDA 12.4 runtime. Loading starts when you select an area in Auto or request a translation in On key. A slow disk can delay the first page. Turning pages keeps the model loading and drops outdated translations. The helper listens only on 127.0.0.1 with a temporary access key. If CUDA fails to start, check your NVIDIA driver and free video memory, or select OPUS-MT.

The OPUS-MT models translate [Japanese](https://huggingface.co/Xenova/opus-mt-ja-en) and [Korean](https://huggingface.co/Xenova/opus-mt-ko-en) into English. Russian output uses the [English → Russian](https://huggingface.co/Xenova/opus-mt-en-ru) model. This extra step can lose context, especially in names or longer dialogue. Captions appear as they are translated. A full page can take tens of seconds on CPU. You can scroll while it translates.

## Chapter memory

As you read, RustTranslate remembers up to 4,096 distinct translations, with a 4 MiB limit on text and search terms. Qwen3 uses recent dialogue and matching names or terms from earlier pages. Each request can include up to seven earlier lines alongside the current page. OPUS-MT and MyMemory reuse exact matches for the same engine and language pair. Chapter history stays on your device.

Press **Ctrl + Alt + N** on the first page of a new chapter to clear the previous dialogue. To change this shortcut, open **Settings → Reading** and click **Key** next to **New chapter**. Choose a different key from your translation shortcut. Stop and exit also clear it. Pausing keeps it.

## Storage and privacy

[PP-OCRv5](https://github.com/PaddlePaddle/PaddleOCR) and [Tesseract](https://github.com/tesseract-ocr/tesseract) can work in parallel. Screenshots stay in memory. The app caches recognition results for six pages and 192 text crops, plus 1,024 recent translations. The oldest entries expire first. All caches disappear on exit.

Idle translation models unload after a minute. Set `RUSTTRANSLATE_MODELS` to an absolute folder path to choose a drive. Otherwise the app uses `D:\RustTranslate\models` if that folder exists, falling back to `%LOCALAPPDATA%\RustTranslate\models`. Changing the path leaves existing files in place. Allow disk space for the packs (about 225 MB for Japanese → Russian or 340 MB for all OPUS-MT pairs, plus about 3.9 GB for Qwen3 and CUDA). To free the disk space, close the app and remove the language pack folders you no longer need.

If Windows keeps another window in front after selection, click the reader to start. RustTranslate stops capturing when you minimize the reader or switch to another window.

<strong>Pause before switching browser tabs.</strong> The selection follows a window and fixed screen coordinates. A different tab can occupy the same window. Keep private messages and the address bar outside the selection. If you move the reader, select the area again.

Switching away or covering the selection with another window hides the translation. In Auto, the app checks the page again before restoring the captions. A blank scan gets one automatic retry. Use your translation shortcut for a fresh scan at full detector resolution. A daily limit message means you need to wait for the service quota to reset.

## Small bubbles and illustrated pages

RustTranslate covers the original text inside light or dark bubbles. In Native and Overlay, captions can expand around the bubble to keep words together. It may cover part of the drawing. On artwork, contrasting labels keep titles and captions legible. Parts of the original lettering can remain visible.

Handwriting, tiny characters, furigana and decorative titles can be missed or misread. Try zooming in and selecting one panel with a little room around it. If there is no space for a readable translation, the original stays visible.

<details>
<summary><strong>Updates</strong></summary>

The installed app checks GitHub Releases on startup using [GitHub CLI](https://cli.github.com/) in its default location. Sign in with `gh auth login` for in-app updates. You can also download the latest installer from Releases. Reading works without GitHub CLI.

Choose **Install** next to the new version. RustTranslate verifies the installer signature and version before launching setup. You can also download the [latest installer](https://github.com/Anerson-Auf/RustTranslate/releases/latest) manually.

</details>

<details>
<summary><strong>Build and test</strong></summary>

Use PowerShell 7, Rust for Windows MSVC x64, Visual Studio C++ Build Tools, the Windows SDK and the x64 Visual C++ runtime. The setup script verifies SHA-256 checksums for the OCR libraries and model files.

```powershell
./packaging/runtime.ps1
cargo run --locked -p rusttranslate -j 2
```

```powershell
cargo test --locked -p rusttranslate --bin rusttranslate -j 2 -- --test-threads=1
cargo clippy --locked -p rusttranslate --bin rusttranslate -j 2 -- -D warnings
```

[Page fixtures and release process](docs/release.md)

</details>
