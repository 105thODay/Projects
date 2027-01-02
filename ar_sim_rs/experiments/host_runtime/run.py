"""Run serially. Preserve every row and stop on any failed check."""
import json
from pathlib import Path
import subprocess
import sys

def plan():
    arms = ["R0", "Immediate", "R1"]
    cases = [(8,"full","spread"), (32,"full","spread"), (64,"full","spread"),
             (64,"focus","spread"), (64,"focus","sync")]
    for block, seed in enumerate([101, 202, 303]):
        for n, scope, phase in cases[block:] + cases[:block]:
            first = (block + cases.index((n, scope, phase))) % 3
            for arm in arms[first:] + arms[:first]:
                yield arm, n, seed, 4 if scope == "focus" else 3, phase, scope

if __name__ == "__main__":
    subprocess.run(["cargo", "build", "--release", "--locked"], check=True)
    dest = Path(sys.argv[1] if len(sys.argv)>1 else "repeat.jsonl")
    with dest.open("x") as out:
        for i, case in enumerate(plan(),1):
            print(i,*case,flush=True)
            trial = subprocess.run(["target/release/host_runtime", *map(str,case)],stdout=subprocess.PIPE,text=True,timeout=45)
            if trial.stdout:
                out.write(trial.stdout)
                out.flush()
            trial.check_returncode()
            assert json.loads(trial.stdout)["arm"] == case[0]
