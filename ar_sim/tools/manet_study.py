"""
Usage: python tools/manet_study.py
       (writes manet_study.csv/.md)

Rev 8: the cells of tools/cell_study.py on a MANET radio modeled as a black box from the
StreamCaster MINI 5200 data sheet: 7 ms average latency, a shared channel rate swept
below the 100 Mbit/s ceiling, one hop inside a cell, every cell in range of every other.
"""
import csv
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

exe = "./ar_sim" if sys.platform != "win32" else "ar_sim.exe"
BASE = ["fanout=common", "sharedEncode=1", "lendUrgentShare=0", "repairShareBits=32000", "controlHz=3", "repairHz=0",
        "stateHz=15", "durationS=30", "wire=tak_lean", "align=1", "urgentShareBits=86184", "channel=manet"]
LAYOUTS = (("one cell of 8, alone", ["nodes=8"]), ("8 cells of 8, one channel", ["nodes=64", "cells=8"]))
WORKLOADS = (("normal", ["inputMinGapUs=154000"]),
             ("together by cell", ["syncPhases=3"]),
             ("strings by cell", ["syncPhases=3", "inputTrain=7", "inputTrainGapUs=154000"]),
             ("all fire at one instant", ["syncPhases=2"]))
RATES = (100, 50, 20, 10, 5, 2)
TAILS = (("uniform 0 to 14 ms", ["manetTail=0"]), ("exponential, mean 7 ms", ["manetTail=1"]))
CASES = (("no injected loss", "Q0"), ("two erasures", "Q2"))

SEED = re.compile(r"obligations (\d+)\s+onTime (\d+).*L\(P50/P95/P99/max\) (-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+) ms")
VERDICT = re.compile(r"verdict: service (\w+)")
LOAD = re.compile(r"airtime ([\d.]+)%")


def run(job):
    layout, workload, rate, tail, case = job
    args = [exe, case[1], "3"] + layout[1] + BASE + workload[1] + tail[1] + [f"phyBps={rate * 1000000}"]
    text = subprocess.run(args, capture_output=True, text=True).stdout
    seeds = list(SEED.finditer(text))
    verdicts = VERDICT.findall(text)
    owed = sum(int(m[1]) for m in seeds)
    late = owed - sum(int(m[2]) for m in seeds)
    return dict(layout=layout[0], workload=workload[0], rate_mbps=rate, tail=tail[0], case=case[0],
                passed=len(verdicts) == 3 and all(v == "PASS" for v in verdicts), owed=owed, late=late,
                late_pct=100.0 * late / owed if owed else 100.0,
                p99_ms=max((float(m[5]) for m in seeds), default=-1.0),
                worst_ms=max((float(m[6]) for m in seeds), default=-1.0),
                busy=max((float(m) for m in LOAD.findall(text)), default=0.0))


jobs = [(l, w, r, t, k) for t in TAILS for k in CASES for l in LAYOUTS for w in WORKLOADS for r in RATES]
with ThreadPoolExecutor(max_workers=2) as pool:
    rows = list(pool.map(run, jobs))
with open("manet_study.csv", "w", newline="") as out:
    writer = csv.DictWriter(out, fieldnames=list(rows[0]))
    writer.writeheader()
    writer.writerows(rows)

lines = ["# Cells on a black-box MANET radio (StreamCaster MINI 5200 data sheet)", "",
         "Each cell: late inputs (%) / worst input-to-effect (ms) / channel busy (%). **Bold** passes every seed.", ""]
for tail in TAILS:
    for case in CASES:
        for layout in LAYOUTS:
            lines += [f"## {layout[0]}; latency {tail[0]}; {case[0]}", "",
                      "| workload | " + " | ".join(f"{r} Mbit/s" for r in RATES) + " |", "|---|" + "---|" * len(RATES)]
            for workload in WORKLOADS:
                cells = []
                for rate in RATES:
                    r = next(x for x in rows if (x["layout"], x["workload"], x["rate_mbps"], x["tail"], x["case"]) ==
                             (layout[0], workload[0], rate, tail[0], case[0]))
                    text = f"{r['late_pct']:.2f} / {r['worst_ms']:.0f} / {r['busy']:.0f}"
                    cells.append(f"**{text}**" if r["passed"] else text)
                lines.append(f"| {workload[0]} | " + " | ".join(cells) + " |")
            lines.append("")
open("manet_study.md", "w").write("\n".join(lines))
print("\n".join(lines))
