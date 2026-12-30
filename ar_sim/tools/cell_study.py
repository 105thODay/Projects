"""
Usage: python tools/cell_study.py
       (writes cell_study.csv/.md)

Rev 8: 64 participants as 8 multicast cells of 8, against one cell alone and one group of
64, at the November operating point (15 Hz state, 3 Hz summaries, 86,184 bit urgent
reserve, 32,000 bit repair share, lean TAK). Three 30 s seeds per run.
"""
import csv
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

exe = "./ar_sim" if sys.platform != "win32" else "ar_sim.exe"
BASE = ["fanout=common", "sharedEncode=1", "lendUrgentShare=0", "repairShareBits=32000", "controlHz=3", "repairHz=0",
        "stateHz=15", "durationS=30", "wire=tak_lean", "align=1", "urgentShareBits=86184"]
LAYOUTS = (("one cell of 8, own channel", ["nodes=8"]),
           ("8 cells of 8, one channel", ["nodes=64", "cells=8"]),
           ("one group of 64", ["nodes=64"]))
WORKLOADS = (("normal", ["inputMinGapUs=154000"]),
             ("together, aligned clocks", ["syncPhases=1"]),
             ("strings, aligned clocks", ["syncPhases=1", "inputTrain=7", "inputTrainGapUs=154000"]),
             ("together, own clocks", ["syncPhases=2"]),
             ("strings, own clocks", ["syncPhases=2", "inputTrain=7", "inputTrainGapUs=154000"]),
             ("together by cell, own clocks", ["syncPhases=3"]),
             ("strings by cell, own clocks", ["syncPhases=3", "inputTrain=7", "inputTrainGapUs=154000"]))
CHANNELS = (("ideal 10 Mbit/s", []),
            ("AP, group at basic rate, all AC_BE", ["channel=wifi_ap", "group=basic", "wifiVoice=0"]),
            ("AP, group at basic rate, AC_VO", ["channel=wifi_ap", "group=basic"]),
            ("AP, converted to unicast, AC_VO", ["channel=wifi_ap", "group=unicast"]))
CASES = (("no injected loss", "Q0"), ("two erasures", "Q2"))

SEED = re.compile(r"obligations (\d+)\s+onTime (\d+).*L\(P50/P95/P99/max\) (-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+) ms")
VERDICT = re.compile(r"verdict: service (\w+)")
LOAD = re.compile(r"maxRolling (\d+) bits.*meanCharged\(node mean/max\) ([\d.]+)/([\d.]+) kbps.*airtime ([\d.]+)%.*ledgerViolations (\d+)")
WIFI = re.compile(r"wifi: busy ([\d.]+)%\s+attempts (\d+)\s+collided (\d+) \(([\d.]+)%\)")
AGE = re.compile(r"stateAge\(P50/P95/max\) ([\d.]+)/([\d.]+)/([\d.]+) ms")


def run(job):
    layout, workload, channel, case = job
    args = [exe, case[1], "3"] + layout[1] + BASE + workload[1] + channel[1]
    text = subprocess.run(args, capture_output=True, text=True).stdout
    seeds = list(SEED.finditer(text))
    loads = list(LOAD.finditer(text))
    wifi = list(WIFI.finditer(text))
    ages = list(AGE.finditer(text))
    verdicts = VERDICT.findall(text)
    owed = sum(int(m[1]) for m in seeds)
    late = owed - sum(int(m[2]) for m in seeds)
    return dict(layout=layout[0], workload=workload[0], channel=channel[0], case=case[0],
                passed=len(verdicts) == 3 and all(v == "PASS" for v in verdicts),
                owed=owed, late=late, late_pct=100.0 * late / owed if owed else 100.0,
                worst_ms=max((float(m[6]) for m in seeds), default=-1.0),
                kbps=sum(float(m[2]) for m in loads) / len(loads) if loads else 0.0,
                max_rolling=max((int(m[1]) for m in loads), default=0),
                violations=sum(int(m[5]) for m in loads),
                busy=max((float(m[1]) for m in wifi), default=max((float(m[4]) for m in loads), default=0.0)),
                collided=max((float(m[4]) for m in wifi), default=0.0),
                state_age_p95=max((float(m[2]) for m in ages), default=-1.0))


jobs = [(l, w, c, k) for c in CHANNELS for k in CASES for w in WORKLOADS for l in LAYOUTS]
with ThreadPoolExecutor(max_workers=2) as pool:
    rows = list(pool.map(run, jobs))

with open("cell_study.csv", "w", newline="") as out:
    writer = csv.DictWriter(out, fieldnames=list(rows[0]))
    writer.writeheader()
    writer.writerows(rows)

lines = ["# 64 participants as 8 multicast cells of 8", "",
         "Each cell: late inputs (%) / worst input-to-effect (ms) / channel busy (%). **Bold** passes every seed.", ""]
for channel in CHANNELS:
    for case in CASES:
        lines += [f"## {channel[0]}, {case[0]}", "", "| workload | " + " | ".join(l[0] for l in LAYOUTS) + " |",
                  "|---|" + "---|" * len(LAYOUTS)]
        for workload in WORKLOADS:
            cells = []
            for layout in LAYOUTS:
                r = next(x for x in rows if (x["layout"], x["workload"], x["channel"], x["case"]) ==
                         (layout[0], workload[0], channel[0], case[0]))
                text = f"{r['late_pct']:.1f} / {r['worst_ms']:.0f} / {r['busy']:.0f}"
                cells.append(f"**{text}**" if r["passed"] else text)
            lines.append(f"| {workload[0]} | " + " | ".join(cells) + " |")
        lines.append("")
open("cell_study.md", "w").write("\n".join(lines))
print("\n".join(lines))
