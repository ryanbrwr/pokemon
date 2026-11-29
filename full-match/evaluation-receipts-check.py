#!/usr/bin/env python3
"""Check shard receipts and Craft prefix publication with synthetic reports."""

from contextlib import redirect_stdout
from hashlib import sha256
from importlib.util import module_from_spec, spec_from_file_location
from io import StringIO
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from evaluation_receipts import load_receipt, receipt_path, save_receipt


class ShardReceiptCheck(unittest.TestCase):
    def test_exact_identity_and_result_digest(self):
        identity = {"seed": 3524, "games": 8, "checkpointSha256": "a", "opponentSha256": "b",
                    "nativeBundleSha256": "c", "options": ["--rl-eval-best-within-kind"]}
        result = {"pairPoints": [5, 4]}
        with TemporaryDirectory() as directory:
            folder = Path(directory)
            save_receipt(folder, identity, result)
            self.assertEqual(load_receipt(folder, identity), result)
            for key, value in identity.items():
                with self.subTest(key=key):
                    self.assertIsNone(load_receipt(folder, {**identity, key: [value]}))
            path = receipt_path(folder, identity)
            stored = json.loads(path.read_bytes())
            stored["result"]["pairPoints"][0] = 8
            path.write_text(json.dumps(stored))
            self.assertIsNone(load_receipt(folder, identity))


class CraftScreenCheck(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        spec = spec_from_file_location("evaluate_craft", Path(__file__).with_name("evaluate-craft.py"))
        cls.craft = module_from_spec(spec)
        spec.loader.exec_module(cls.craft)

    def run_screen(self, candidate_scores, mode="--prefix-screen"):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            candidate = root / "checkpoint-2.json"
            protected = root / "checkpoint-1.json"
            candidate.write_text('{"candidate":true}')
            protected.write_text('{"incumbent":true}')
            checkpoint_hash = sha256(candidate.read_bytes()).hexdigest()
            protected_hash = sha256(protected.read_bytes()).hexdigest()
            craft_hash = sha256(self.craft.CRAFT.read_bytes()).hexdigest()
            action_hash = sha256((self.craft.ROOT / "full-match/room.ts").read_bytes()).hexdigest()
            (root / "incumbent.json").write_text(json.dumps({
                "checkpoint": str(protected), "checkpointSha256": protected_hash,
                "bestWithinKind": True, "wave": 1,
            }))

            def report(games, checkpoint, scores, new_games):
                seed = self.craft.FIRST_SEED + 1_000_000
                return {
                    "games": games, "seedPairs": games // 2, "firstSeed": self.craft.FIRST_SEED,
                    "pairScores": {str(seed + 20_000 * (i // 8) + i % 8): scores[i] for i in range(games // 2)},
                    "label": "Craft", "bestWithinKind": True, "scriptedControl": True,
                    "checkpointSha256": checkpoint, "opponentSha256": craft_hash, "newGames": new_games,
                    "challengerPlacements": [0] * 7 + [4 * games],
                    "opponentRoundsByStage": {"1": {"win": 1}}, "actionInterfaceSha256": action_hash,
                    "receiptNativeBundleSha256": "canonical",
                }

            for number in (1, 2):
                (root / f"wave-{number}").mkdir()
            (root / "wave-1/craft.json").write_text(json.dumps(report(128, protected_hash, [.25] * 64, 128)))
            dispatched = []

            def compare(command, **kwargs):
                games = int(command[command.index("--games") + 1])
                shards = int(command[command.index("--shards") + 1])
                self.assertEqual(games // shards, 8)
                self.assertIn("--shard-receipts", command)
                new_games = games - (dispatched[-1] if dispatched else 0)
                dispatched.append(games)
                output = Path(command[4])
                output.mkdir(parents=True, exist_ok=True)
                (output / "report.json").write_text(json.dumps(report(games, checkpoint_hash, candidate_scores, new_games)))

            with (patch.object(sys, "argv", ["evaluate-craft.py", "2", mode]),
                  patch.object(self.craft, "DIST", root),
                  patch.object(self.craft.subprocess, "run", side_effect=compare),
                  redirect_stdout(StringIO())):
                self.craft.main()
            screen = next((root / "wave-2").glob("craft-screen-*/screen.json"), root / "wave-2/craft-quick.json")
            return dispatched, json.loads(screen.read_text()), (root / "wave-2/craft.json").exists()

    def test_first_looks_can_reject_without_an_official_report(self):
        for score, expected in [([0] * 64, [32]), ([.25] * 16 + [0] * 48, [32, 64])]:
            with self.subTest(dispatched=expected):
                dispatched, result, published = self.run_screen(score)
                self.assertEqual(dispatched, expected)
                self.assertEqual(result["status"], "rejected")
                self.assertEqual(result["stoppedAfterGames"], expected[-1])
                self.assertLess(result["looks"][-1]["pairedUpperBound"], 0)
                self.assertFalse(published)

    def test_passing_screen_publishes_only_after_full_benchmark(self):
        dispatched, result, published = self.run_screen([.25] * 64)
        self.assertEqual(dispatched, [32, 64, 128])
        self.assertEqual(result["status"], "completed")
        self.assertEqual(result["fullBenchmarkNewGames"], 64)
        self.assertEqual(result["afterScreens"]["games"], 64)
        self.assertTrue(published)

    def test_quick_preview_runs_only_32_games_and_leaves_the_official_score_unset(self):
        dispatched, report, published = self.run_screen([.375] * 16, "--quick")
        self.assertEqual(dispatched, [32])
        self.assertTrue(report["quickPreview"])
        self.assertEqual(report["protectedScore"], .25)
        self.assertEqual(report["pairedMeanDelta"], .125)
        self.assertFalse(published)

    def test_craft_first_requires_a_positive_preview_to_extend(self):
        dispatched, report, published = self.run_screen([.25] * 64, "--craft-first")
        self.assertEqual(dispatched, [32])
        self.assertTrue(report["quickPreview"])
        self.assertFalse(published)
        dispatched, report, published = self.run_screen([.375] * 16 + [.25] * 48, "--craft-first")
        self.assertEqual(dispatched, [32, 64, 128])
        self.assertEqual(report["afterScreens"]["games"], 64)
        self.assertTrue(published)


if __name__ == "__main__":
    unittest.main()
