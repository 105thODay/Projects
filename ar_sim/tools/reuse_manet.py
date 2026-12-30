"""
Usage: python tools/reuse_manet.py [simulator]
       (writes reuse_manet.md)

Rev 8: cells out of range of each other do not share a channel. This sweeps how many cells of 8
contend on one channel (1, 2, 4, 8) against the channel rate, under the two-erasure worst case,
to find the lowest rate each count can live on. Radio latency stays at 0 to 14 ms throughout.
"""
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

exe = sys.argv[1] if len(sys.argv) > 1 else "./ar_sim"
BASE = ["fanout=common", "sharedEncode=1", "lendUrgentShare=0", "repairShareBits=32000", "controlHz=3", "repairHz=0",
        "stateHz=15", "durationS=30", "wire=tak_lean", "align=1", "urgentShareBits=86184", "channel=manet", "manetTail=0"]
COUNTS = (1, 2, 4, 8)
WORKLOADS = (("normal", ["inputMinGapUs=154000"]),
             ("each cell fires together", ["syncPhases=3"]),
             ("each cell fires strings together", ["syncPhases=3", "inputTrain=7", "inputTrainGapUs=154000"]))
RATES = (2, 3, 5, 10, 20)
SEED = re.compile(r"obligations (\d+)\s+onTime (\d+).*L\(P50/P95/P99/max\) (-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+) ms")
LOAD = re.compile(r"airtime ([\d.]+)%")


def run(job):
    count, workload, rate = job
    cells = [f"nodes={8 * count}"] + ([f"cells={count}"] if count > 1 else [])
    done = subprocess.run([exe, "Q2", "3"] + BASE + cells + workload[1] + [f"phyBps={rate * 1000000}"], capture_output=True, text=True)
    seeds = list(SEED.finditer(done.stdout))
    if done.returncode != 0 or len(seeds) != 3:
        return "run failed"
    owed = sum(int(m[1]) for m in seeds)
    late = owed - sum(int(m[2]) for m in seeds)
    worst = max(float(m[6]) for m in seeds)
    busy = max(float(m) for m in LOAD.findall(done.stdout))
    text = f"{worst:.0f} ms, {busy:.0f} % busy" if late == 0 else f"{100 * late / owed:.1f} % late, {busy:.0f} % busy"
    return ("**" + text + "**") if late == 0 else text


jobs = [(count, workload, rate) for workload in WORKLOADS for count in COUNTS for rate in RATES]
with ThreadPoolExecutor(max_workers=2) as pool:
    results = dict(zip([(j[0], j[1][0], j[2]) for j in jobs], pool.map(run, jobs)))
lines = ["# Cells of 8 sharing one channel against the channel rate (MANET channel model, two erasures)", "",
         "Each entry: worst input to effect, or the late share, and channel busy. **Bold** has every input on time. Three 30 s seeds.", ""]
for workload in WORKLOADS:
    lines += [f"## {workload[0]}", "", "| cells on the channel | " + " | ".join(f"{r} Mbit/s" for r in RATES) + " |", "|---|" + "---|" * len(RATES)]
    for count in COUNTS:
        lines.append(f"| {count} ({8 * count} participants) | " + " | ".join(results[(count, workload[0], rate)] for rate in RATES) + " |")
    lines.append("")
open("reuse_manet.md", "w").write("\n".join(lines))
print("\n".join(lines))
