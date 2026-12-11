// Renders Otter's Windows-native introduction MP4 (1440x1000 @ 24fps + stereo piano score) and GitHub README GIF (<10 MB).

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { chromium } from "playwright";
import { buildIntroHtml } from "./build-html.mjs";
import { encode, stageMedia } from "./media-io.mjs";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(__dirname, "..", "..");
const TMP_DIR = path.join(REPO_ROOT, ".tmp", "intro-video");
const ASSET_DIR = path.join(TMP_DIR, "assets");
const OUT_DIR = path.join(REPO_ROOT, "output", "intro-video");
const DOCS_ASSETS_DIR = path.join(REPO_ROOT, "docs", "assets");

const DURATION_SEC = 104.0;
const VIDEO_FPS = 24;
const GITHUB_GIF_MAX_BYTES = 9_850_000;

function findSystemBrowser() {
  const candidates = [
    process.env.OTTER_BROWSER_EXE,
    "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
    "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
    "C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe",
  ].filter(Boolean);
  return candidates.find((p) => fs.existsSync(p)) || undefined;
}

const runFfmpeg = (args) => encode("ffmpeg", args);

async function encodeMasterMp4(htmlPath, scorePath, mp4Path) {
  const executablePath = findSystemBrowser();
  const browser = await chromium.launch({ headless: true, ...(executablePath ? { executablePath } : {}) });
  try {
    const context = await browser.newContext({ viewport: { width: 1440, height: 1000 }, deviceScaleFactor: 1 });
    const page = await context.newPage();
    let pageError;
    page.on("pageerror", (err) => { pageError ??= err; });
    const checkPage = () => { if (pageError) throw pageError; };

    const renderUrl = `${pathToFileURL(htmlPath).href}?render=1`;
    await page.goto(renderUrl, { waitUntil: "load" });
    checkPage();
    await page.waitForFunction(() => window.otterDemo && window.otterDemo.status().ready === true, null, { timeout: 15000 });
    const status = await page.evaluate(() => window.otterDemo.status());
    if (status.failed && status.failed.length > 0) {
      throw new Error(`Failed to decode embedded assets: ${status.failed.join(", ")}`);
    }
    await page.evaluate(() => {
      for (let sec = 0; sec <= window.otterDemo.duration; sec += 0.25) window.otterDemo.seek(sec);
      window.otterDemo.seek(0);
    });

    const ffArgs = [
      "-y",
      "-f", "image2pipe",
      "-vcodec", "mjpeg",
      "-framerate", String(VIDEO_FPS),
      "-i", "-",
      "-i", scorePath,
      "-c:v", "libx264",
      "-preset", "medium",
      "-crf", "17",
      "-pix_fmt", "yuv420p",
      "-c:a", "aac",
      "-b:a", "192k",
      "-ar", "48000",
      "-ac", "2",
      "-movflags", "+faststart",
      "-shortest",
      mp4Path,
    ];
    const totalFrames = Math.round(DURATION_SEC * VIDEO_FPS);
    const started = Date.now();
    async function* frames() {
      checkPage();
      for (let i = 0; i < totalFrames; i++) {
        const t = Math.min(DURATION_SEC, i / VIDEO_FPS);
        await page.evaluate((sec) => window.otterDemo.seek(sec), t);
        const buf = await page.screenshot({
          type: "jpeg",
          quality: 95,
          clip: { x: 0, y: 0, width: 1440, height: 1000 },
        });
        checkPage();
        yield buf;
        if ((i + 1) % 300 === 0 || i + 1 === totalFrames) {
          const elapsed = ((Date.now() - started) / 1000).toFixed(1);
          console.log(`[intro-video] Rendered frame ${i + 1}/${totalFrames} (${t.toFixed(1)}s) in ${elapsed}s`);
        }
      }
    }
    await encode("ffmpeg", ffArgs, frames());
    checkPage();
  } finally {
    await browser.close();
  }
}

async function encodeReadmeGif(mp4Path, gifPath, stage) {
  const presets = [
    { width: 864, height: 600, fps: 8, colors: 176 },
    { width: 816, height: 566, fps: 8, colors: 160 },
    { width: 768, height: 534, fps: 8, colors: 144 },
    { width: 720, height: 500, fps: 8, colors: 128 },
  ];
  for (const preset of presets) {
    const palettePath = path.join(stage, `palette-${preset.width}-${preset.colors}.png`);
    const scaleFilter = `fps=${preset.fps},scale=${preset.width}:${preset.height}:flags=lanczos,hqdn3d=0:0:3:3`;
    await runFfmpeg([
      "-y", "-i", mp4Path,
      "-vf", `${scaleFilter},palettegen=max_colors=${preset.colors}:stats_mode=full`,
      palettePath,
    ]);
    await runFfmpeg([
      "-y", "-i", mp4Path, "-i", palettePath,
      "-lavfi", `${scaleFilter}[x];[x][1:v]paletteuse=dither=none:diff_mode=rectangle`,
      "-gifflags", "+transdiff",
      "-loop", "0",
      gifPath,
    ]);
    const size = fs.statSync(gifPath).size;
    console.log(`[intro-video] GIF candidate (${preset.width}x${preset.height} @ ${preset.fps}fps, ${preset.colors} colors): ${(size / (1024 * 1024)).toFixed(2)} MiB`);
    if (size <= GITHUB_GIF_MAX_BYTES) {
      return size;
    }
  }
  throw new Error(`GIF exceeded GitHub Camo budget (${GITHUB_GIF_MAX_BYTES} bytes) across all presets.`);
}

async function main() {
  fs.mkdirSync(TMP_DIR, { recursive: true });
  fs.mkdirSync(OUT_DIR, { recursive: true });
  fs.mkdirSync(DOCS_ASSETS_DIR, { recursive: true });

  console.log("[intro-video] Extracting archived high-res illustrations and piano score…");
  execFileSync("python", [path.join(__dirname, "extract-assets.py"), ASSET_DIR], {
    cwd: REPO_ROOT,
    stdio: "inherit",
  });
  const manifest = JSON.parse(fs.readFileSync(path.join(ASSET_DIR, "manifest.json"), "utf8"));

  const htmlPath = path.join(OUT_DIR, "otter-demo.html");
  fs.writeFileSync(htmlPath, buildIntroHtml(manifest.dataUris, manifest.scoreVersion), "utf8");
  console.log(`[intro-video] Wrote interactive HTML stage: ${htmlPath}`);

  const mp4Path = path.join(DOCS_ASSETS_DIR, "otter-intro.mp4");
  const gifPath = path.join(DOCS_ASSETS_DIR, "otter-workflow-demo.gif");
  const outputs = [mp4Path, gifPath, path.join(OUT_DIR, "otter-intro.mp4")];
  const [mp4Bytes, gifBytes] = await stageMedia(TMP_DIR, outputs, async ([mp4, gif, copy], stage) => {
    await encodeMasterMp4(htmlPath, manifest.files.score, mp4);
    const size = await encodeReadmeGif(mp4, gif, stage);
    fs.copyFileSync(mp4, copy);
    return [fs.statSync(mp4).size, size];
  });
  console.log(`[intro-video] Master MP4 ready: ${mp4Path} (${(mp4Bytes / (1024 * 1024)).toFixed(2)} MiB)`);

  console.log(`[intro-video] README GIF ready: ${gifPath} (${gifBytes} bytes)`);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
