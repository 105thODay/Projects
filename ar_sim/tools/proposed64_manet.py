"""
Usage: python tools/proposed64_manet.py [simulator]
       (writes proposed64_manet.md)

Rev 9: the proposed 64-participant configuration run as one: eight cells of 8 on the MANET channel
at 20 Mbit/s, session tier 3 Hz, summaries 5 Hz to the session group carrying the cell and the
session-wide sequence numbers on the wire, repair once to the session group, and participant 0
changing cell on hearing at 15 s. Two shares of session-wide input: every input, and half
(where the two sequence numbers differ). Each receiver keeps both counts for each owner.
"""
import re
import statistics
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

exe = sys.argv[1] if len(sys.argv) > 1 else "./ar_sim"
SEEDS = 6
BASE = ["nodes=64", "cells=8", "sessionHz=3", "controlHz=5", "repairCommon=1", "moveAtS=15", "moveHear=1", "fanout=common",
        "sharedEncode=1", "lendUrgentShare=0", "repairShareBits=32000", "repairHz=0", "stateHz=15", "durationS=30", "drainS=10",
        "wire=tak_lean", "align=1", "urgentShareBits=86184", "channel=manet", "phyBps=20000000", "manetTail=0"]
SHARES = (100, 50)
TESTS = (("normal, two erasures", "Q2 inputMinGapUs=154000"),
         ("each cell fires strings, two erasures", "Q2 syncPhases=3 inputTrain=7 inputTrainGapUs=154000"),
         ("all 64 fire at one instant, two erasures", "Q2 syncPhases=2"),
         ("3 % loss", "R0 inputMinGapUs=154000"),
         ("10 % loss", "R0 lossProb=0.10 inputMinGapUs=154000"),
         ("100 ms blackouts", "S0 lossProb=0 inputMinGapUs=154000"))
SEED = re.compile(r"obligations (\d+)\s+onTime (\d+)\s+late (\d+)\s+missing (\d+).*L\(P50/P95/P99/max\) (-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+) ms")
AGE = re.compile(r"stateAge\(P50/P95/max\) ([\d.]+)/([\d.]+)/([\d.]+) ms")
SESSION = re.compile(r"sessionAge\(P50/P95/max\) (-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+) ms  move owed (\d+) late (\d+)")
MOVE = re.compile(r"move: switch (-?[\d.]+) ms")
LOAD = re.compile(r"maxRolling (\d+) bits.*airtime ([\d.]+)%")
CODEC = re.compile(r"codec\w* ?(?:errors|mismatch\w*)[ =:]+(\d+)", re.I)


def run(job):
    share, test = job
    words = test[1].split()
    done = subprocess.run([exe, words[0], str(SEEDS)] + BASE + [f"widePct={share}"] + words[1:], capture_output=True, text=True)
    seeds, tiers, moves = list(SEED.finditer(done.stdout)), list(SESSION.finditer(done.stdout)), list(MOVE.finditer(done.stdout))
    if done.returncode != 0 or len(seeds) != SEEDS or len(tiers) != SEEDS:
        return ["run failed"] * 7
    owed = sum(int(m[1]) for m in seeds)
    late = owed - sum(int(m[2]) for m in seeds)
    missing = sum(int(m[4]) for m in seeds)
    worst = max(float(m[8]) for m in seeds)
    times = [float(m[1]) / 1000 for m in moves if float(m[1]) >= 0]
    loads = list(LOAD.finditer(done.stdout))
    return ["on time" if late == 0 else f"{late} of {owed} ({100 * late / owed:.2f} %)", f"{missing}",
            f"{worst:.0f} ms" if worst < 1000 else f"{worst / 1000:.2f} s",
            f"{sum(int(m[5]) for m in tiers)} of {sum(int(m[4]) for m in tiers)}",
            (f"{min(times):.2f} / {statistics.median(times):.2f} / {max(times):.2f} s" if len(times) == SEEDS else f"{SEEDS - len(times)} never switched"),
            f"{max(float(m[2]) for m in AGE.finditer(done.stdout)):.0f} / {max(float(m[2]) for m in tiers):.0f} ms",
            f"{max(int(m[1]) for m in loads) / 1000:.0f} kbit; {max(float(m[2]) for m in loads):.0f} % busy"]


jobs = [(share, test) for share in SHARES for test in TESTS]
with ThreadPoolExecutor(max_workers=2) as pool:
    results = list(pool.map(run, jobs))
lines = ["# The proposed 64-participant configuration, run as one (MANET channel model, 20 Mbit/s)", "",
         f"{SEEDS} seeds of 30 s per row, 10 s drain. Participant 0 changes cell on hearing at 15 s. Switch time is min / median / max.", "",
         "| session-wide share | test | late | never shown | worst input to effect | mover's inputs late | inputs switch after | position age P95, cell / session | worst rolling second; channel |",
         "|---|---|---|---|---|---|---|---|---|"]
for index, job in enumerate(jobs):
    lines.append(f"| {job[0]} % | {job[1][0]} | " + " | ".join(results[index]) + " |")
open("proposed64_manet.md", "w").write("\n".join(lines) + "\n")
print("\n".join(lines))
