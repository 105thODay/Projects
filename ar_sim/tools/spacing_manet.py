"""
Usage: python tools/spacing_manet.py
       (writes spacing_manet.md)

Rev 8: copy spacing and copy count against blockage and the 100 ms bound, 8 participants,
the November operating point, MANET channel at 20 Mbit/s with latency 0 to 14 ms.
A scheme is its copies' send opportunities, counted from the first: 0-1-2 is the baseline.
"""
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

exe = "./ar_sim" if sys.platform != "win32" else "ar_sim.exe"
BASE = ["nodes=8", "fanout=common", "sharedEncode=1", "lendUrgentShare=0", "repairShareBits=32000", "controlHz=3", "repairHz=0",
        "stateHz=15", "durationS=60", "wire=tak_lean", "align=1", "inputMinGapUs=154000", "channel=manet", "phyBps=20000000",
        "manetTail=0"]
EVENT_BITS = 8 * 513                                 # the largest lean TAK event, charged
SCHEMES = (("0-1-2 (baseline)", 3, 1, 1), ("0-1-3", 3, 1, 2), ("0-2-3", 3, 2, 1), ("0-2-4", 3, 2, 2),
           ("0-1-2-3 (four copies)", 4, 1, 1), ("0-1 (two copies)", 2, 1, 1), ("0-2 (two copies)", 2, 2, 1))
TESTS = (("worst erasures", None), ("3 % loss", "R0"), ("blockage, 1 period", "C0 blockPeriods=1"),
         ("blockage, 2 periods", "C0 blockPeriods=2"), ("blockage, 3 periods", "C0 blockPeriods=3"))
SEED = re.compile(r"obligations (\d+)\s+onTime (\d+).*L\(P50/P95/P99/max\) (-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+)/(-?[\d.]+) ms")
AGE = re.compile(r"stateAge\(P50/P95/max\) ([\d.]+)/([\d.]+)/([\d.]+) ms")


def run(job):
    scheme, test = job
    name, copies, gap2, gap3 = scheme
    reserve = 7 * copies * (EVENT_BITS + 64)
    words = (f"Q0 eraseCopies={copies - 1}" if test[1] is None else test[1]).split()
    args = [exe, words[0], "3"] + BASE + [f"copies={copies}", f"copyGap2={gap2}", f"copyGap3={gap3}", f"urgentShareBits={reserve}"] + words[1:]
    text = subprocess.run(args, capture_output=True, text=True).stdout
    seeds = list(SEED.finditer(text))
    if not seeds:
        return "no result"
    owed = sum(int(m[1]) for m in seeds)
    late = owed - sum(int(m[2]) for m in seeds)
    worst = max(float(m[6]) for m in seeds)
    age = max(float(m[2]) for m in AGE.finditer(text))
    share = "on time" if late == 0 else f"{100 * late / owed:.1f} % late"
    return f"{share}; {worst:.0f} ms" + (f"; state age {age:.0f} ms" if test[1] is None else "")


jobs = [(s, t) for s in SCHEMES for t in TESTS]
with ThreadPoolExecutor(max_workers=2) as pool:
    results = list(pool.map(run, jobs))
lines = ["# Copy spacing against blockage and the 100 ms bound (MANET channel model, 8 participants)", "",
         "A scheme lists its copies' send opportunities. \"Worst erasures\" erases every copy but the last. "
         "The urgent reserve is 7 events a second at the scheme's copy count.", "",
         "| scheme | reserve | " + " | ".join(t[0] for t in TESTS) + " |", "|---|---|" + "---|" * len(TESTS)]
for index, scheme in enumerate(SCHEMES):
    reserve = 7 * scheme[1] * (EVENT_BITS + 64)
    lines.append(f"| {scheme[0]} | {reserve / 1000:.0f} kbit | " + " | ".join(results[len(TESTS) * index:len(TESTS) * (index + 1)]) + " |")
open("spacing_manet.md", "w").write("\n".join(lines) + "\n")
print("\n".join(lines))
