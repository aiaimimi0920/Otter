"""Prepare the 104.0 s 48 kHz stereo Bösendorfer studio piano score (CC0 1.0 Public Domain)."""
import base64
import hashlib
import io
import os
from pathlib import Path
import re
import subprocess
import urllib.request
import zipfile

import numpy as np

# Work: J.S. Bach — Prelude No. 1 in C major, BWV 846 (Well-Tempered Clavier, Book I)
# Performer: Kimiko Ishizaka (Open Well-Tempered Clavier, Bösendorfer 290 Imperial, Teldex Studio Berlin)
# License: CC0 1.0 Universal (Public Domain Dedication)
SCORE_VERSION = "bach-bwv846-ishizaka-cc0-v3-104s"
COMMONS_FLAC_URL = (
    "https://upload.wikimedia.org/wikipedia/commons/6/6b/"
    "Kimiko_Ishizaka_-_Bach-_Well-Tempered_Clavier%2C_Book_1_-_01_Prelude_No._1_in_C_major%2C_BWV_846.flac"
)
COMMONS_FLAC_SHA256 = "500152e3c652943aeb7dd92c1cfd2fff33b2379c35925a15308f2f91c2d4a56c"
COMMONS_FLAC_MAX_BYTES = 48 * 1024 * 1024
ARCHIVE_REF = "archive/webview-main:docs/assets/otter-workflow-demo.zip"

SAMPLE_RATE = 48000
DURATION_SEC = 104.0


def _sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(256 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def _obtain_verified_flac(out_dir: Path) -> Path | None:
    cached_flac = out_dir / "bach-bwv846-ishizaka-cc0.flac"
    override = os.environ.get("OTTER_INTRO_SCORE_SOURCE")
    if override:
        override_path = Path(override).resolve()
        if _sha256_file(override_path) != COMMONS_FLAC_SHA256:
            raise RuntimeError(f"SHA-256 mismatch for OTTER_INTRO_SCORE_SOURCE: {override_path}")
        return override_path

    if cached_flac.exists() and _sha256_file(cached_flac) == COMMONS_FLAC_SHA256:
        return cached_flac

    req = urllib.request.Request(
        COMMONS_FLAC_URL,
        headers={"User-Agent": "OtterIntroVideoBuilder/1.0 (CC0 Studio Audio Fetch)"},
    )
    try:
        with urllib.request.urlopen(req, timeout=60) as resp:
            data = resp.read(COMMONS_FLAC_MAX_BYTES + 1)
    except OSError:
        return None

    if len(data) > COMMONS_FLAC_MAX_BYTES:
        raise RuntimeError("Downloaded studio FLAC exceeded bounded size cap.")
    if hashlib.sha256(data).hexdigest() != COMMONS_FLAC_SHA256:
        raise RuntimeError("SHA-256 verification failed for downloaded studio FLAC.")
    cached_flac.write_bytes(data)
    return cached_flac


def _master_spliced_studio_flac(flac_path: Path, target_mp3: Path) -> None:
    # Decode 96 kHz / 24-bit studio FLAC to 48 kHz float32 stereo for sample-accurate measure splicing.
    raw = subprocess.check_output(
        ["ffmpeg", "-i", str(flac_path), "-vn", "-ac", "2", "-ar", str(SAMPLE_RATE), "-f", "f32le", "-"],
        stderr=subprocess.DEVNULL,
        timeout=60,
    )
    audio = np.frombuffer(raw, dtype=np.float32).reshape(-1, 2)

    # Splice inside identical C7 pedal sustain: end of Measure 20 beat 2 (E4, 85.928 s) ->
    # start of Measure 32 beat 3 (C2, 139.348 s) so Measure 35's final rolled C-major tonic chord
    # lands at 97.1 s and decays naturally across the 101.1-104.0 s Outro Card.
    idx_start = int(1.280 * SAMPLE_RATE)
    cut_a = int(85.928 * SAMPLE_RATE)
    cut_b = int(139.348 * SAMPLE_RATE)
    xfade = int(0.024 * SAMPLE_RATE)
    total_samples = int(DURATION_SEC * SAMPLE_RATE)

    part_a = audio[idx_start:cut_a].copy()
    n_pre = len(part_a) - xfade
    needed_b = total_samples - n_pre
    part_b = audio[cut_b - xfade : cut_b - xfade + needed_b].copy()
    if len(part_b) < needed_b:
        part_b = np.vstack([part_b, np.zeros((needed_b - len(part_b), 2), dtype=np.float32)])

    w_out = (0.5 * (1.0 + np.cos(np.linspace(0.0, np.pi, xfade, dtype=np.float32))))[:, None]
    spliced = np.zeros((total_samples, 2), dtype=np.float32)
    spliced[:n_pre] = part_a[:n_pre]
    spliced[n_pre : n_pre + xfade] = part_a[n_pre:] * w_out + part_b[:xfade] * (1.0 - w_out)
    spliced[n_pre + xfade :] = part_b[xfade:]

    fade_in = int(0.16 * SAMPLE_RATE)
    spliced[:fade_in] *= np.linspace(0.0, 1.0, fade_in, dtype=np.float32)[:, None]
    fade_out = int(2.0 * SAMPLE_RATE)
    spliced[-fade_out:] *= (0.5 * (1.0 + np.cos(np.linspace(0.0, np.pi, fade_out, dtype=np.float32))))[:, None]

    raw_tmp = target_mp3.with_suffix(".raw.f32")
    try:
        raw_tmp.write_bytes(spliced.astype(np.float32).tobytes())
        subprocess.check_call(
            [
                "ffmpeg", "-y",
                "-f", "f32le", "-ar", str(SAMPLE_RATE), "-ac", "2", "-i", str(raw_tmp),
                "-af", "highpass=f=28,loudnorm=I=-16.5:TP=-1.5:LRA=11",
                "-ar", str(SAMPLE_RATE), "-ac", "2", "-c:a", "libmp3lame", "-b:a", "192k",
                str(target_mp3),
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=60,
        )
    finally:
        raw_tmp.unlink(missing_ok=True)


def _fallback_archive_score(repo_root: Path, target_mp3: Path) -> None:
    raw_zip = subprocess.check_output(["git", "show", ARCHIVE_REF], cwd=repo_root, timeout=60)
    with zipfile.ZipFile(io.BytesIO(raw_zip)) as archive:
        html = archive.read("otter-demo.html").decode("utf-8")
    match = re.search(r"data:audio/mpeg;base64,([A-Za-z0-9+/=]+)", html)
    if not match:
        raise RuntimeError(f"Offline fallback score missing in {ARCHIVE_REF}")
    legacy_tmp = target_mp3.with_suffix(".legacy.mp3")
    try:
        legacy_tmp.write_bytes(base64.b64decode(match.group(1)))
        subprocess.check_call(
            [
                "ffmpeg", "-y", "-i", str(legacy_tmp),
                "-af", f"afade=t=out:st=98.0:d=2.6,apad=whole_dur={DURATION_SEC}",
                "-ar", str(SAMPLE_RATE), "-ac", "2", "-c:a", "libmp3lame", "-b:a", "192k",
                str(target_mp3),
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=60,
        )
    finally:
        legacy_tmp.unlink(missing_ok=True)


def ensure_studio_score(repo_root: Path, out_dir: Path) -> tuple[Path, str]:
    target_mp3 = out_dir / "studio-score.mp3"
    stamp_path = out_dir / "studio-score.version"
    if target_mp3.exists() and stamp_path.exists() and stamp_path.read_text(encoding="utf-8").strip() == SCORE_VERSION:
        return target_mp3, SCORE_VERSION

    flac_path = _obtain_verified_flac(out_dir)
    if flac_path is not None:
        _master_spliced_studio_flac(flac_path, target_mp3)
        version = SCORE_VERSION
    else:
        _fallback_archive_score(repo_root, target_mp3)
        version = f"{SCORE_VERSION}-offline-fallback"
    stamp_path.write_text(version, encoding="utf-8")
    return target_mp3, version
