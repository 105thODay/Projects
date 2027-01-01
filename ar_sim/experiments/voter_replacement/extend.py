"""Exploratory extension. Reuse only the cases for which a paired comparison is needed."""
from pathlib import Path
import os,time,concurrent.futures,csv
import run
def jobs():
    original=set(run.jobs('main'))
    # Fill the gaps for the backup policy, and balance the 650 ms
    # brief-outage case for the 12 matched sensitivity schedules.
    return ([(s,c,4,t) for s,c,a,t in run.jobs('main') if a==3 and (s,c,4,t) not in original]
            + [(s,10,3,650) for s in range(7207,7213)])
if __name__=='__main__':
    plan=jobs()
    assert len(set(plan))==len(plan) and not set(plan).intersection(run.jobs('main'))
    path=Path('extension.csv')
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
