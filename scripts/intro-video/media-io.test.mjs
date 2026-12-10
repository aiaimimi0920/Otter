import assert from "node:assert/strict";
import fs from "node:fs/promises";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { encode, stageMedia } from "./media-io.mjs";

test("child failure under backpressure retains the encoder diagnostic", { timeout: 5000 }, async () => {
  async function* frames() {
    for (let i = 0; i < 16; i++) yield Buffer.alloc(1024 * 1024);
  }
  await assert.rejects(
    encode(process.execPath, ["-e", "console.error('encoder rejected frame'); process.exitCode = 9;"], frames()),
    /encoder rejected frame/,
  );
});

test("a failed frame producer stops the owned child instead of leaving it alive", { timeout: 5000 }, async () => {
  async function* frames() {
    yield Buffer.from("frame");
    throw new Error("screenshot failed");
  }
  await assert.rejects(
    encode(process.execPath, ["-e", "process.stdin.resume(); setInterval(() => {}, 1000);"], frames()),
    /screenshot failed/,
  );
});

test("failure to start the encoder preserves the spawn error", { timeout: 5000 }, async () => {
  async function* frames() {
    yield Buffer.from("frame");
  }
  const missing = path.join(path.dirname(process.execPath), "otter-missing-encoder-fixture.exe");
  await assert.rejects(encode(missing, [], frames()), { code: "ENOENT" });
});

test("failed generation keeps existing media and successful staging replaces it", async () => {
  const repo = await fs.realpath(fileURLToPath(new URL("../../", import.meta.url)));
  const scratchPath = path.join(repo, ".tmp");
  await fs.mkdir(scratchPath, { recursive: true });
  const scratch = await fs.realpath(scratchPath);
  assert.equal(path.dirname(scratch), repo);
  const root = await fs.mkdtemp(path.join(scratch, "intro-media-test-"));
  try {
    const outputs = ["intro.mp4", "readme.gif"].map((name) => path.join(root, name));
    for (const dest of outputs) await fs.writeFile(dest, "old");
    await assert.rejects(stageMedia(root, outputs, async ([mp4, gif]) => {
      await fs.writeFile(mp4, "new mp4");
      await fs.writeFile(gif, "too large");
      throw new Error("GIF budget exceeded");
    }), /GIF budget exceeded/);
    assert.deepEqual(await Promise.all(outputs.map((p) => fs.readFile(p, "utf8"))), ["old", "old"]);
    await stageMedia(root, outputs, async ([mp4, gif]) => {
      await fs.writeFile(mp4, "new mp4");
      await fs.writeFile(gif, "new gif");
    });
    assert.deepEqual(await Promise.all(outputs.map((p) => fs.readFile(p, "utf8"))), ["new mp4", "new gif"]);
    assert.deepEqual((await fs.readdir(root)).sort(), ["intro.mp4", "readme.gif"]);
  } finally {
    await fs.rm(root, { recursive: true, force: true });
  }
});
