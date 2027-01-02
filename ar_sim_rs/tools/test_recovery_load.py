"""Accounting tests for the recovery-under-load replay and its recorded matrix."""
import json
from pathlib import Path
import unittest

from recovery_load import BURSTS, CUTS, DEADLINE, DURATION, NS, delays, matrix, obligations, trace


class RecoveryLoad(unittest.TestCase):
    def test_deadline_and_absence(self):
        onsets = {1: NS, 2: NS, 3: NS}
        published = {1: NS + DEADLINE, 2: NS + DEADLINE + 1}
        result = delays(onsets, published)
        self.assertEqual((result["owed"], result["missing"], result["late"]), (3, 1, 1))
        with self.assertRaises(AssertionError):
            delays(onsets, {4: NS})
        with self.assertRaises(AssertionError):
            delays(onsets, {2: NS - 1})

    def test_all_schedules(self):
        counts = {
            8: {"intact": 672, "early": 286, "late": 316, "together": 276},
            64: {"intact": 48384, "early": 44414, "late": 44780, "together": 44292},
        }
        for n, schedules in counts.items():
            for schedule, count in schedules.items():
                kills = {i: at * NS for at, indices in CUTS[schedule] for i in indices}
                for seed in (4101, 4102):
                    self.assertEqual(len(dict(obligations(n, seed, kills))), count)
                    if n == 64:
                        spread = dict(obligations(n, seed, kills, "spread_" + schedule))
                        self.assertEqual(spread.keys(), dict(obligations(n, seed, kills)).keys())

    def test_spread_guard(self):
        for seed in (4101, 4102):
            slots = [trace(i, seed, "spread_late") for i in range(64)]
            for start, times in zip(BURSTS, zip(*slots)):
                self.assertEqual(len(set(times)), 64)
                self.assertGreaterEqual(min(times), start)
                self.assertLessEqual(max(times), DURATION - 500)
                for cuts in CUTS.values():
                    for cut, _ in cuts:
                        self.assertTrue(max(times) <= cut - 100 or min(times) > cut)

    def test_archive(self):
        base = Path(__file__).resolve().parents[1] / "experiments/recovery_load"
        rows = [json.loads(line) for line in (base / "results.jsonl").read_text().splitlines()]
        expected = {(n, seed, arm[0]) for sizes, seeds, arms in matrix(True)
                    for n in sizes for seed in seeds for arm in arms}
        self.assertEqual(len(rows), 48)
        for row in rows:
            n, seed, arm = (row[k] for k in ("peers", "seed", "arm"))
            expected.remove((n, seed, arm))
            signals = {int(i): round(t * NS) for i, t in row["signals_ms"].items()}
            urgent = row["urgent"]
            self.assertEqual(urgent["owed"], sum(1 for _ in obligations(n, seed, signals, arm)))
            self.assertEqual(urgent["late"] + urgent["missing"], sum(row["miss_stages"].values()))
            self.assertEqual(sum(v["count"] for v in row["final_views"]), row["active"])
            self.assertEqual(row["agreement"], len(row["final_views"]) == 1)
            self.assertLessEqual(row["total_peak_bits"], 200_000)
            self.assertLessEqual(row["state_control_peak_bits"], 81_816)
            if row["deleted"]:
                self.assertEqual(row["grants"], 1)
                self.assertEqual(row["markers_ready"], row["active"])
                self.assertTrue(row["agreement"])
        self.assertFalse(expected)


if __name__ == "__main__":
    unittest.main()
