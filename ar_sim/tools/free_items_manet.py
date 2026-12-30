"""
Usage: python tools/free_items_manet.py [simulator]
       (writes free_items_manet.md)

Rev 8: the 64-participant session with the changes that cost no ledger, on the MANET channel at
20 Mbit/s (latency 0 to 14 ms). Baseline: 8 cells, session tier 2 Hz, summaries 3 Hz, cell-only inputs.
Option A: one group of 64, summaries 5 Hz, with repair to each asker or once to all. Option B: 8 cells,
every input session-wide with repair once to all, at three mixes of session-tier and summary rate.
"""
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

exe = sys.argv[1] if len(sys.argv) > 1 else "./ar_sim"
BASE = ["nodes=64", "fanout=common", "sharedEncode=1", "lendUrgentShare=0", "repairShareBits=32000", "repairHz=0", "stateHz=15",
        "durationS=30", "drainS=10", "wire=tak_lean", "align=1", "urgentShareBits=86184", "channel=manet", "phyBps=20000000", "manetTail=0"]
CONFIGS = (("baseline", ["cells=8", "sessionHz=2", "controlHz=3"]),
           ("A: one group of 64", ["controlHz=5"]),
           ("A2: one group of 64, repair once to all", ["controlHz=5", "repairCommon=2"]),
           ("B: 8 cells, session 5 Hz, summaries 5 Hz", ["cells=8", "sessionHz=5", "controlHz=5", "widePct=100", "repairCommon=1"]),
           ("B2: 8 cells, session 5 Hz, summaries 3 Hz", ["cells=8", "sessionHz=5", "controlHz=3", "widePct=100", "repairCommon=1"]),
           ("B3: 8 cells, session 3 Hz, summaries 5 Hz", ["cells=8", "sessionHz=3", "controlHz=5", "widePct=100", "repairCommon=1"]))
TESTS = (("normal, two erasures", "Q2 inputMinGapUs=154000"),
         ("each cell fires together, two erasures", "Q2 syncPhases=3"),
         ("each cell fires strings, two erasures", "Q2 syncPhases=3 inputTrain=7 inputTrainGapUs=154000"),
         ("all 64 fire at one instant, two erasures", "Q2 syncPhases=2"),
         ("3 % loss", "R0 inputMinGapUs=154000"),
         ("100 ms blackouts", "S0 lossProb=0 inputMinGapUs=154000"))
SEED = re.compile(r"obligations (\d+)\s+onTime (\d+).*L\(P50/P95/P99/max\) (-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+) ms")
AGE = re.compile(r"stateAge\(P50/P95/max\) ([\d.]+)/([\d.]+)/([\d.]+) ms")
SESSION = re.compile(r"sessionAge\(P50/P95/max\) (-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+) ms")
LOAD = re.compile(r"maxRolling (\d+) bits.*airtime ([\d.]+)%")


def run(job):
    config, test = job
    words = test[1].split()
    done = subprocess.run([exe, words[0], "3"] + BASE + config[1] + words[1:], capture_output=True, text=True)
    seeds = list(SEED.finditer(done.stdout))
    if done.returncode != 0 or len(seeds) != 3:
        return ["run failed"] * 5
    owed = sum(int(m[1]) for m in seeds)
    late = owed - sum(int(m[2]) for m in seeds)
    worst = max(float(m[6]) for m in seeds)
    sessions = [float(m[2]) for m in SESSION.finditer(done.stdout) if float(m[2]) >= 0]
    loads = list(LOAD.finditer(done.stdout))
    return [f"{owed}", "on time" if late == 0 else f"{late} ({100 * late / owed:.2f} %)", f"{worst:.0f} ms" if worst < 1000 else f"{worst / 1000:.2f} s",
            f"{max(float(m[2]) for m in AGE.finditer(done.stdout)):.0f} ms" + (f" / {max(sessions):.0f} ms" if sessions else " / none"),
            f"{max(int(m[1]) for m in loads) / 1000:.0f} kbit; {max(float(m[2]) for m in loads):.0f} % busy"]


jobs = [(config, test) for test in TESTS for config in CONFIGS]
with ThreadPoolExecutor(max_workers=2) as pool:
    results = list(pool.map(run, jobs))
lines = ["# 64 participants with the no-ledger-cost changes (MANET channel model, 20 Mbit/s)", "",
         "Three 30 s seeds per row, 10 s drain. Position age is P95 inside the cell / across cells.", "",
         "| test | configuration | obligations | late | worst input to effect | position age, cell / session | worst rolling second; channel |",
         "|---|---|---|---|---|---|---|"]
for index, job in enumerate(jobs):
    lines.append(f"| {job[1][0]} | {job[0][0]} | " + " | ".join(results[index]) + " |")
open("free_items_manet.md", "w").write("\n".join(lines) + "\n")
print("\n".join(lines))
