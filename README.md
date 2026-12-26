<img src="docs/cover.png" width="100%" alt="RustTranslate">

<p align="center">
  <strong>Read manga in your own reader, in English or Russian.</strong><br>
  Select a page once. Scroll as usual. Translations appear over the artwork when the page settles.
</p>

<p align="center">
  <a href="https://github.com/Anerson-Auf/RustTranslate/releases/latest"><img src="docs/download.svg" width="232" alt="Download for Windows"></a><br>
  <sub>Windows 10 version 2004 or later, Windows 11, x64, per-user installation</sub>
</p>

<p align="center">English, <a href="README.ru.md">Русский</a></p>

## Start reading

1. Open a chapter in your browser or reader. Zoom in until individual characters are clear.
2. Choose the **source language**. Use **Japanese ↓** for vertical columns or **Japanese →** for horizontal lines. English and Korean are also supported.
3. Click **Select area** and drag around the page inside one window. The panel minimizes. You can scroll and click through the overlay.
4. Press **Ctrl + Alt + Z** to compare a translation with the original. Press it again to resume.

<p align="center"><img src="docs/panel.png" width="462" alt="Source language and reading controls"></p>

| Action | Shortcut |
| --- | --- |
| Select or replace the reading area | <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>S</kbd> |
| Pause or resume | <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>Z</kbd> |
| Stop and restore the panel | <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>X</kbd> |
| Cancel selection | <kbd>Esc</kbd> or right-click |

## Language settings

**System** follows the Windows display language. Russian Windows starts in Russian. All other languages default to English. In **Settings**, choose the app language and translation language independently. Choosing an English source while translating into English switches the output to Russian. Preferences are saved in `%LOCALAPPDATA%\RustTranslate\settings.json`.

<p align="center"><img src="docs/settings.png" width="462" alt="App language and translation language settings"></p>

## What happens to a page

[PP-OCRv5](https://github.com/PaddlePaddle/PaddleOCR) and [Tesseract](https://github.com/tesseract-ocr/tesseract) run locally on the CPU. The installer includes the models. RustTranslate waits for scrolling to stop and runs OCR on one background thread. It caches the last six recognition results and up to 1,024 translations in memory.

RustTranslate translates a small set of common Japanese replies locally. These replies and cached translations remain available when the daily quota runs out.

Other lines need an internet connection. [MyMemory](https://mymemory.translated.net/doc/spec.php) receives recognized text and the language pair. Screenshots stay on your computer. RustTranslate uses the anonymous service, which has a [usage limit](https://mymemory.translated.net/doc/usagelimits.php) of 5,000 characters a day.

<strong>Pause before switching browser tabs.</strong> The selection follows a window and fixed screen coordinates. A different tab can occupy the same window. Keep private messages and the address bar outside the selection. If you move the reader, select the area again.

Switching away or covering the selection with another window hides the translation. When you return, RustTranslate waits for the page to settle and checks it again before showing captions. If OCR or the connection fails, pause and resume to retry. A daily limit message means you need to wait for the service quota to reset.

## Small bubbles and illustrated pages

RustTranslate covers the original text inside light or dark bubbles. When a translation needs more space, the caption expands around the bubble, keeping words together. It may cover part of the drawing. On artwork, contrasting labels keep titles and captions legible. Parts of the original lettering can remain visible.

Handwriting, tiny characters, furigana and decorative titles can be missed or misread. Try zooming in and selecting one panel with a little room around it. If there is no space for a readable translation, the original stays visible.

<details>
<summary><strong>Updates</strong></summary>

The installed app checks GitHub Releases on startup. Access to this private repository requires [GitHub CLI](https://cli.github.com/) in its default location and an authorized account signed in with `gh auth login`. Reading works without GitHub CLI.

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
