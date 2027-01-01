"""From a verified build, replay pre/post-resumption cases and validation exceptions."""
import run,concurrent.futures,csv,os
from pathlib import Path
def check(binary_dir):
    rows={}
    for part in ['main','extension','validation','intact']:
        with open(part+'.csv') as f:
            for r in csv.DictReader(f):
                job=tuple(int(r[k]) for k in ('seed','case_id','arm_id','guard_ms'))
                assert job not in rows
                rows[job]=r
    plan=[(7201,4,2,650),(7201,4,3,650),(7202,7,4,650),(7203,14,4,650),(7201,15,4,650),
          (7212,13,3,650),(7212,8,3,650),(7201,4,4,650),(7220,10,4,500),(7234,10,4,500),
          (7224,11,4,650),(7234,0,4,500)]
    os.chdir(binary_dir)
    with concurrent.futures.ThreadPoolExecutor(max_workers=int(os.getenv('WORKERS','6'))) as pool:
        for job,record in zip(plan,pool.map(run.one,plan),strict=True):
            assert rows[job]==record,[k for k in rows[job] if rows[job][k]!=record[k]]
            print('Matched',job,record['policy'],record['scenario'],flush=True)
if __name__=='__main__':
    import sys
    if not __debug__:raise RuntimeError('Enable assertions')
    check(Path(sys.argv[1] if len(sys.argv)>1 else '.'))

