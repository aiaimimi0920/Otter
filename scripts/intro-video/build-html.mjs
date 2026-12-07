// Composes the standalone interactive HTML5 stage and deterministic frame-capture API for Windows-native Otter.

import { buildStageDefsAndWorkspaceSvg } from "./stage-defs-and-scene.mjs";
import { buildOverlaysAndReceiverSvg } from "./stage-overlays.mjs";
import { buildCaptureAndNodesScript } from "./timeline-capture-and-nodes.mjs";
import { buildCollabAndExportScript } from "./timeline-collab-and-export.mjs";

export function buildIntroHtml(dataUris) {
  const stageInnerSvg = buildStageDefsAndWorkspaceSvg(dataUris) + buildOverlaysAndReceiverSvg();
  const timelineJs = buildCaptureAndNodesScript() + buildCollabAndExportScript();

  return `<!doctype html>
<html lang="en">
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Otter — Windows-Native Creative Workbench</title>
<style>
  * { box-sizing: border-box; }
  body { margin: 0; background: #E9F1FA; color: #0F1D2E; font: 14px system-ui, -apple-system, Segoe UI, sans-serif; }
  main { max-width: 1220px; margin: 20px auto; padding: 0 12px; }
  #stage { display: block; width: 100%; height: auto; border-radius: 12px; box-shadow: 0 20px 52px rgba(15, 29, 46, 0.18); background: #E9F1FA; }
  .controls { display: flex; align-items: center; gap: 14px; padding: 16px 4px; }
  button { border: 1px solid #CBD5E1; border-radius: 5px; background: #131C26; padding: 9px 18px; font: inherit; font-weight: 600; color: #F8FAFC; cursor: pointer; }
  button:hover:not(:disabled) { border-color: #16A34A; color: #d9ff38; }
  button:disabled { opacity: 0.5; cursor: default; }
  input[type="range"] { flex: 1; min-width: 60px; accent-color: #16A34A; }
  #clock { min-width: 96px; font-variant-numeric: tabular-nums; text-align: right; font-weight: 600; }
  .audio-controls { display: flex; align-items: center; gap: 12px; margin: 0 4px 14px; color: #334155; font-size: 12.5px; }
  .audio-controls input { flex: none; width: 120px; }
  .note { margin: 0 4px 20px; color: #475569; font-size: 12px; }
  body.render-mode { overflow: hidden; background: #E9F1FA; }
  body.render-mode main { max-width: none; width: 1440px; height: 1000px; margin: 0; padding: 0; }
  body.render-mode #stage { width: 1440px; height: 1000px; border-radius: 0; box-shadow: none; }
  body.render-mode #chrome-ui { display: none; }
</style>
<script>
  if (new URLSearchParams(location.search).get("render") === "1") {
    document.addEventListener("DOMContentLoaded", () => document.body.classList.add("render-mode"));
  }
</script>
<body>
<main>
  <noscript>This interactive workflow preview requires JavaScript.</noscript>
  <svg xmlns="http://www.w3.org/2000/svg" id="stage" viewBox="0 0 1440 1000">${stageInnerSvg}
  </svg>
  <div id="chrome-ui">
    <p id="load-status" role="status" style="margin:12px 4px 0;color:#334155">Loading embedded artwork…</p>
    <div class="controls">
      <button id="play" disabled>Play</button>
      <button id="replay" disabled>Replay</button>
      <input id="seek" aria-label="Timeline" type="range" min="0" max="104" step="0.01" value="0">
      <span id="clock">0.0 / 104.0 s</span>
    </div>
    <div class="audio-controls">
      <button id="sound">Play with sound</button>
      <label for="volume">Volume</label>
      <input id="volume" type="range" min="0" max="0.9" value="0.55" step="0.01" aria-label="Sound volume">
      <span>J.S. Bach — Prelude in C Major, BWV 846 · Kimiko Ishizaka (Bösendorfer 290, CC0 Public Domain) · 48 kHz Stereo</span>
    </div>
    <p class="note">Otter Windows-Native workflow showcase · Illustrated assets and simulated two-device projection.</p>
  </div>
</main>
<script>
${timelineJs}
const scoreData = ${JSON.stringify(dataUris.score)};
const renderOnly = new URLSearchParams(location.search).get("render") === "1";
let soundtrack = null, soundOn = false;
function hush() { if (soundtrack) soundtrack.pause(); }
function soundTick() {
  if (!soundOn || !soundtrack) return;
  if (!playing || t >= playbackDuration) { hush(); return; }
  if (Math.abs(soundtrack.currentTime - t) > 0.18) soundtrack.currentTime = t;
  soundtrack.volume = Number($("volume").value);
  if (soundtrack.paused) soundtrack.play().catch(() => { soundOn = false; $("sound").textContent = "Play with sound"; });
}

let t = 0, playing = false, last = null, raf = 0, ready = false;
const $ = (id) => {
  const node = document.getElementById(id);
  if (!node) throw new Error("Missing animation element: " + id);
  return node;
};
const cache = {};
function render() {
  for (const [id, attrs] of Object.entries(state(t))) {
    for (const [k, v] of Object.entries(attrs)) {
      const key = id + ":" + k;
      if (cache[key] !== v) {
        if (k === "text") $(id).textContent = v;
        else $(id).setAttribute(k, v);
        cache[key] = v;
      }
    }
  }
  $("seek").value = t;
  $("clock").textContent = t.toFixed(1) + " / 104.0 s";
  $("play").textContent = playing ? "Pause" : t >= playbackDuration ? "Finished" : "Play";
}
function stop() { hush(); playing = false; last = null; if (raf) cancelAnimationFrame(raf); raf = 0; render(); }
function frame(now) {
  raf = 0;
  if (!playing) return;
  if (last !== null) t = Math.min(playbackDuration, t + (now - last) / 1000);
  last = now;
  render();
  soundTick();
  if (t >= playbackDuration) { stop(); return; }
  raf = requestAnimationFrame(frame);
}
function start() {
  if (!ready || t >= playbackDuration) return;
  playing = true; last = null; render();
  if (!raf) raf = requestAnimationFrame(frame);
}
$("play").onclick = () => (playing ? stop() : start());
$("replay").onclick = () => { stop(); t = 0; render(); start(); };
$("seek").oninput = () => { hush(); t = Math.max(0, Math.min(playbackDuration, Number($("seek").value))); last = null; render(); };
window.otterDemo = {
  duration: playbackDuration,
  seek: (v) => { hush(); t = Math.max(0, Math.min(playbackDuration, v)); render(); },
  status: () => ({ t, playing, ready, failed }),
};
render();

const assetIds = ["artwork", "cutout", "star-sheet", "violet-art", "hand-skin"];
const pending = new Set(assetIds), failed = [], preloads = [];
const loadStatus = $("load-status");
function unlock(auto) {
  ready = true;
  $("play").disabled = false;
  $("replay").disabled = false;
  if (!renderOnly && auto && !(window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches)) start();
}
function settled(id, err) {
  if (!pending.has(id)) return;
  pending.delete(id);
  if (err) failed.push(id);
  if (pending.size === 0) {
    clearTimeout(loadTimer);
    loadStatus.textContent = failed.length ? "Some embedded assets failed to load." : "Ready · All high-resolution assets loaded.";
    unlock(!failed.length);
  }
}
const loadTimer = setTimeout(() => { loadStatus.textContent = "Assets took longer than expected; controls unlocked."; unlock(false); }, 8000);
for (const id of assetIds) {
  const img = new Image();
  preloads.push(img);
  img.onload = () => settled(id, false);
  img.onerror = () => settled(id, true);
  img.src = $(id).getAttribute("href");
  if (img.complete && img.naturalWidth) settled(id, false);
}
$("sound").onclick = async () => {
  if (soundOn) { soundOn = false; hush(); $("sound").textContent = "Play with sound"; return; }
  try {
    if (!soundtrack) soundtrack = new Audio(scoreData);
    if (t >= playbackDuration) t = 0;
    soundtrack.currentTime = t;
    soundtrack.volume = Number($("volume").value);
    await soundtrack.play();
    soundOn = true;
    $("sound").textContent = "Mute sound";
    start();
  } catch {
    soundOn = false;
    $("sound").textContent = "Play with sound";
  }
};
$("volume").oninput = () => { if (soundtrack) soundtrack.volume = Number($("volume").value); };
</script>
</body>
</html>
`;
}
