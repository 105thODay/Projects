"""
Usage: python tools/cellsize_manet.py [simulator]
       (writes cellsize_manet.md)

Rev 8: 64 participants split into cells of 4, 8, 16, 32 and one group of 64, on the MANET channel
model (latency 0 to 14 ms), under the two-erasure worst case. Cells above one get the 2 Hz session
tier. Each cell fires together, or all 64 do; a string is seven pulls 154 ms apart.
"""
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

exe = sys.argv[1] if len(sys.argv) > 1 else "./ar_sim"
BASE = ["nodes=64", "fanout=common", "sharedEncode=1", "lendUrgentShare=0", "repairShareBits=32000", "controlHz=3", "repairHz=0",
        "stateHz=15", "durationS=30", "wire=tak_lean", "align=1", "urgentShareBits=86184", "channel=manet", "manetTail=0"]
SIZES = (4, 8, 16, 32, 64)
WORKLOADS = (("normal", ["inputMinGapUs=154000"]),
             ("each cell fires together", ["syncPhases=3"]),
             ("each cell fires strings together", ["syncPhases=3", "inputTrain=7", "inputTrainGapUs=154000"]),
             ("all 64 fire at one instant", ["syncPhases=2"]))
RATES = (20, 50)
SEED = re.compile(r"obligations (\d+)\s+onTime (\d+).*L\(P50/P95/P99/max\) (-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+) ms")
LOAD = re.compile(r"maxRolling (\d+) bits.*airtime ([\d.]+)%")
AGE = re.compile(r"stateAge\(P50/P95/max\) ([\d.]+)/([\d.]+)/([\d.]+) ms")


def run(job):
    size, workload, rate = job
    cells = ["cells=%d" % (64 // size), "sessionHz=2"] if size < 64 else []
    done = subprocess.run([exe, "Q2", "3"] + BASE + cells + workload[1] + [f"phyBps={rate * 1000000}"], capture_output=True, text=True)
    seeds = list(SEED.finditer(done.stdout))
    if done.returncode != 0 or len(seeds) != 3:
        return "run failed"
    owed = sum(int(m[1]) for m in seeds)
    late = owed - sum(int(m[2]) for m in seeds)
    worst = max(float(m[6]) for m in seeds)
    text = f"{worst:.0f} ms" if late == 0 else f"{100 * late / owed:.1f} % late, {worst:.0f} ms"
    return ("**" + text + "**") if late == 0 else text


jobs = [(size, workload, rate) for rate in RATES for workload in WORKLOADS for size in SIZES]
with ThreadPoolExecutor(max_workers=2) as pool:
    results = dict(zip([(j[0], j[1][0], j[2]) for j in jobs], pool.map(run, jobs)))
lines = ["# Cell size at 64 participants (MANET channel model, two erasures)", "",
         "Each entry: worst input to effect, with the late share when any input is late. **Bold** has every input on time. Three 30 s seeds.", ""]
for rate in RATES:
    lines += [f"## {rate} Mbit/s", "", "| workload | " + " | ".join(f"{64 // s} cells of {s}" if s < 64 else "one group of 64" for s in SIZES) + " |",
              "|---|" + "---|" * len(SIZES)]
    for workload in WORKLOADS:
        lines.append(f"| {workload[0]} | " + " | ".join(results[(size, workload[0], rate)] for size in SIZES) + " |")
    lines.append("")
open("cellsize_manet.md", "w").write("\n".join(lines))
print("\n".join(lines))
