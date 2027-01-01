"""Run with Python 3.10+ in the directory containing the study build."""
import os,subprocess,sys,csv,concurrent.futures,time
from pathlib import Path
BASE="""Q0 1 nodes=64 cells=8 stateHz=15 sessionHz=3 controlHz=5 repairCommon=1 fanout=common
sharedEncode=1 lendUrgentShare=0 repairShareBits=32000 repairHz=0 warmupS=1 durationS=7
drainS=1 wire=tak_lean align=1 urgentShareBits=86184 channel=manet phyBps=20000000
manetTail=0 widePct=100 inputMinGapUs=154000 lossProb=0""".split()
cases=["intact_single","isolated_writer","four_four","five_three","split_writer_B","split_writer_A","intact_race","four_four_single"]
arms=["none","writer","council","roster"]
def run(job):
    seed,case,arm=job
    env=dict(os.environ,SA_CASE=str(case),SA_ARM=str(arm))
    proc=subprocess.run(['./build/ar_sim',*BASE,f'seed={seed}'],env=env,check=True,capture_output=True,text=True)
    if seed==5001:
        Path('example_logs',cases[case]+'_'+arms[arm]+'.log').write_text(proc.stdout)
    res,=[s for s in proc.stdout.splitlines() if s.startswith('RESULT ')]
    d=dict(pair.split('=') for pair in res.split()[1:])
    assert (int(d['seed']),int(d['case_id']),int(d['arm_id']))==job
    assert int(d['stable'])+int(d['cross'])==int(d['all_owed'])
    assert int(d['stable_miss'])+int(d['cross_miss'])+int(d['on_time'])==int(d['all_owed'])
    assert int(d['requests_tx'])*1024+int(d['votes_tx'])*768+int(d['notices_tx'])*1152==int(d['admin_bits'])
    return dict(scenario=cases[case],policy=arms[arm],**d)
if __name__=='__main__':
    Path('example_logs').mkdir(exist_ok=True)
    smoke='--smoke' in sys.argv
    jobs=[(s,c,a) for s in range(5001,5002 if smoke else 5031) for c in range(8) for a in range(4)]
    start=time.monotonic()
    with concurrent.futures.ThreadPoolExecutor(max_workers=int(os.environ.get('WORKERS','6'))) as pool, \
         open('smoke.csv' if smoke else 'runs.csv','w',newline='') as f:
        for i,r in enumerate(pool.map(run,jobs)):
            if i==0:
                writer=csv.DictWriter(f,fieldnames=r)
                writer.writeheader()
            writer.writerow(r)
            if (i+1)%32==0:
                f.flush()
                print(i+1,'/',len(jobs),round(time.monotonic()-start,1),'seconds',flush=True)
