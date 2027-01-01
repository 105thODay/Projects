"""Check both C++ authority overlays in scratch directories. No working tree writes."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
BASE = HERE.parent
STUDIES = ('automatic_succession', 'voter_replacement')


def check_hashes(manifest, base):
    lines = manifest.read_text().splitlines()
    for row in lines:
        digest, relative = row.split()
        data = (base / relative).read_bytes().replace(b'\r\n', b'\n')
        if hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(f'{manifest.name} mismatch for {base / relative}')
    return len(lines)


def python(cwd, *args):
    env = dict(os.environ, PYTHONDONTWRITEBYTECODE='1', PYTHONOPTIMIZE='')
    subprocess.run([sys.executable, *args], cwd=cwd, env=env, check=True)


# Run each copied driver in a fresh interpreter, including the pre-vote variant.
REPLAY = """
import csv, run, sys
with open(sys.argv[1], newline='') as f:
    rows = list(csv.DictReader(f))
for scenario in sys.argv[2:]:
    row = next(x for x in rows if x['scenario'] == scenario and x['policy']=='quorum5')
    job = tuple(int(row[k]) for k in ('seed', 'case_id', 'arm_id', 'timeout_ms'))
    result = run.one(job)
    if result != row:
        raise ValueError((job, [k for k in row if result.get(k) != row[k]]))
    print('Matched', job, row['policy'], scenario, sys.argv[1])
"""


def verify(name, scratch, build):
    src, dest = HERE / name, scratch / name
    shutil.copytree(src, dest, ignore=shutil.ignore_patterns('build', '__pycache__'))
    n = check_hashes(dest / 'source.sha256', BASE)
    for manifest in sorted(dest.glob('*.sha256')):
        if manifest.name != 'source.sha256':
            check_hashes(manifest, dest)
    print(name, n, 'reference files and study design hashes verified', flush=True)
    python(dest, 'analyze.py')
    python(dest, 'verify.py')
    for artifact in ('summary.csv', 'paired.csv'):
        if (src / artifact).read_text() != (dest / artifact).read_text():
            raise ValueError(f'{name}/{artifact} does not reproduce')
    if not build:
        return
    python(dest, 'build.py', str(BASE))
    if name == 'voter_replacement':
        python(dest, 'replay.py')
    else:
        python(dest, '-c', REPLAY, 'primary.csv', 'stop', 'isolated', 'hidden')
        python(dest, '-c', REPLAY, 'sensitivity.csv', 'brief')
        child = dest / 'prevote'
        python(child, 'extend.py')
        python(child, 'build.py', str(BASE))
        python(child, '-c', REPLAY, 'followup.csv', 'stop', 'brief')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--build', action='store_true', help='also compile and replay 18 selected rows')
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temp:
        for study in STUDIES:
            verify(study, Path(temp), args.build)
    print('Verified both archives (1,220 + 858 study rows, excluding pilots).')
