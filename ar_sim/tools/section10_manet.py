"""
Usage: python tools/section10_manet.py
       (writes section10_manet.md)

Rev 8: the Network Layer ICD's section 10 tests (8 participants, the November operating
point, 24 kbit/s of background repair where the test calls for it) on the ideal channel,
as first run, and on the black-box MANET channel at 20 Mbit/s with bounded and with
exponential latency.
"""
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

exe = "./ar_sim" if sys.platform != "win32" else "ar_sim.exe"
BASE = ["nodes=8", "fanout=common", "sharedEncode=1", "lendUrgentShare=0", "repairShareBits=32000", "durationS=60",
        "wire=tak_lean", "align=1", "urgentShareBits=86184", "inputMinGapUs=154000"]
CHANNELS = (("ideal (as first run)", []),
            ("MANET 20 Mbit/s, latency 0 to 14 ms", ["channel=manet", "phyBps=20000000", "manetTail=0"]),
            ("MANET 20 Mbit/s, exponential latency", ["channel=manet", "phyBps=20000000", "manetTail=1"]))
DEADLINE = (("Two erasures on every urgent event", "Q2", []),
            ("3 % independent loss", "R0", []),
            ("10 ms jitter plus two erasures", "J0", ["jitterMaxUs=10000", "eraseCopies=2"]),
            ("Duplicates and reordering", "P0", []))
OUTAGES = (("blackout", "S0", ["lossProb=0", "blackoutUs=250000"]), ("partition", "R1", []))

SEED = re.compile(r"obligations (\d+)\s+onTime (\d+).*L\(P50/P95/P99/max\) (-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+) ms")
AGE = re.compile(r"stateAge\(P50/P95/max\) ([\d.]+)/([\d.]+)/([\d.]+) ms")
LOAD = re.compile(r"maxRolling (\d+) bits.*ledgerViolations (\d+)")
RECOVERY = re.compile(r"recovery\(max\) ([\d.]+) ms\s+unrecovered (\d+)")
INTEGRITY = re.compile(r"resurrections (\d+)\s+unauthorizedApplied (\d+)")


def run(args):
    return subprocess.run([exe] + args, capture_output=True, text=True).stdout


def deadline(job):
    channel, test = job
    text = run([test[1], "3"] + BASE + ["stateHz=15", "controlHz=3", "repairHz=16"] + test[2] + channel[1])
    seeds = list(SEED.finditer(text))
    loads = list(LOAD.finditer(text))
    return (channel[0], test[0], sum(int(m[2]) for m in seeds), sum(int(m[1]) for m in seeds),
            max(float(m[6]) for m in seeds), max(float(m[2]) for m in AGE.finditer(text)),
            max(int(m[1]) for m in loads), sum(int(m[2]) for m in loads))


def recovery(job):
    channel, summary, state, repair, outage = job
    text = run([outage[1], "5"] + BASE + [f"stateHz={state}", f"controlHz={summary}", f"repairHz={repair}"] + outage[2] + channel[1])
    found = list(RECOVERY.finditer(text))
    bad = sum(int(m[1]) + int(m[2]) for m in INTEGRITY.finditer(text))
    return (channel[0], summary, state, repair, outage[0], max((float(m[1]) for m in found), default=-1.0),
            sum(int(m[2]) for m in found), bad)


with ThreadPoolExecutor(max_workers=2) as pool:
    deadlines = list(pool.map(deadline, [(c, t) for c in CHANNELS for t in DEADLINE]))
    jobs = [(c, s, 15, r, o) for c in CHANNELS for s in (1, 2, 3, 5) for r in (0, 16) for o in OUTAGES]
    jobs += [(c, 3, st, r, o) for c in CHANNELS for st in (10, 18, 20) for r in (0, 16) for o in OUTAGES]
    recoveries = list(pool.map(recovery, jobs))

lines = ["# ICD section 10 on the MANET channel model", ""]
for channel in CHANNELS:
    lines += [f"## {channel[0]}", "", "| test | urgent events on time | worst input to effect | avatar position age, P95 | worst rolling second | ledger violations |",
              "|---|---|---|---|---|---|"]
    for row in deadlines:
        if row[0] == channel[0]:
            lines.append(f"| {row[1]} | {row[2]:,} of {row[3]:,} | {row[4]:.1f} ms | {row[5]:.1f} ms | {row[6] / 1000:.0f} kbit | {row[7]} |")
    lines += ["", "| summaries, avatar state | steady play: blackout / partition | while a catch-up runs: blackout / partition | unrecovered | integrity breaches |",
              "|---|---|---|---|---|"]
    keys = [(s, 15) for s in (1, 2, 3, 5)] + [(3, st) for st in (10, 18, 20)]
    for summary, state in keys:
        cell = {}
        for row in recoveries:
            if row[0] == channel[0] and row[1] == summary and row[2] == state:
                cell[(row[3], row[4])] = row
        lost = sum(r[6] for r in cell.values())
        bad = sum(r[7] for r in cell.values())
        lines.append(f"| {summary} Hz, {state} Hz | {cell[(0, 'blackout')][5] / 1000:.2f} s / {cell[(0, 'partition')][5] / 1000:.2f} s | "
                     f"{cell[(16, 'blackout')][5] / 1000:.2f} s / {cell[(16, 'partition')][5] / 1000:.2f} s | {lost} | {bad} |")
    lines.append("")
open("section10_manet.md", "w").write("\n".join(lines))
print("\n".join(lines))
