"""Check a full matched study and print the results, using only the Python standard library."""
from collections import defaultdict
from pathlib import Path
from statistics import median
import json
import sys

from run import plan


def check(rows):
    cases = list(plan())
    assert len(cases) == len(rows) == 45, f"expected 45 runs, got {len(rows)}"
    for case, r in zip(cases, rows):
        arm, n, seed, sec, phase, scope = case
        assert tuple(r[k] for k in ("arm", "n", "seed", "seconds", "phase", "scope")) == case
        local = n if scope == "full" else 1
        # At these durations every live sender emits 21 steady frames per second,
        # plus three urgent copies per scored second. No calibration before 5 s.
        cell = 15 * (1 + sec)
        wide = 6 * (1 + sec) + 3 * sec
        assert r["tx"] == local * (cell + wide) and r["cell"] == local * cell
        assert r["rx"] == r["expected_rx"] == local * (8 * cell + n * wide)
        assert r["replay_tx"] == (7 * cell + (n - 1) * wide if scope == "focus" else 0)
        assert r["events"] == local * (n - 1) * sec
        assert r["ticks"] == local * sec * 90
        assert r["updates"] <= r["datagrams"] <= r["rx"]
        assert 0 <= r["over_1ms"] <= r["events"]
        assert 0 <= r["late_ticks"] <= r["ticks"]
        assert 0 < r["peak_bits"] <= 200000 and 0 < r["submitted_peak"] <= 200000
        assert r["cpu_us"] > 0 and r["wall_us"] > 0
        for field in ["errors", "duplicate", "missing", "repair_tx", "deferred"]:
            assert r[field] == 0, (case, field, r[field])
        batch = 16 if arm == "R1" else 1
        assert r["rx_calls"] * batch >= r["rx"]
        assert r["tx_calls"] <= r["tx"] <= r["tx_calls"] * batch
        for key, values in r.items():
            if key.endswith("_ns"):
                if key == "replay_lag_ns" and scope == "full":
                    assert values is None
                    continue
                assert len(values) == 4 and min(values) >= 0 and values == sorted(values)
    return rows


def summary(rows):
    groups = defaultdict(list)
    for r in rows:
        groups[r["scope"], r["n"], r["phase"], r["arm"]].append(r)
    lines = [
        "| Mode | Peers | Phase | Arm | P50 ms | P99 ms | P99 range ms | >1 ms | RX calls / 100 packets | CPU s |",
        "|---|---:|---|---|---:|---:|---:|---:|---:|---:|",
    ]
    for (scope, n, phase, arm), sample in sorted(groups.items(), key=lambda t: (
            t[0][0] == "focus", t[0][1], t[0][2], ["R0", "Immediate", "R1"].index(t[0][3]))):
        assert len(sample) == 3
        p50 = median(r["urgent_ns"][0] / 1e6 for r in sample)
        p99 = [r["urgent_ns"][2] / 1e6 for r in sample]
        slow = 100 * sum(r["over_1ms"] for r in sample) / sum(r["events"] for r in sample)
        calls = 100 * sum(r["rx_calls"] for r in sample) / sum(r["rx"] for r in sample)
        cpu = median(r["cpu_us"] for r in sample) / 1e6
        lines.append(f"| {scope} | {n} | {phase} | {arm} | {p50:.3f} | {median(p99):.3f} | "
                     f"{min(p99):.3f}–{max(p99):.3f} | {slow:.1f}% | {calls:.1f} | {cpu:.3f} |")
    return "\n".join(lines)


if __name__ == "__main__":
    path = Path(sys.argv[1] if len(sys.argv)>1 else "results.jsonl")
    data = check([json.loads(s) for s in path.read_text().splitlines()])
    print(summary(data))
    print()
    print(f'{len(data)} runs, {sum(r["events"] for r in data):,} urgent deliveries, '
          f'{sum(r["rx"] for r in data):,} datagram receipts. '
          f'Peak ledger {max(r["peak_bits"] for r in data):,} bits. '
          f'Peak by send completion {max(r["submitted_peak"] for r in data):,} bits.')
    for candidate, baseline in [("Immediate", "R0"), ("R1", "R0"), ("R1", "Immediate")]:
        def index(arm):
            return {(r["scope"],r["phase"],r["n"],r["seed"]):r for r in data if r["arm"] == arm}
        a, b = index(candidate), index(baseline)
        assert a.keys() == b.keys() and len(a) == 15
        counts = [sum(a[k]["urgent_ns"][i] < b[k]["urgent_ns"][i] for k in a) for i in (0,2)]
        print(f"{candidate} vs {baseline} lower P50 in {counts[0]}/15 and lower P99 in {counts[1]}/15")
