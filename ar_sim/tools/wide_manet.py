"""
Usage: python tools/wide_manet.py
       (writes wide_manet.md)

Rev 8: session-wide inputs (markers, deletes, anything every participant must show) at 64
participants in 8 cells on the MANET channel at 20 Mbit/s, session tier at 2 Hz. A session-wide
input goes out as the same three copies to the session group; summaries go to the session group
too, with a second, session-wide sequence number, so another cell can ask for what it missed.
Repair is either one frame to each participant that asks (as inside a cell) or one frame to the
session group for all of them.
"""
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

exe = "./ar_sim" if sys.platform != "win32" else "ar_sim.exe"
BASE = ["nodes=64", "cells=8", "sessionHz=2", "fanout=common", "sharedEncode=1", "lendUrgentShare=0", "repairShareBits=32000",
        "controlHz=3", "repairHz=0", "stateHz=15", "durationS=60", "wire=tak_lean", "align=1", "inputMinGapUs=154000",
        "urgentShareBits=86184", "channel=manet", "phyBps=20000000", "manetTail=0"]
SHARES = ((0, 0), (10, 0), (10, 1), (100, 0), (100, 1))
MODE = ("to each asker", "once to all")
TESTS = (("two erasures", "Q2"), ("3 % loss", "R0"), ("10 % loss", "R0 lossProb=0.10"), ("100 ms blackouts", "S0 lossProb=0"))
SEED = re.compile(r"obligations (\d+)\s+onTime (\d+)\s+late (\d+)\s+missing (\d+).*L\(P50/P95/P99/max\) (-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+) ms")
WIDE = re.compile(r"wide: owed (\d+) late (\d+) unapplied (\d+)  worst ([\d.]+) ms  requests (\d+)")
LOAD = re.compile(r"maxRolling (\d+) bits.*airtime ([\d.]+)%")
REPAIR = re.compile(r"repair\(requests/frames\) (\d+)/(\d+)")


def run(job):
    share, test = job
    words = test[1].split()
    text = subprocess.run([exe, words[0], "3"] + BASE + [f"widePct={share[0]}", f"repairCommon={share[1]}", "drainS=10"] + words[1:], capture_output=True, text=True).stdout
    seeds, wides, loads = list(SEED.finditer(text)), list(WIDE.finditer(text)), list(LOAD.finditer(text))
    repairs = list(REPAIR.finditer(text))
    if not seeds:
        return ["no result"] * 7
    owed = sum(int(m[1]) for m in seeds)
    late = owed - sum(int(m[2]) for m in seeds)
    missing = sum(int(m[4]) for m in seeds)
    cross = sum(int(m[1]) for m in wides)
    cross_late = sum(int(m[2]) for m in wides)
    return [f"{owed}", f"{late} ({100 * late / owed:.3f} %)", f"{missing}",
            "none owed" if cross == 0 else f"{cross_late} of {cross} ({100 * cross_late / cross:.3f} %)",
            f"{sum(int(m[1]) for m in repairs)} / {sum(int(m[2]) for m in repairs)}", f"{max(float(m[8]) for m in seeds) / 1000:.2f} s",
            f"{max(int(m[1]) for m in loads) / 1000:.0f} kbit; {max(float(m[2]) for m in loads):.0f} % busy"]


jobs = [(share, test) for test in TESTS for share in SHARES]
with ThreadPoolExecutor(max_workers=2) as pool:
    results = list(pool.map(run, jobs))
lines = ["# Session-wide inputs at 64 participants in 8 cells (MANET channel model, 20 Mbit/s)", "",
         "Three 60 s seeds per row, with a 10 s drain so slow repairs finish. \"Other cells\" counts the obligations to participants outside the owner's cell.", "",
         "| test | session-wide share | repair | obligations | late | never shown | other cells late | requests / repair frames | slowest input to effect | worst rolling second; channel |",
         "|---|---|---|---|---|---|---|---|---|---|"]
for index, job in enumerate(jobs):
    lines.append(f"| {job[1][0]} | {job[0][0]} % | {MODE[job[0][1]]} | " + " | ".join(results[index]) + " |")
open("wide_manet.md", "w").write("\n".join(lines) + "\n")
print("\n".join(lines))
