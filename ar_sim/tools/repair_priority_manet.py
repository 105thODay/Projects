"""
Usage: python tools/repair_priority_manet.py [simulator]
       (writes repair_priority_manet.md)

Rev 9 (ICD N-06): recovery after an outage while a catch-up runs (a 24 kbit/s lane in the repair
class), with requested repair outranking the catch-up lane, repair once to the group, or both.
November operating point on the MANET channel at 20 Mbit/s; five 60 s seeds; worst recovery.
"""
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

exe = sys.argv[1] if len(sys.argv) > 1 else "./ar_sim"
BASE = ["fanout=common", "sharedEncode=1", "lendUrgentShare=0", "repairShareBits=32000", "stateHz=15", "durationS=60", "drainS=10",
        "wire=tak_lean", "align=1", "inputMinGapUs=154000", "urgentShareBits=86184", "channel=manet", "phyBps=20000000", "manetTail=0"]
LAYOUTS = (("8 participants, one group", ["nodes=8"], 2),
           ("64 participants, eight groups (section 14)", ["nodes=64", "cells=8", "sessionHz=3", "widePct=100", "durationS=30"], 1))
MODES = (("to each asker", "repairCommon=0 repairPreempt=0"), ("repair outranks catch-up", "repairCommon=0 repairPreempt=1"),
         ("once to the group", "repairCommon=C repairPreempt=0"), ("both", "repairCommon=C repairPreempt=1"))
OUTAGES = (("250 ms blackout", "S0", ["lossProb=0", "blackoutUs=250000"]), ("1 s partition", "R1", []))
LANES = (("steady play", 0), ("during a catch-up", 16))
SUMMARIES = (3, 5)
RECOVERY = re.compile(r"recovery\(max\) ([\d.]+) ms\s+unrecovered (\d+)")
STATUS = re.compile(r"byClass\(control/urgent/state/repair\) [\d.]+/[\d.]+/[\d.]+/([\d.]+) kbps")


def run(job):
    layout, summary, mode, outage, lane = job
    words = mode[1].replace("=C", f"={layout[2]}").split()
    if outage[1] == "R1" and layout[1][0] != "nodes=8":
        return None
    extra = ["fanout=common", "sharedEncode=1", "lendUrgentShare=0", "wire=tak_lean", "align=1"] if outage[1] == "R1" else []
    text = subprocess.run([exe, outage[1], "5"] + BASE + layout[1] + extra + [f"controlHz={summary}", f"repairHz={lane[1]}"] + words + outage[2],
                          capture_output=True, text=True).stdout
    found = list(RECOVERY.finditer(text))
    if len(found) != 5:
        return "run failed"
    lost = sum(int(m[2]) for m in found)
    rate = max(float(m) for m in STATUS.findall(text))
    return f"{max(float(m[1]) for m in found) / 1000:.2f} s" + (f" ({lost} unrecovered)" if lost else "") + (f"; lane {rate:.0f} kbit/s" if lane[1] else "")


jobs = [(layout, summary, mode, outage, lane) for layout in LAYOUTS for summary in SUMMARIES for mode in MODES for outage in OUTAGES for lane in LANES]
with ThreadPoolExecutor(max_workers=2) as pool:
    results = dict(zip([(j[0][0], j[1], j[2][0], j[3][0], j[4][0]) for j in jobs], pool.map(run, jobs)))
lines = ["# Recovery while a catch-up runs: repair priority and repair once to the group (MANET channel model, 20 Mbit/s)", "",
         "Worst recovery over five seeds. \"Lane\" is the repair-class rate a device carried, catch-up included.", ""]
for layout in LAYOUTS:
    outages = [o for o in OUTAGES if results[(layout[0], 3, MODES[0][0], o[0], LANES[0][0])] is not None]
    lines += [f"## {layout[0]}", "", "| summaries | repair | " + " | ".join(f"{o[0]}, {l[0]}" for o in outages for l in LANES) + " |",
              "|---|---|" + "---|" * (2 * len(outages))]
    for summary in SUMMARIES:
        for mode in MODES:
            lines.append(f"| {summary} Hz | {mode[0]} | " + " | ".join(results[(layout[0], summary, mode[0], o[0], l[0])] for o in outages for l in LANES) + " |")
    lines.append("")
open("repair_priority_manet.md", "w").write("\n".join(lines))
print("\n".join(lines))
