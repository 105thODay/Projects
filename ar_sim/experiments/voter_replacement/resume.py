"""Resume an interrupted study from a verified, complete CSV prefix."""
import csv,os,concurrent.futures,sys,time
from pathlib import Path
import run
def resume(mode):
    start=time.monotonic()
    jobs=run.jobs(mode)
    path=Path(mode+'.csv')
    past=[]
    keys=None
    if path.exists() and path.stat().st_size:
        assert path.read_bytes().endswith(b'\n'), 'Incomplete line. Restore last complete checkpoint.'
        with path.open(newline='') as f:
            rd=csv.DictReader(f)
            keys=rd.fieldnames
            past=list(rd)
        assert len(past)<=len(jobs)
        for row,job in zip(past,jobs):
            assert all(v is not None for v in row.values()) and None not in row
            assert tuple(int(row[k]) for k in ('seed','case_id','arm_id','guard_ms'))==job
            assert (row['scenario'],row['policy'])==(run.CASES[job[1]],run.ARMS[job[2]])
            assert int(row['stable'])+int(row['cross'])==int(row['all_owed'])
    print(mode,len(past),'of',len(jobs),'rows already present',flush=True)
    with concurrent.futures.ThreadPoolExecutor(max_workers=int(os.getenv('WORKERS','8'))) as pool,path.open('a',newline='') as f:
        writer=None
        for n,row in enumerate(pool.map(run.one,jobs[len(past):]),len(past)+1):
            if not writer:
                if keys:assert keys==list(row)
                writer=csv.DictWriter(f,fieldnames=list(row))
                if not keys:writer.writeheader()
            writer.writerow(row)
            f.flush()
            if n%8==0 or n==len(jobs):print(mode,n,'of',len(jobs),round(time.monotonic()-start,1),'s',flush=True)
if __name__=='__main__':
    for study in sys.argv[1:] or ('main','timing'):resume(study)
