"""
Usage: python tools/movehear_manet.py [simulator]
       (writes movehear_manet.md)

Rev 8: a cell change driven by hearing, against the timer-driven one. 64 participants in 8 cells,
MANET channel at 20 Mbit/s, session tier at 2 Hz; participant 0 moves from cell 0 to cell 1 at 15 s.
Timer: listens to both cells for 2 s, switches inputs at 1 s, leaves the old group at 2.25 s.
Hearing: sends its summary to the new cell while it listens; switches once it has heard a summary
from every member of the new cell and sent two of its own; leaves the old group 250 ms later.
"""
import re
import statistics
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

exe = sys.argv[1] if len(sys.argv) > 1 else "./ar_sim"
SEEDS = 6
BASE = ["nodes=64", "cells=8", "sessionHz=2", "fanout=common", "sharedEncode=1", "lendUrgentShare=0", "repairShareBits=32000",
        "controlHz=3", "repairHz=0", "stateHz=15", "durationS=30", "wire=tak_lean", "align=1", "inputMinGapUs=154000",
        "urgentShareBits=86184", "channel=manet", "phyBps=20000000", "moveAtS=15"]
TESTS = (("two erasures", "Q2 manetTail=0"), ("3 % loss", "R0 manetTail=0"), ("10 % loss", "R0 lossProb=0.10 manetTail=0"),
         ("30 % loss", "R0 lossProb=0.30 manetTail=0"), ("two erasures, exponential latency", "Q2 manetTail=1"))
MODES = (("timer", "moveHear=0"), ("hearing", "moveHear=1"))
TIERS = re.compile(r"move owed (\d+) late (\d+)  stateCopies (\d+)  moverMaxRolling (\d+) bits")
MOVE = re.compile(r"move: switch (-?[\d.]+) ms after it began to listen  newCellJoined (\d+)  summariesToNewCell (\d+)")


def run(job):
    test, mode = job
    words = test[1].split()
    text = subprocess.run([exe, words[0], str(SEEDS)] + BASE + words[1:] + [mode[1]], capture_output=True, text=True).stdout
    tiers, moves = list(TIERS.finditer(text)), list(MOVE.finditer(text))
    if len(tiers) != SEEDS:
        return ["no result"] * 5
    owed, late = sum(int(m[1]) for m in tiers), sum(int(m[2]) for m in tiers)
    rolling = max(int(m[4]) for m in tiers) / 1000
    if mode[0] == "timer":
        return ["1.00 s (fixed)", "2.25 s (fixed)", "not known to it", f"{late} of {owed}", f"{rolling:.0f} kbit"]
    times = [float(m[1]) / 1000 for m in moves]
    stuck = sum(1 for t in times if t < 0)
    done = [t for t in times if t >= 0]
    joined = min(int(m[2]) for m in moves)
    span = f"{min(done):.2f} / {statistics.median(done):.2f} / {max(done):.2f} s" + (f"; {stuck} never switched" if stuck else "")
    return [span, f"{max(done) + 0.25:.2f} s at worst", f"{joined} of 8 at worst", f"{late} of {owed}", f"{rolling:.0f} kbit"]


jobs = [(test, mode) for test in TESTS for mode in MODES]
with ThreadPoolExecutor(max_workers=2) as pool:
    results = list(pool.map(run, jobs))
lines = ["# A cell change driven by hearing against one driven by a timer (MANET channel model, 20 Mbit/s)", "",
         f"{SEEDS} seeds of 30 s per row. Switch time is min / median / max from when the mover begins to listen to the new cell.", "",
         "| test | trigger | inputs switch after | out of the old group after | new-cell members that know the mover at the switch | mover's inputs late | mover's worst rolling second |",
         "|---|---|---|---|---|---|---|"]
for index, job in enumerate(jobs):
    lines.append(f"| {job[0][0]} | {job[1][0]} | " + " | ".join(results[index]) + " |")
open("movehear_manet.md", "w").write("\n".join(lines) + "\n")
print("\n".join(lines))
