# Otter Intro Video Script & Generator

This directory contains the reproducible 5-act storyboard, CC0 Bösendorfer concert-grand soundtrack mastering pipeline, and Playwright/FFmpeg renderer for Otter's product introduction video (`docs/assets/otter-intro.mp4`) and GitHub README inline workflow animation (`docs/assets/otter-workflow-demo.gif`).

It preserves the beloved mascot artwork from `archive/webview-main:docs/assets/otter-workflow-demo.zip` while upgrading the visual environment to **Daylight Studio & Editorial Pearl Windows 11 desktops** (replacing flat grey backdrops), pairing with **Kimiko Ishizaka's 96 kHz / 24-bit Teldex Studio Berlin recording of J.S. Bach's *Prelude No. 1 in C major, BWV 846*** (CC0 1.0 Public Domain, harmonically edited to resolve onto the final C-major tonic chord on the Outro Card), and showcasing **Windows-native Otter's complete feature set**.

## 5-Act Storyboard (`104.0 s` · `1440 × 1000`)

| Time (`s`) | Act / Chapter | Visual Action & Native Features Showcased | HUD Cue |
| --- | --- | --- | --- |
| `0.0 – 2.7` | **Intro Card** | Luminous Daylight Titanium & Aurora Mist canvas (`#F2F6FC` → `#E2ECE9`), glowing 4-corner Otter mark, **Otter** title, *"Capture it. Pin it. Make it yours."*, and 5 capability pills. | — |
| `2.7 – 12.0` | **1/5 · Smart Capture, Live Pin & Redact** | Hovering over the gallery triggers **UI Element Snapping** (`Wheel ↑/↓`). `Ctrl+1` drags an `800 × 1140` region with the **Pixel Loupe (`Z`)** (`#687C6C · sRGB`). Releasing pins with Windows 11 DWM elevation shadow, measures with **`Alt+R` Pixel Ruler**, overwrites a secret token via **Irreversible Solid Pixel Redaction** (`Alt+Drag`), translates `"好女孩"` → `"Good girl"` (`Ctrl+5`), and docks a **`Ctrl+2` 60 fps Live Pin** (`✎ Alt+B Board`, staying live while minimized). | `Ctrl + 1 · Snap & Loupe` · `Alt + R · Pixel Ruler` · `Alt + Drag · Solid Redact` · `Ctrl + 5` · `Ctrl + 2 · Live Pin` |
| `12.0 – 48.0` | **2/5 · Loom Visual Nodes & A/B Compare** | `Shift+1` opens the native right-angle dark Art menu to attach **Remove Background**, folds the source into a `128 × 128` mini-pin, chains **Color Transfer**, zooms (`Ctrl+Scroll`), queries **Image Search** (`Tab` → `"Vast starry sky"` → `Enter` → `#2 · Violet night`), wires dual-cased glowing cables, dims upstream pins (`Alt+Scroll` opacity with `≥5%` floor lock), cleans node chrome (`Ctrl+Shift+4`), live-grades `Gamma / Exposure / Contrast` (`Tab`), and sweeps **Native A/B Pixel Compare (`Wipe · Blink · Heat`)** across Before vs Graded output. | `Shift + 1` · `Ctrl + Scroll` · `Tab` · `Enter` · `Alt + Scroll` · `Ctrl + Shift + 4` · `A/B Compare · Wipe` |
| `48.0 – 73.5` | **3/5 · Two-Way Projection & 2.5× Review** | `Ctrl+E` opens Pin Settings, enables **Two-way sync**, and projects from **This computer (Daylight Studio)** to **Studio desktop (Editorial Pearl)**. Receiver accepts, opens a **`2.5×` Detail Magnifier lens** over the 4-fingered paw, stamps a **`!` Issue Review Badge (`N`)**, and places a **3-Stage Callout Leader Bubble (`X`)** (`"Missing fingers"`). Bidirectional packets sync marks back to the sender, who clears them (`Delete`). | `Ctrl + E` · `2.5× Magnifier` · `Enter · Callout Bubble` · `Delete` |
| `73.5 – 92.5` | **4/5 · 3× Pixel Brush Repair & Pass Stamp** | Sender opens a live **`3.0×` Pixel Repair Loupe** alongside the pin, erases (`W`) the flawed paw, sketches a 5-finger outline with **Pencil (`B`, `#743C59`)**, fills and shades with **Brush (`J`, `#FFE6F1` / `#EFBDD4`)**, and stamps a green **`✓` Pass Review Badge**. | `W / B / J · 3× Brush Repair` |
| `92.5 – 101.1` | **5/5 · 60fps Record, Beautify & AI Export** | Repair syncs live to **Studio desktop**, previews the **60 fps Region Recording 2.0 HUD Capsule** (`MP4 · GIF · WebP · ✎ Board`), **Beautified Frame & Blind Watermark (`DCT/DWT`)**, and **`✓ AI Local PNG Path`** handoff, then exports a beautified PNG via **`Shift` + Drag** into `Pictures › Otter exports`. | `60fps Record · AI PNG Path` · `Shift + Drag · Export PNG` |
| `101.1 – 104.0` | **Outro Card** | Daylight Titanium finale card with glowing Otter mark, *"Turn your desktop into a creative workspace."*, and `github.com/aiaimimi0920/Otter`. | — |

## Module Ownership

- `prepare_score.py` — Verifies (SHA-256 `500152e3...4a56c`) and masters Kimiko Ishizaka's CC0 1.0 *Open Well-Tempered Clavier* Bösendorfer 290 Imperial studio recording of J.S. Bach's *Prelude No. 1 in C major, BWV 846* into a `104.0 s` `48 kHz` stereo EBU-R128 soundtrack (`studio-score.mp3`), seamlessly joining Measure 20 and Measure 32's identical `C7` sustain so Measure 35's final rolled C-major chord lands on the `101.1 – 104.0 s` Outro Card.
- `extract-assets.py` — Extracts reusable mascot illustrations from `archive/webview-main:docs/assets/otter-workflow-demo.zip` and pairs them with `studio-score.mp3` in `.tmp/intro-video/assets/`.
- `stage-wallpapers.mjs` — Daylight Sky & Editorial Pearl layered wallpapers, frosted Windows 11 taskbars, DWM shadows, and intro/outro cards.
- `stage-defs-and-scene.mjs` — SVG `<defs>`, dual-monitor studio, UI snap, pixel loupe, solid redaction, Live Pin card, Loom node graph, and A/B Pixel Compare split-wipe.
- `stage-overlays.mjs` — Native right-angle dark edit strips, `2.5×` Detail Magnifier, `3.0×` Live Repair Loupe, callout bubble, review stamps, 60 fps Record HUD, AI PNG path toast, and HUD chrome.
- `timeline-capture-and-nodes.mjs` & `timeline-collab-and-export.mjs` — Deterministic state functions and normalized `104.0 s` editorial curve with mathematically locked HUD/chapter cues.
- `render-state.mjs` — Restores omitted properties to the initial SVG values, keeping replay and random seeking independent of earlier frames.
- `build-html.mjs` & `render.mjs` — Builds `output/intro-video/otter-demo.html` and renders `docs/assets/otter-intro.mp4` (`1440 × 1000`, `24 fps`, H.264 + 48 kHz stereo AAC) plus `docs/assets/otter-workflow-demo.gif` (`< 10 MB`).

## Regenerating Outputs

```powershell
node scripts/intro-video/render.mjs
```

Publishing requires the SHA-256-verified studio recording; unavailable downloads fail
closed rather than substituting unverified archive audio under the studio attribution.
For offline builds, set `OTTER_INTRO_SCORE_SOURCE` to the verified local FLAC.
Existing generated videos are not rewritten by the regression tests:

```powershell
node --test scripts/intro-video/*.test.mjs
python -m unittest discover -s scripts/intro-video -p test_prepare_score.py
```
