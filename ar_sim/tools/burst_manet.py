"""
Usage: python tools/burst_manet.py [simulator]
       (writes burst_manet.md)

Rev 9: loss in bursts at a matched mean, and blockages between one and three copy periods.
Eight participants, the November operating point, summaries 5 Hz, MANET channel at 20 Mbit/s
(latency 0 to 14 ms) and the ideal channel beside it. A burst is a bad spell on one directed
link, exponential in length; the link is bad for the stated share of the time.
"""
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

exe = sys.argv[1] if len(sys.argv) > 1 else "./ar_sim"
BASE = ["nodes=8", "fanout=common", "sharedEncode=1", "lendUrgentShare=0", "repairShareBits=32000", "controlHz=5", "repairHz=0",
        "stateHz=15", "durationS=60", "drainS=10", "wire=tak_lean", "align=1", "inputMinGapUs=154000", "urgentShareBits=86184"]
CHANNELS = (("MANET", ["channel=manet", "phyBps=20000000", "manetTail=0"]), ("ideal", []))
BURSTS = (0, 5, 11, 22, 33, 50, 100, 250)
RATES = (0.03, 0.10)
BLOCKS = (11.1, 16.7, 22.2, 25.0, 27.8, 30.6, 33.3)
SEED = re.compile(r"obligations (\d+)\s+onTime (\d+).*L\(P50/P95/P99/max\) (-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+) ms")


def run(args):
    text = subprocess.run([exe] + args, capture_output=True, text=True).stdout
    seeds = list(SEED.finditer(text))
    if len(seeds) != 3:
        return "run failed"
    owed = sum(int(m[1]) for m in seeds)
    late = owed - sum(int(m[2]) for m in seeds)
    worst = max(float(m[6]) for m in seeds)
    return ("on time" if late == 0 else f"{100 * late / owed:.2f} % late") + (f"; {worst:.0f} ms" if worst < 1000 else f"; {worst / 1000:.1f} s")


burst_jobs = [(c, r, b) for c in CHANNELS for r in RATES for b in BURSTS]
block_jobs = [(c, b) for c in CHANNELS for b in BLOCKS]
with ThreadPoolExecutor(max_workers=2) as pool:
    burst = list(pool.map(lambda j: run(["R0", "3"] + BASE + j[0][1] + [f"lossProb={j[1]}", f"lossBurstUs={j[2] * 1000}"]), burst_jobs))
    block = list(pool.map(lambda j: run(["C0", "3"] + BASE + j[0][1] + [f"blockUs={int(j[1] * 1000)}"]), block_jobs))
lines = ["# Burst loss at a matched mean, and blockage length (8 participants)", "",
         "Each entry: share of obligations late, and the slowest input to effect. Three 60 s seeds, 10 s drain.", "",
         "## Loss in bursts", "", "| channel | mean loss | " + " | ".join("independent" if b == 0 else f"{b} ms bursts" for b in BURSTS) + " |",
         "|---|---|" + "---|" * len(BURSTS)]
for c in CHANNELS:
    for r in RATES:
        lines.append(f"| {c[0]} | {100 * r:.0f} % | " + " | ".join(burst[burst_jobs.index((c, r, b))] for b in BURSTS) + " |")
lines += ["", "## A blockage that begins with an input's first copy", "", "| channel | " + " | ".join(f"{b} ms" for b in BLOCKS) + " |", "|---|" + "---|" * len(BLOCKS)]
for c in CHANNELS:
    lines.append(f"| {c[0]} | " + " | ".join(block[block_jobs.index((c, b))] for b in BLOCKS) + " |")
open("burst_manet.md", "w").write("\n".join(lines) + "\n")
print("\n".join(lines))
