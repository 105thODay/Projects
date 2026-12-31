"""Run independent processes, retaining full traces for the prespecified pilot audits."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import subprocess
import os
import json
import filecmp
from pilot import tune

here=Path(__file__).resolve().parent
frozen=json.loads((here/'frozen.json').read_text())
pilot=range(101,111)
test=range(1001,1031)
stress=['mechanism','burst','loss10','outage','crowd','erased','nav','navburst']

def cases(stage):
    if stage=='tune':
        yield from (('primary',i,'B1',5) for i in [*pilot,'101repeat'])
    elif stage=='pilot':
        for a in ('C','D'):
            yield from (('primary',i,a,5) for i in pilot)
    elif stage=='test':
        for i in test:
            for a in ('B1','C','D','B0'):
                yield ('primary',i,a,5)
    elif stage=='smooth':
        for i in test:
            for a in ('B1','C','D','B0'):
                yield ('smooth',i,a,5)
    elif stage=='stress':
        for s in stress:
            for i in test[:3]:
                for a in ('B1','C','D'):
                    yield (s,i,a,5)
    elif stage=='sweep':
        for i in test:
            for b in (6,4):
                for a in ('B1','C','D'):
                    yield ('primary',i,a,b)

def folder(work,case):
    return work/'-'.join(map(str,case))

def launch(work,case):
    s,i,a,b=case
    path=folder(work,case)
    path.mkdir(exist_ok=True)
    env=os.environ.copy()
    for key in ("DETAIL","WRAP_YAW","AUDIT","SMOOTH_YAW"):
        env.pop(key,None)
    if (s=='primary' and int(str(i).replace('repeat',''))<1000) or (s=='nav' and i==1001):
        env['DETAIL']='1'
    delay=.049 if i in [*pilot,'101repeat'] and a=='B1' else frozen['delay']
    if s=='smooth':
        env['SMOOTH_YAW']='1'
        s='primary'
    args=[s,str(i).replace('repeat',''),a,b,frozen.get(a,0),delay,60]
    subprocess.run([work/'trial',*map(str,args)],cwd=path,env=env,check=True)
    print(path.name,flush=True)

def verify(work):
    for name in ('metrics','senders','windows','events','decisions'):
        left,right=[work/f'primary-{i}-B1-5'/(name+'.csv') for i in (101,'101repeat')]
        if not filecmp.cmp(left,right,shallow=False):
            raise RuntimeError('Non-identical B1 repeat '+name)
    if tune(work)!=frozen:
        raise RuntimeError('Pilot calibration differs. Check toolchain before running held-out cases.')

if __name__=='__main__':
    p=argparse.ArgumentParser()
    p.add_argument('work',type=Path)
    p.add_argument('stages',nargs='+',choices=['tune','pilot','test','stress','sweep','smooth'])
    p.add_argument('-j',type=int,default=4)
    args=p.parse_args()
    work=args.work.resolve()
    for stage in args.stages:
        with ThreadPoolExecutor(args.j) as pool:
            list(pool.map(lambda c: launch(work,c),cases(stage)))
        if stage=='tune':
            verify(work)
