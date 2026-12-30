"""
Usage: python tools/limits_manet.py
       (writes limits_manet.md)

Rev 8: the largest participant count with every input on time, on the black-box MANET
channel (latency 0 to 14 ms) at the November operating point, as one group and as cells
of 8 on one channel. Two 30 s seeds per run; the count climbs a ladder until a run fails. The 100 Mbit/s
columns are run only where 20 Mbit/s stops short of the ladder's top.
"""
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

exe = sys.argv[1] if len(sys.argv) > 1 else ("./ar_sim" if sys.platform != "win32" else "ar_sim.exe")
BASE = ["fanout=common", "sharedEncode=1", "lendUrgentShare=0", "repairShareBits=32000", "controlHz=3", "repairHz=0",
        "stateHz=15", "durationS=30", "wire=tak_lean", "align=1", "urgentShareBits=86184", "channel=manet", "manetTail=0"]
LADDER = (8, 16, 32, 64, 96, 128, 192)
SEEDS = 2
ROWS = (("one group", "normal input", ["inputMinGapUs=154000"], False),
        ("one group", "all fire together", ["syncPhases=2"], False),
        ("one group", "all fire 7-pull strings", ["syncPhases=2", "inputTrain=7", "inputTrainGapUs=154000"], False),
        ("cells of 8", "normal input", ["inputMinGapUs=154000"], True),
        ("cells of 8", "each cell fires together", ["syncPhases=3"], True),
        ("cells of 8", "each cell fires 7-pull strings", ["syncPhases=3", "inputTrain=7", "inputTrainGapUs=154000"], True),
        ("cells of 8", "all fire together", ["syncPhases=2"], True))
RATES = (20, 100)
CASES = (("no injected loss", "Q0"), ("two erasures", "Q2"))
VERDICT = re.compile(r"verdict: service (\w+)")
LOAD = re.compile(r"airtime ([\d.]+)%")


def limit(job):
    row, rate, case = job
    best, busy = 0, 0.0
    for count in LADDER:
        args = [exe, case[1], str(SEEDS), f"nodes={count}"] + ([f"cells={count // 8}"] if row[3] and count > 8 else []) + BASE + row[2] + [f"phyBps={rate * 1000000}"]
        done = subprocess.run(args, capture_output=True, text=True)
        text = done.stdout
        verdicts = VERDICT.findall(text)
        if done.returncode != 0 or len(verdicts) != SEEDS:
            return f"run failed at {count}"
        if any(v != "PASS" for v in verdicts):
            break
        best, busy = count, max(float(m) for m in LOAD.findall(text))
    return f"{'under 8' if best == 0 else (f'{LADDER[-1]} or more' if best == LADDER[-1] else best)} ({busy:.0f} % busy)"


TOP = f"{LADDER[-1]} or more"
slow = [(row, 20, case) for row in ROWS for case in CASES]
with ThreadPoolExecutor(max_workers=2) as pool:
    first = list(pool.map(limit, slow))
    again = [job for job, result in zip(slow, first) if not result.startswith(TOP)]
    second = dict(zip([(j[0][0], j[0][1], j[2][0]) for j in again], pool.map(limit, [(j[0], 100, j[2]) for j in again])))
results = []
for index, row in enumerate(ROWS):
    for rate in RATES:
        for number, case in enumerate(CASES):
            results.append(first[2 * index + number] if rate == 20 else second.get((row[0], row[1], case[0]), "as at 20 Mbit/s"))
lines = ["# Player-count limits on the MANET channel model", "",
         "Largest count on the ladder 8, 16, 32, 64, 96, 128, 192 with every input on time in two 30 s seeds; channel busy at that count.", "",
         "| layout | workload | 20 Mbit/s, no injected loss | 20 Mbit/s, two erasures | 100 Mbit/s, no injected loss | 100 Mbit/s, two erasures |",
         "|---|---|---|---|---|---|"]
for index, row in enumerate(ROWS):
    lines.append(f"| {row[0]} | {row[1]} | " + " | ".join(results[4 * index:4 * index + 4]) + " |")
open("limits_manet.md", "w").write("\n".join(lines) + "\n")
print("\n".join(lines))
