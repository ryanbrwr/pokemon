#!/usr/bin/env python3
"""Verify retained shard assignment without starting Boat jobs."""

from concurrent.futures import Future
from contextlib import redirect_stderr
from decimal import Decimal
from hashlib import sha256
from importlib.util import module_from_spec, spec_from_file_location
from io import StringIO
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from boat_scheduler import collect_boat_dynamic


class ImmediatePool:
    def submit(self, run, *args):
        future = Future()
        try:
            future.set_result(run(*args))
        except RuntimeError as error:
            future.set_exception(error)
        return future


class BoatSchedulerCheck(unittest.TestCase):
    def test_parallel_lanes_preserve_shard_order(self):
        dispatched = []
        lanes = [(0, 0), (1, 0), (0, 1), (1, 1)]

        def run(index, lane):
            dispatched.append((index, lane))
            return index

        results = collect_boat_dynamic(ImmediatePool(), 8, lanes, run, set(),
                                       physical_slot=lambda lane: lane[0])
        self.assertEqual(results, list(range(8)))
        self.assertEqual(dispatched, list(enumerate(lanes + lanes)))

    def test_failure_quarantines_both_lanes_and_requeues_only_failed_index(self):
        dispatched = []
        quarantined = set()

        def run(index, lane):
            dispatched.append((index, lane))
            if index == 0 and lane == (0, 0):
                raise RuntimeError("lost transport")
            return index, lane

        results = collect_boat_dynamic(ImmediatePool(), 7, [(0, 0), (1, 0), (0, 1), (1, 1)],
                                       run, quarantined, physical_slot=lambda lane: lane[0])
        self.assertEqual(quarantined, {0})
        self.assertEqual([index for index, _ in results], list(range(7)))
        self.assertEqual(results[2], (2, (0, 1)))
        self.assertEqual([index for index, _ in dispatched].count(0), 2)
        self.assertTrue(all(slot == 1 for _, (slot, _) in dispatched[4:]))

    def test_default_dispatch_uses_original_vm_slots(self):
        self.assertEqual(collect_boat_dynamic(ImmediatePool(), 3, [7, 9], lambda index, slot: (index, slot), set()),
                         [(0, 7), (1, 9), (2, 7)])


class TrainWaveCheck(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        spec = spec_from_file_location("train_wave", Path(__file__).with_name("train-wave.py"))
        cls.wave = module_from_spec(spec)
        spec.loader.exec_module(cls.wave)

    def test_start_window_blocks_launch_even_if_the_account_can_start(self):
        quota = {"canStart": True, "nextStartDollars": None, "startWindowFull": {"cause": "ceiling"}}
        self.assertEqual(self.wave.available_boat_slots(quota, 16, Decimal("5")), (0, Decimal("0")))
        quota["nextStartDollars"] = 0.07
        self.assertEqual(self.wave.available_boat_slots(quota, 16, Decimal("5")), (0, Decimal("0")))

    def test_free_starts_still_respect_window_headroom(self):
        quota = {"canStart": True, "nextStartDollars": 0, "startWindowFull": None,
                 "maxActiveSandboxes": 32, "activeSandboxes": 25,
                 "starts": {period: {"remaining": count} for period, count in
                            (("minute", 12), ("hour", 6), ("day", 20))}}
        self.assertEqual(self.wave.available_boat_slots(quota, 16), (6, Decimal("0")))

    def test_small_batch_uses_disjoint_eight_game_shards(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            checkpoint = root / "checkpoint.json"
            checkpoint.write_text("{}")
            args = ["train-wave.py", "2", str(checkpoint), str(checkpoint), "100",
                    "--games-per-update", "64", "--parallel-shards", "8", "--workers-per-shard", "4", "--defer-benchmarks"]
            with (patch.object(self.wave, "DIST", root), patch.object(self.wave, "run_wave") as run,
                  patch.object(sys, "argv", args)):
                self.wave.main()
                options, _ = run.call_args.args
                self.assertEqual(options.games_per_update // options.parallel_shards, 8)

    def test_cli_rejects_two_lanes_without_dynamic_retention_and_eight_games(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            checkpoint = root / "checkpoint.json"
            checkpoint.write_text("{}")
            base = ["train-wave.py", "2", str(checkpoint), str(checkpoint), "100",
                    "--boat", "--boat-only", "--share-boat-pool", "--reuse-boat-wave", "1",
                    "--boat-shards-per-vm", "2", "--defer-benchmarks"]
            dynamic = "--boat-dynamic-shards"
            retained = "--boat-retained-workers"
            shards = ["--parallel-shards", "16"]
            for flags in ([dynamic, retained], [dynamic, *shards], [retained, *shards]):
                with self.subTest(flags=flags), patch.object(sys, "argv", base + flags), redirect_stderr(StringIO()) as stderr:
                    with self.assertRaises(SystemExit) as error:
                        self.wave.main()
                    self.assertEqual(error.exception.code, 2)
                    self.assertIn("Two shards per VM require dynamic retained Boat workers", stderr.getvalue())
            with patch.object(self.wave, "DIST", root), patch.object(self.wave, "run_wave") as run:
                with patch.object(sys, "argv", base + [dynamic, retained, *shards]):
                    self.wave.main()
                self.assertEqual(run.call_args.args[0].boat_shards_per_vm, 2)

    def test_two_sockets_reuse_their_own_daemon_and_release_both(self):
        worker = {"id": "vm-test", "process": None}
        pool = self.wave.WarmBoatPool(Path("source"), Path("wave-2"), retain_native=True, shards_per_vm=2)
        pool.vms[0] = worker

        def mock_boat(args, **kwargs):
            if "--detach" in args:
                lane = int(args[-2].rsplit("-", 1)[1].split(".")[0])
                return subprocess.CompletedProcess(args, 0, json.dumps({"pid": lane + 10}))
            return subprocess.CompletedProcess(args, 0)

        with patch.object(self.wave.subprocess, "run", side_effect=mock_boat) as boat:
            first = pool.retained_socket(worker, 8, 0)
            second = pool.retained_socket(worker, 8, 1)
            self.assertNotEqual(first, second)
            self.assertEqual(pool.retained_socket(worker, 8, 0), first)
            pool.close()
        commands = [call.args[0] for call in boat.call_args_list]
        self.assertEqual([args[-1] for args in commands if "--detach" in args], ["8", "8"])
        self.assertEqual({args[3] for args in commands if "--kill" in args}, {"10", "11"})

    def test_multiplexed_shell_refuses_to_start_an_extra_pool(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            weights = root / "job" / "weights"
            weights.mkdir(parents=True)
            for filename in ("checkpoint.json", "sparring.json"):
                (weights / filename).write_text("{}")
            (root / "full-match").mkdir()
            (root / "full-match" / "run-native.sh").write_text("touch started-another-pool\n")
            digest = sha256(b"{}").hexdigest()
            environment = dict(os.environ, PAC_REQUIRE_RETAINED_NATIVE="1", PAC_RETAINED_NATIVE_SOCKET="")
            result = subprocess.run(["sh", "-c", self.wave.REMOTE, "train-wave", "100", "8",
                                     digest, digest, "1", "job"],
                                    cwd=root, env=environment, capture_output=True, text=True, check=False)
            self.assertEqual(result.returncode, 1)
            self.assertIn("Multiplexed shard requires a successful retained daemon request", result.stderr)
            self.assertFalse((root / "started-another-pool").exists())


if __name__ == "__main__":
    unittest.main()
