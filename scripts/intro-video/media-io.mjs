// Keep encoder lifetime and staging independent of Playwright so failures can be tested.
import { spawn } from "node:child_process";
import fs from "node:fs/promises";
import path from "node:path";
import { Readable } from "node:stream";
import { pipeline } from "node:stream/promises";

export async function encode(command, args, frames) {
  const child = spawn(command, args, {
    stdio: [frames ? "pipe" : "ignore", "ignore", "pipe"],
    windowsHide: true,
  });
  let stderr = "";
  let spawnError;
  child.stderr.on("data", (data) => { stderr = (stderr + data.toString()).slice(-8000); });
  child.once("error", (error) => { spawnError = error; });
  const closed = new Promise((resolve) => child.once("close", (code, signal) =>
    resolve(spawnError ?? (code === 0 ? null : new Error(`${command} exited ${code ?? signal}:\n${stderr}`)))));
  const controller = new AbortController();
  try {
    const exited = closed.then((error) => { if (error) throw error; });
    if (frames) {
      const input = pipeline(Readable.from(frames, { objectMode: false }), child.stdin, {
        signal: controller.signal,
      });
      await Promise.all([exited, input]);
    } else {
      await exited;
    }
  } catch (error) {
    // Windows commonly reports EOF rather than EPIPE for a disappearing
    // consumer. Reap it before formatting the diagnostic, without waiting
    // indefinitely for a child which closed stdin but stayed alive.
    if (["EPIPE", "EOF", "ERR_STREAM_PREMATURE_CLOSE"].includes(error.code)) {
      controller.abort();
      if (child.exitCode === null && child.signalCode === null) child.kill();
      const processError = await closed;
      throw (stderr || spawnError) ? (processError ?? error) : error;
    }
    throw error;
  } finally {
    controller.abort();
    if (child.exitCode === null && child.signalCode === null) child.kill();
    await closed;
  }
}

// Generation/validation failures leave every published asset untouched.
// Each final rename is atomic; the set of separate destination files is not.
export async function stageMedia(root, destinations, generate) {
  const realRoot = await fs.realpath(root);
  const stage = await fs.mkdtemp(path.join(realRoot, "encode-"));
  if (path.dirname(await fs.realpath(stage)) !== realRoot) throw new Error("Invalid media staging path");
  const candidates = destinations.map((dest, i) => path.join(stage, `${i}${path.extname(dest)}`));
  try {
    const result = await generate(candidates, stage);
    for (const candidate of candidates) {
      if (!(await fs.stat(candidate)).size) throw new Error(`Empty media: ${candidate}`);
    }
    for (const [i, dest] of destinations.entries()) {
      await fs.rename(candidates[i], dest);
    }
    return result;
  } finally {
    await fs.rm(stage, { recursive: true, force: true });
  }
}
