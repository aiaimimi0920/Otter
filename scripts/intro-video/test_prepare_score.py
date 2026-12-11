"""Verify score provenance failures without downloading or transcoding media."""
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import prepare_score as score


class StudioScoreTests(unittest.TestCase):
    def test_unavailable_source_cannot_relabel_legacy_audio(self):
        root = Path(__file__).resolve().parents[2] / ".tmp"
        root.mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=root) as temp:
            output = Path(temp)
            target = output / "studio-score.mp3"
            stamp = output / "studio-score.version"
            target.write_bytes(b"existing legacy fixture")
            legacy = score.SCORE_VERSION + "-offline-fallback"
            stamp.write_text(legacy, encoding="utf-8")
            with patch.object(score, "_obtain_verified_flac", return_value=None), \
                    patch.object(score, "_master_spliced_studio_flac") as master:
                with self.assertRaisesRegex(RuntimeError, "Verified studio score unavailable"):
                    score.ensure_studio_score(output)
                master.assert_not_called()
            self.assertEqual(target.read_bytes(), b"existing legacy fixture")
            self.assertEqual(stamp.read_text(encoding="utf-8"), legacy)

    def test_verified_master_is_stamped_only_after_success(self):
        root = Path(__file__).resolve().parents[2] / ".tmp"
        root.mkdir(exist_ok=True)
        with tempfile.TemporaryDirectory(dir=root) as temp:
            output = Path(temp)
            source = output / "verified.flac"
            with patch.object(score, "_obtain_verified_flac", return_value=source), \
                    patch.object(score, "_master_spliced_studio_flac",
                                 side_effect=RuntimeError("encoder failed")):
                with self.assertRaisesRegex(RuntimeError, "encoder failed"):
                    score.ensure_studio_score(output)
            self.assertFalse((output / "studio-score.version").exists())


if __name__ == "__main__":
    unittest.main()
