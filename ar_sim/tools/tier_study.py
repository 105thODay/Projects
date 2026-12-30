"""
Usage: python tools/tier_study.py
       (writes tier_study.csv/.md)

Rev 8: 8 cells of 8 on the black-box MANET channel with a session tier (a coarse position
from every participant to all 64) and one participant changing cell mid-match. Ten 30 s
seeds per run, so the move window holds enough inputs to score.
"""
import csv
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

exe = "./ar_sim" if sys.platform != "win32" else "ar_sim.exe"
SEEDS = 10
BASE = ["nodes=64", "cells=8", "fanout=common", "sharedEncode=1", "lendUrgentShare=0", "repairShareBits=32000", "controlHz=3",
        "repairHz=0", "stateHz=15", "durationS=30", "wire=tak_lean", "align=1", "urgentShareBits=86184", "channel=manet"]
# The move starts at 15 s; for strings at 12 s, so that a string falls inside the move window.
WORKLOADS = (("normal", ["inputMinGapUs=154000", "moveAtS=15"]),
             ("together by cell", ["syncPhases=3", "moveAtS=15"]),
             ("strings by cell", ["syncPhases=3", "inputTrain=7", "inputTrainGapUs=154000", "moveAtS=12"]))
SESSION = (0, 1, 2, 5)
RADIOS = (("20 Mbit/s, latency 0 to 14 ms", ["phyBps=20000000", "manetTail=0"]),
          ("10 Mbit/s, latency 0 to 14 ms", ["phyBps=10000000", "manetTail=0"]),
          ("20 Mbit/s, exponential latency", ["phyBps=20000000", "manetTail=1"]))
CASES = (("no injected loss", "Q0"), ("two erasures", "Q2"))

SEED = re.compile(r"obligations (\d+)\s+onTime (\d+).*L\(P50/P95/P99/max\) (-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+) ms")
VERDICT = re.compile(r"verdict: service (\w+)")
LOAD = re.compile(r"maxRolling (\d+) bits.*meanCharged\(node mean/max\) ([\d.]+)/([\d.]+) kbps.*airtime ([\d.]+)%.*ledgerViolations (\d+)")
AGE = re.compile(r"stateAge\(P50/P95/max\) ([\d.]+)/([\d.]+)/([\d.]+) ms")
TIERS = re.compile(r"sessionAge\(P50/P95/max\) (-?[\d.]+|-?nan)/(-?[\d.]+|-?nan)/(-?[\d.]+|-?nan) ms  move owed (\d+) late (\d+)  stateCopies (\d+)  moverMaxRolling (\d+)")


def run(job):
    workload, hz, radio, case = job
    args = [exe, case[1], str(SEEDS)] + BASE + workload[1] + radio[1] + [f"sessionHz={hz}"]
    text = subprocess.run(args, capture_output=True, text=True).stdout
    seeds = list(SEED.finditer(text))
    loads = list(LOAD.finditer(text))
    tiers = list(TIERS.finditer(text))
    ages = list(AGE.finditer(text))
    verdicts = VERDICT.findall(text)
    owed = sum(int(m[1]) for m in seeds)
    late = owed - sum(int(m[2]) for m in seeds)
    return dict(workload=workload[0], session_hz=hz, radio=radio[0], case=case[0],
                passed=len(verdicts) == SEEDS and all(v == "PASS" for v in verdicts), owed=owed, late=late,
                late_pct=100.0 * late / owed if owed else 100.0,
                worst_ms=max((float(m[6]) for m in seeds), default=-1.0),
                kbps=sum(float(m[2]) for m in loads) / len(loads), max_rolling=max(int(m[1]) for m in loads),
                violations=sum(int(m[5]) for m in loads), busy=max(float(m[4]) for m in loads),
                cell_age_p95=max(float(m[2]) for m in ages),
                session_age_p95=max((float(m[2]) for m in tiers if "nan" not in m[2]), default=0.0),
                session_age_max=max((float(m[3]) for m in tiers if "nan" not in m[3]), default=0.0),
                move_owed=sum(int(m[4]) for m in tiers), move_late=sum(int(m[5]) for m in tiers),
                state_copies=sum(int(m[6]) for m in tiers) / SEEDS, mover_max_rolling=max(int(m[7]) for m in tiers))


jobs = [(w, h, r, k) for r in RADIOS for k in CASES for w in WORKLOADS for h in SESSION]
with ThreadPoolExecutor(max_workers=2) as pool:
    rows = list(pool.map(run, jobs))
with open("tier_study.csv", "w", newline="") as out:
    writer = csv.DictWriter(out, fieldnames=list(rows[0]))
    writer.writeheader()
    writer.writerows(rows)

lines = ["# Session tier and a cell change: 8 cells of 8 on the black-box MANET channel", "",
         "Each cell: late inputs (%) / worst input-to-effect (ms) / channel busy (%) / per-sender load (kbit/s) / "
         "session position age P95 (ms) / late of owed in the move window. **Bold** passes every seed.", ""]
for radio in RADIOS:
    for case in CASES:
        lines += [f"## {radio[0]}; {case[0]}", "", "| workload | " + " | ".join(f"session {h} Hz" for h in SESSION) + " |",
                  "|---|" + "---|" * len(SESSION)]
        for workload in WORKLOADS:
            cells = []
            for hz in SESSION:
                r = next(x for x in rows if (x["workload"], x["session_hz"], x["radio"], x["case"]) == (workload[0], hz, radio[0], case[0]))
                text = (f"{r['late_pct']:.2f} / {r['worst_ms']:.0f} / {r['busy']:.0f} / {r['kbps']:.0f} / "
                        f"{r['session_age_p95']:.0f} / {r['move_late']} of {r['move_owed']}")
                cells.append(f"**{text}**" if r["passed"] else text)
            lines.append(f"| {workload[0]} | " + " | ".join(cells) + " |")
        lines.append("")
open("tier_study.md", "w").write("\n".join(lines))
print("\n".join(lines))
