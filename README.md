<p align="center"><img src="./native/assets/branding/otter-icon.svg" width="80" height="80" alt="Otter capture icon"></p>
<h1 align="center">Otter</h1>
<p align="center"><strong>Capture it. Pin it. Make it yours.</strong><br>Connect nodes. Create effects. Turn your desktop into a creative workspace.</p>
<p align="center">
  <a href="https://github.com/aiaimimi0920/Otter/releases">Download</a> ·
  <a href="./docs/README.md">Documentation</a> ·
  <a href="./docs/FEATURES.md">Shortcuts</a> ·
  <a href="https://github.com/aiaimimi0920/Otter/issues">Feedback</a>
</p>
<p align="center">
  <a href="./LICENSE"><img src="https://img.shields.io/badge/license-MIT-36564f?style=flat-square" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/platform-Windows_10_%2F_11_x64-36564f?style=flat-square" alt="Windows 10 / 11 x64">
  <img src="https://img.shields.io/badge/engine-Win32_%2B_Direct2D-36564f?style=flat-square" alt="Win32 + Direct2D Native">
  <a href="https://github.com/aiaimimi0920/Otter/actions/workflows/build-otter-exe.yml"><img src="https://github.com/aiaimimi0920/Otter/actions/workflows/build-otter-exe.yml/badge.svg" alt="Build Otter EXE"></a>
</p>
<p align="center">English · <a href="./README.zh-CN.md">简体中文</a></p>

Otter is a free, open-source, Windows-native desktop capture and visual workspace built on Win32, Direct2D and DirectComposition — with zero WebView overhead. Use it standalone for instant screenshots, desktop pinning, precision annotation, pixel measurement and screen recording, or connect it to Loom to wire OCR, translation, visual Art node pipelines and cross-device projection right on your desktop.

Development build: [freeze, compare, review and share](./docs/FEATURES.md). Use `Ctrl+Shift+1` to freeze first, or `Ctrl+1` for the usual region capture. Shortcut configuration UI remains in Loom.

<details open>
<summary><strong>Desktop workflow preview</strong> · Show / hide animation</summary>

<p align="center">
  <img src="./docs/assets/otter-workflow-demo.gif" width="860" alt="Otter native workflow demo: UI-snapped capture with pixel loupe, pixel ruler, solid pixel redaction, 60fps Live Pin, OCR translation, Loom Art node graph, live color grading with A/B pixel comparison wipe, two-way device projection with 2.5x magnifier, callout bubbles and review stamps, 3x loupe brush repair, 60fps recording HUD, AI local PNG path handoff, and Shift+Drag PNG export.">
</p>
<p align="center">
  <sub><a href="./docs/assets/otter-intro.mp4">▶ Watch HD introduction video with sound (MP4 · 1440×1000 · 104 s)</a></sub>
</p>

</details>

[Features](#features) · [Get started](#get-started) · [Development](#development-and-previous-versions) · [Contributing](#contributing)

## Features

- **Smart capture & recording.** Take region (`Ctrl+1`), live (`Ctrl+2`) and scrolling (`Ctrl+3`) captures. Hover to snap UI controls (scroll wheel walks parent/child bounds), inspect colors with the pixel loupe (`Z`), nudge selections by 1 physical pixel with arrow keys, draw on the screen whiteboard, or record regions and windows up to 60 fps (`MP4` with opt-in system audio, or trimmed `GIF` / lossless `WebP`).
- **Desktop pinbench & pixel tools.** Keep references pinned above your work, lock pin geometry (`L`), toggle mouse pass-through (`Ctrl+Alt+4`), adjust opacity (`Alt+Scroll` with an optional 5% floor lock), measure pixel runs and angles (`Alt+R`), stitch 2–16 pins, run A/B pixel comparisons (wipe, blink, heatmap), and filter history or favorites instantly.
- **Live pinned views.** Turn any window or screen region into a live pin (`Ctrl+2`) that keeps updating even when the source window minimizes, annotate live feeds at 60 fps (`Alt+B` OverlayBoard), and forward input to supported windows.
- **Rich editing & redaction.** Press `Ctrl+E` to crop, erase, paint and draw vector shapes or Bézier curves; add wrapped text, 3-stage callout leader bubbles, review stamps (`✓`, `✗`, `!`, `?` and serial badges `N`), spotlights and detail magnifiers. Mosaic defaults to sampling image colors, not secure redaction. For sensitive content switch to **Privacy grid** beside Cell size, or use **solid pixel redaction** (`Alt`-drag snaps to cached OCR lines).
- **Offline OCR & automation.** Static pins index [text, QR codes and barcodes](./docs/features/QR_BARCODE_RECOGNITION.md) locally when idle. Click text to edit, drag to select for copy or redaction, right-click a code to copy its contents, or hold `Alt` to move the pin. With Otter running, use the [CLI](./docs/architecture/overview.md#local-command-line-interface), for example `otter.exe ocr "C:\Images\shot.png" --json`.
- **Vault & AI handoff.** Set a local Vault folder and Markdown template in Naming, then right-click a pin or Quick Access card to save an image and copy its link. On a pin, **Copy flattened PNG path for AI** trims solid margins and limits the long edge to 1568 px by default, without uploading or changing normal exports.
- **Loom visual nodes.** Connect to Loom for structured table and LaTeX preview/export, translation (`Ctrl+5` / `Alt+5`) and node-wired Art pipelines (`Shift+1`, `Tab` live parameters).
- **Cross-device projection & beautified export.** Send static pins or LiveRelay streams to paired, authorized Otter devices (or via QR/link invitations) with opt-in two-way annotation sync. Press `Ctrl+S` for beautified frames, custom gradients, visible or invisible watermarks, and smart paged splitting for long pins — or hold `Shift` and drag a pin straight into File Explorer as a PNG.

[**All features & shortcuts →**](./docs/FEATURES.md) · [Capture, redaction & export reference →](./docs/features/DESKTOP_CAPTURE_EDIT_EXPORT.md)

## Get started

### 1. Download and launch

| Setup mode | What to do |
| --- | --- |
| **Standalone** ([GitHub Releases](https://github.com/aiaimimi0920/Otter/releases)) | Download the Windows 10/11 x64 portable ZIP and its `.sha256` checksum. Extract the entire archive so `otter.exe` stays alongside `otter_live_hover_hook.dll`, then run `otter.exe`. Capture, pinning, editing, rulers, stitching, recording and export work immediately. *(Portable ZIPs are unsigned executables, not installers.)* |
| **With Loom** *(optional)* | Start Loom, install the OCR, translation or Art capability packages you want, then [connect and authorize Otter](./docs/features/LOOM_CONNECTION.md). |

### 2. Core shortcuts at a glance

| Shortcut | Action |
| --- | --- |
| **`Ctrl+1`** / **`Ctrl+2`** / **`Ctrl+3`** | Region capture *(hover to snap controls, `Z` for pixel loupe)* / Live capture / Scrolling capture |
| **`Ctrl+E`** / **`Tab`** | Show or hide the editing toolbar *(`Ctrl+Z` / `Ctrl+Y` undo/redo)* / Expand node & pin parameters |
| **`Alt+R`** / **`L`** / **`Ctrl+Alt+4`** | Measure with pixel & angle ruler / Lock pin position & size / Restore input from mouse pass-through |
| **`Ctrl+4`** / **`Ctrl+5`** · **`Alt+5`** | Copy all text / Run or toggle translation (authorized Loom capability) |
| **`Ctrl+Shift+T`** | Pin the current ordinary region and request translation; keep the pin if Loom is unavailable |
| **`Shift+1`** | Open the Loom Art menu to attach and wire processing nodes |
| **`Ctrl+S`** / **`Shift` + Drag** | Open export & beautify workbench *(PNG, JPEG, WebP, paged split)* / Drag a PNG copy into Explorer |

- **Interface language:** Right-click the tray icon and choose **Language / 语言 → English / 简体中文** to switch immediately without restarting.
- **Capturing administrator windows:** Normally launch `otter.exe` by double-clicking. When you need to capture an elevated window, exit Otter from the tray, right-click the same `otter.exe` and choose **Run as administrator**. This applies only to that run and does not alter sign-in startup; return to a normal launch for Loom and device projection ([session details](./docs/features/DESKTOP_CAPTURE_EDIT_EXPORT.md#administrator-capture)).

[**Complete usage guide →**](./docs/guide/getting-started.md)

## Development and previous versions

`main` is the Windows-native Otter product. See the [build, packaging and verification guide](./docs/development/WINDOWS_NATIVE_BUILD.md). The historical WebView main branch is preserved at Git tag `archive/webview-main`, and existing public release downloads remain unchanged.

## Contributing

Bug reports, translations, documentation improvements and code contributions are welcome.
Start with [wording and translation](./CONTRIBUTING.md#wording-and-translation) and the [repository layout](./docs/architecture/overview.md#2-repository-layout).
Code changes follow the [engineering contribution guide](./CONTRIBUTING.md), and file placement follows the [code organization standard](./docs/development/CODE_ORGANIZATION.md).
Please search [existing issues](https://github.com/aiaimimi0920/Otter/issues) before opening a new report.

## License

Otter-owned code is [MIT licensed](./LICENSE). Third-party dependencies retain their respective [licenses and notices](./THIRD_PARTY_NOTICES.md).
