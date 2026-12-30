"""
Usage: python tools/multihop_manet.py
       (writes multihop_manet.md)

Rev 8: one participant out of the others' range. Participant 0 reaches its cell only through
participant 1's radio, which forwards below the application (no NET-002 charge) after a second
radio latency and a second turn on the channel. November operating point, MANET channel at
20 Mbit/s. "Far pairs" are the 12 owner-recipient pairs that cross the relay hop.
"""
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

exe = "./ar_sim" if sys.platform != "win32" else "ar_sim.exe"
BASE = ["fanout=common", "sharedEncode=1", "lendUrgentShare=0", "repairShareBits=32000", "controlHz=3", "repairHz=0", "stateHz=15",
        "durationS=60", "wire=tak_lean", "align=1", "inputMinGapUs=154000", "urgentShareBits=86184", "channel=manet",
        "phyBps=20000000", "farNode=1"]
LAYOUTS = (("8 participants, one cell", ["nodes=8"]), ("64 participants, 8 cells, session tier 2 Hz", ["nodes=64", "cells=8", "sessionHz=2"]))
TESTS = (("clean", "Q0"), ("one erasure", "Q1"), ("two erasures", "Q2"), ("3 % loss", "R0"))
TAILS = (("0 to 14 ms", "manetTail=0"), ("exponential, mean 7 ms", "manetTail=1"))
SEED = re.compile(r"obligations (\d+)\s+onTime (\d+).*L\(P50/P95/P99/max\) (-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+) ms")
FAR = re.compile(r"far: relays (\d+)  owed (\d+) late (\d+)  worst ([\d.]+) ms  farStateAge\(P50/P95/max\) ([\d.]+)/([\d.]+)/([\d.]+) ms")
AGE = re.compile(r"stateAge\(P50/P95/max\) ([\d.]+)/([\d.]+)/([\d.]+) ms")
BUSY = re.compile(r"busy ([\d.]+) ?%")


def run(job):
    layout, test, tail = job
    words = test[1].split()
    args = [exe, words[0], "3"] + BASE + layout[1] + [tail[1]] + words[1:]
    text = subprocess.run(args, capture_output=True, text=True).stdout
    seeds, fars = list(SEED.finditer(text)), list(FAR.finditer(text))
    if not seeds or not fars:
        return ["no result"] * 5
    owed = sum(int(m[1]) for m in seeds)
    late = owed - sum(int(m[2]) for m in seeds)
    far_owed = sum(int(m[2]) for m in fars)
    far_late = sum(int(m[3]) for m in fars)
    return [f"{far_late} of {far_owed} ({100 * far_late / far_owed:.1f} %)", f"{max(float(m[4]) for m in fars):.1f} ms",
            "none late" if late == far_late else f"{late - far_late} of {owed - far_owed} late",
            f"{max(float(m[6]) for m in fars):.0f} ms", f"{max(float(m[2]) for m in AGE.finditer(text)):.0f} ms"]


jobs = [(layout, test, tail) for layout in LAYOUTS for tail in TAILS for test in TESTS]
with ThreadPoolExecutor(max_workers=2) as pool:
    results = list(pool.map(run, jobs))
lines = ["# One participant out of range, reached through another's radio (MANET channel model, 20 Mbit/s)", "",
         "Three 60 s seeds per row. Far pairs cross the relay hop; the other pairs do not.", ""]
for layout in LAYOUTS:
    for tail in TAILS:
        lines += [f"## {layout[0]}; radio latency {tail[0]}", "",
                  "| test | far pairs late | far pairs worst | other pairs | state age P95, far pairs | state age P95, all |", "|---|---|---|---|---|---|"]
        for test in TESTS:
            lines.append(f"| {test[0]} | " + " | ".join(results[jobs.index((layout, test, tail))]) + " |")
        lines.append("")
open("multihop_manet.md", "w").write("\n".join(lines))
print("\n".join(lines))
