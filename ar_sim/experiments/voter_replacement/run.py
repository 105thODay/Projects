"""Voter replacement experiment. Run in this directory after build.py."""
import os,sys,csv,concurrent.futures,time,subprocess
from pathlib import Path
BASE="""Q0 1 nodes=64 cells=8 stateHz=15 sessionHz=3 controlHz=5 repairCommon=1 fanout=common
sharedEncode=1 lendUrgentShare=0 repairShareBits=32000 repairHz=0 warmupS=1 durationS=7
drainS=1 wire=tak_lean align=1 urgentShareBits=86184 channel=manet phyBps=20000000
manetTail=0 widePct=100 inputMinGapUs=154000 lossProb=0""".split()
CASES=['intact','staggered','two_out','three_out','split','hidden_three','hidden_two','interrupted','late_join','loss','brief','race','absent','early_join','saved_grant','no_copy']
ARMS=['','fixed','direct','guarded','backup']
def jobs(mode):
    if mode=='pilot':
        return [(7200,c,a,650) for c in range(len(CASES)) for a in ((1,2,3,4) if c in (1,7,14,15) else (1,2,3))]
    if mode=='main':
        return [(s,c,a,650) for s in range(7201,7213) for c in range(len(CASES))
                if s<=7206 or c in (1,4,7,8,11,13,14)
                for a in ((1,2,3,4) if c in (1,7,14) else (3,4) if c==15 else (1,2,3))]
    if mode=='timing':
        return [(s,c,3,t) for s in range(7201,7213) for c in (10,11) for t in (350,950)]
    raise ValueError(mode)
def one(job):
    s,c,a,t=job
    env={k:v for k,v in os.environ.items() if not k.startswith('LS_')}
    env.update(LS_CASE=str(c),LS_ARM=str(a),LS_TIMEOUT="650",LS_GUARD=str(t))
    if s==7200:env.update(LS_TRACE="1")
    proc=subprocess.run(['./build/ar_sim',*BASE,'seed='+str(s)],env=env,text=True,capture_output=True,check=True)
    if s==7200:
        Path('traces',CASES[c]+'_'+ARMS[a]+'.txt').write_text('\n'.join(line for line in proc.stdout.splitlines() if line.startswith(('EVENT ','RESULT ')))+'\n')
    line,=[l for l in proc.stdout.splitlines() if l.startswith('RESULT ')]
    d=dict(x.split('=') for x in line.split()[1:])
    assert tuple(int(d[k]) for k in ('seed','case_id','arm_id','guard_ms'))==job
    assert int(d['stable'])+int(d['cross'])==int(d['all_owed'])
    assert int(d['stable_miss'])+int(d['cross_miss'])+int(d['on_time'])==int(d['all_owed'])
    assert sum(8*b*int(d[k]) for k,b in zip(('req','hb','prepare','promise','accept','ack','nack','probe','support','ping','invite','ready','seal','sealed','install','stored','activate','handoff'),(112,96,112,112,128,96,88,96,88,80,112,96,112,112,128,96,128,144)))==int(d['admin_bits'])
    return dict(scenario=CASES[c],policy=ARMS[a],**d)
if __name__=='__main__':
    mode=sys.argv[1] if len(sys.argv)>1 else 'pilot'

    Path('traces').mkdir(exist_ok=True)
    batch=jobs(mode);start=time.monotonic()
    with concurrent.futures.ThreadPoolExecutor(max_workers=int(os.environ.get('WORKERS','8'))) as pool,open(mode+'.csv','w',newline='') as f:
        for i,r in enumerate(pool.map(one,batch)):
            if not i:
                w=csv.DictWriter(f,fieldnames=r); w.writeheader()
            w.writerow(r)
            if (i+1)%12==0 or i+1==len(batch):
                f.flush()
                print(i+1,'/',len(batch),round(time.monotonic()-start,1),'s',flush=True)
