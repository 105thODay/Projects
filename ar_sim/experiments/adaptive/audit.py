"""Replay specific outliers with receiver telemetry. All results are post-hoc."""
import argparse
import csv
import os
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import subprocess

from pilot import rows
from run import frozen, folder

selected = [(1024,'C'), (1030,'C'), (1007,'C'), (1026,'D'), (1024,'B1')]

def replay(work, exe, seed, arm, mode):
    dest = work / f'audit-{seed}-{arm}-{mode}'
    dest.mkdir(exist_ok=True)
    env = dict(os.environ, AUDIT='1')
    env.pop('DETAIL', None)
    env.pop('SMOOTH_YAW', None)
    env.pop('WRAP_YAW', None)
    if mode == 'wrap':
        env['WRAP_YAW'] = '1'
    args = ['primary', seed, arm, 5, frozen.get(arm,0), frozen['delay'], 60]
    subprocess.run([exe, *map(str,args)], check=True, cwd=dest, env=env)
    if mode == 'original':
        source = folder(work, ('primary', seed, arm, 5))
        for f in ('metrics.csv', 'windows.csv', 'senders.csv'):
            if (source/f).read_bytes() != (dest/f).read_bytes():
                raise RuntimeError(f'{dest} differs in {f}')
    print(dest.name, flush=True)

def summarize(work, out):
    data = []
    for seed, arm in selected:
        for mode in ['original', 'wrap']:
            dest = work / f'audit-{seed}-{arm}-{mode}'
            run = next(rows(dest, 'metrics'))
            worst = max(rows(dest, 'viewers'), key=lambda r: float(r['p95_m']))
            large = list(rows(dest, 'yaw'))
            first = next((x for x in large if x['viewer'] == worst['viewer']),None)
            data.append(dict(seed=seed, arm=arm, mode=mode, run_p95_m=run['p95_m'],
                             **worst, all_large=len(large),
                             first_residual_rad=first['residual'] if first else '',
                             first_fix_lag_us=(int(first['sample'])-int(first['fix']))/9 if first else ''))
    with (out/'yaw_audit.csv').open('w',newline='') as f:
        w=csv.DictWriter(f,fieldnames=data[0],lineterminator='\n')
        w.writeheader()
        w.writerows(data)

if __name__ == '__main__':
    p=argparse.ArgumentParser()
    p.add_argument('work',type=Path)
    p.add_argument('-j',type=int,default=2)
    p.add_argument('--exe',type=Path)
    args=p.parse_args()
    work=args.work.resolve()
    exe=args.exe.resolve() if args.exe else work/'trial'
    jobs=[(i,a,m) for i,a in selected for m in ('original','wrap')]
    with ThreadPoolExecutor(args.j) as pool:
        list(pool.map(lambda job:replay(work,exe,*job),jobs))
    summarize(work,work)
