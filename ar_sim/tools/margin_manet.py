"""
Usage: python tools/margin_manet.py
       (writes margin_manet.md)

Rev 8: the tests that lean on timing margin (blockage, send-opportunity rate, blackouts,
lockstep strings, the phase sweep), at 8 participants and the November operating point,
on the ideal channel and on the black-box MANET channel at 20 Mbit/s with latency 0 to 14 ms.
"""
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

exe = "./ar_sim" if sys.platform != "win32" else "ar_sim.exe"
BASE = ["nodes=8", "fanout=common", "sharedEncode=1", "lendUrgentShare=0", "repairShareBits=32000", "controlHz=3", "repairHz=0",
        "stateHz=15", "wire=tak_lean", "align=1", "urgentShareBits=86184"]
HUMAN = "inputMinGapUs=154000"
CHANNELS = (("ideal", []), ("MANET", ["channel=manet", "phyBps=20000000", "manetTail=0"]))
TESTS = [(f"blockage, {k} copy period{'s' if k > 1 else ''}", f"C0 3 {HUMAN} blockPeriods={k}") for k in (1, 2, 3, 5)]
TESTS += [(f"{hz} opportunities a second, {e} erasure{'s' if e > 1 else ''}", f"Q{e} 3 {HUMAN} opportunityHz={hz}")
          for hz in (90, 60, 45) for e in (2, 1)]
TESTS += [(f"blackout {ms} ms every 10 s", f"S0 3 {HUMAN} lossProb=0 blackoutUs={ms * 1000}") for ms in (50, 100, 250)]
TESTS += [("two erasures, 1 % loss, 5 ms jitter", f"Q2 3 {HUMAN} lossProb=0.01 jitterMaxUs=5000"),
          ("all 8 fire 7-pull strings in lockstep, two erasures", "Q2 3 syncPhases=1 inputTrain=7 inputTrainGapUs=154000"),
          ("all 8 fire 10-pull strings in lockstep, two erasures", "Q2 3 syncPhases=1 inputTrain=10 inputTrainGapUs=100000"),
          ("phase sweep, two erasures", "phase Q2")]

SEED = re.compile(r"obligations (\d+)\s+onTime (\d+).*L\(P50/P95/P99/max\) (-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+) ms")
PHASE = re.compile(r"phase: runs (\d+)\s+service PASS (\d+)\s+profile PASS (\d+)\s+obligations (\d+)\s+onTime (\d+)\s+worst L ([\d.]+) ms")


def run(job):
    channel, test = job
    words = test[1].split()
    head = words[:2]
    args = head + BASE + ([] if words[0] == "phase" else ["durationS=60"]) + words[2:] + channel[1]
    text = subprocess.run([exe] + args, capture_output=True, text=True).stdout
    p = PHASE.search(text)
    if p:
        return f"{p[2]} of {p[1]} points pass; worst {float(p[6]):.0f} ms"
    seeds = list(SEED.finditer(text))
    owed = sum(int(m[1]) for m in seeds)
    late = owed - sum(int(m[2]) for m in seeds)
    worst = max(float(m[6]) for m in seeds)
    share = "on time" if late == 0 else (f"{late} of {owed:,} late" if 100 * late / owed < 0.1 else f"{100 * late / owed:.1f} % late")
    return f"{share}; worst {worst:.0f} ms"


jobs = [(c, t) for t in TESTS for c in CHANNELS]
with ThreadPoolExecutor(max_workers=2) as pool:
    results = list(pool.map(run, jobs))
lines = ["# Timing-margin tests at 8 participants: ideal channel and MANET channel model", "",
         "| test | ideal channel | MANET, 20 Mbit/s, latency 0 to 14 ms |", "|---|---|---|"]
for index, test in enumerate(TESTS):
    lines.append(f"| {test[0]} | {results[2 * index]} | {results[2 * index + 1]} |")
open("margin_manet.md", "w").write("\n".join(lines) + "\n")
print("\n".join(lines))
