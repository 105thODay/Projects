"""Exploratory extension. Intermediate suspicion timers chosen after the first timing comparison."""
from pathlib import Path
import os,time,concurrent.futures,csv
import run
def jobs():
    return [(s,c,3,t) for s in range(7201,7213) for c in (10,11) for t in (400,450,500,550,600)]
if __name__=='__main__':
    plan=jobs()
    assert len(set(plan))==len(plan) and not set(plan).intersection(run.jobs('main'))
    path=Path('sweep.csv')
    seen=[]
    if path.exists():
        with path.open(newline='') as f:
            seen=list(csv.DictReader(f))
        for r,j in zip(seen,plan):
            assert tuple(int(r[k]) for k in ('seed','case_id','arm_id','guard_ms'))==j
            assert None not in r and all(v is not None for v in r.values())
    start=time.monotonic()
    with concurrent.futures.ThreadPoolExecutor(max_workers=int(os.getenv('WORKERS','8'))) as pool,path.open('a',newline='') as f:
        out=None
        for i,row in enumerate(pool.map(run.one,plan[len(seen):]),len(seen)+1):
            if not out:
                out=csv.DictWriter(f,fieldnames=list(row))
                if not seen:out.writeheader()
            out.writerow(row)
            f.flush()
            if i%8==0 or i==len(plan):print(i,'of',len(plan),round(time.monotonic()-start,1),'s',flush=True)
