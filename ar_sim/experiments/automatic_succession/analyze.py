"""Verify the experiment matrix, charge conservation and paired inputs.
Regenerate descriptive tables without a simulator, compiler or network.
"""
import csv,math,statistics as st,collections,hashlib
from pathlib import Path
from run import jobs,ARMS,CASES
from placement import run as placement,write
def data(path):
    with open(path) as f:
        return [{k:v if k in ('policy','scenario','study','reference','model') or v=='' else float(v) if '.' in v or 'e' in v else int(v)
                 for k,v in r.items()} for r in csv.DictReader(f)]
def q95(v):
    return round(sorted(v)[math.ceil(.95*len(v))-1],4) if v else ''
def med(v):return round(st.median(v),4) if v else ''
def verify():
    for line in Path('design.sha256').read_text().splitlines():
        h,name=line.split()
        assert hashlib.sha256(Path(name).read_bytes().replace(b'\r\n',b'\n')).hexdigest()==h,name
    follow=[(s,c,3,650) for s in range(6102,6132) for c in range(1,11) if s<6112 or c in (1,7)]
    roster={'pilot':data('pilot.csv'),'primary':data('primary.csv'),'sensitivity':data('sensitivity.csv'),
            'prevote':data('prevote/followup.csv')}
    assert list(map(len,roster.values()))==[66,960,120,140]
    ids={};groups=collections.defaultdict(list);controls={};paired=[]
    for name,rows in roster.items():
        batch=follow if name=='prevote' else jobs(name)
        assert len(set(batch))==len(rows)
        for d,job in zip(rows,batch,strict=True):
            s,c,a,t=job
            assert tuple(d[k] for k in ('seed','case_id','arm_id','timeout_ms'))==job
            assert d['policy']==ARMS[a] and d['scenario']==CASES[c]
            tag=(d['input_id'],d['all_owed'],d['writer_physical'],d['ask_ms'])
            assert ids.setdefault(s,tag)==tag
            assert d['alive']==(62 if c==8 else (63 if c in (1,6,9) else 64))
            assert d['stable']+d['cross']==d['all_owed']==d['on_time']+d['stable_miss']+d['cross_miss']
            assert d['conflict'] in (0,1) and d['ledger_violations']==d['decode_errors']==0
            assert 0<d['peak_peer_bits']<=200000
            assert d['admin_bits']==8*sum(d.get(k,0)*b for k,b in zip(('req','hb','prepare','promise','accept','ack','nack','probe','support'),(112,96,112,112,128,96,88,96,88)))
            assert d['converged']==int(d['learned']==d['alive'] and not d['disagree'] and not d['conflict'])
            if d['first_value'] and not d['conflict']:assert d['first_value']==d['first_chosen']
            if d['first_grant_ms']>=0:assert 0<=d['first_chosen_ms']<=d['first_grant_ms']+1e-5
            assert (d['elections']>0)==(d['first_replacement']>=0)
            if a==1:assert d['attempts']==d['elections']==0
            if a in (3,4,5) and c in (2,3,4,5):
                n={3:5,4:8,5:64}[a];q=n//2+1
                assert d['voters_A']=={2:n-1,3:n//2,4:{3:2,4:3,5:33}[a],5:{3:3,4:5,5:31}[a]}[c]
                if 1500<=d['first_chosen_ms']<4000:
                    assert (d['voters_A'] if d['first_chosen']==1 else n-d['voters_A'])>=q
            if name=='pilot':continue
            groups[name,CASES[c],ARMS[a],t].append(d)
            if name=='primary':controls[s,c,a]=d
            if name=='primary' and a==1:continue
            base_arm=1 if name=='primary' else 3
            ref=controls[s,c,base_arm]
            fields=['admin_bits','session_frames','session_age_p95_ms','stable_miss','cross_miss','stable_max_ms','peak_peer_bits','attempts','elections']
            delta={k:round(d[k]-ref[k],7) for k in fields}
            for k in ['election_ms','replacement_grant_ms','A_learn_ms','all_live_ms']:
                delta[k]=round(d[k]-ref[k],7) if min(d[k],ref[k])>=0 else ''
            paired.append(dict(study=name,scenario=CASES[c],policy=ARMS[a],timeout_ms=t,seed=s,reference=ARMS[base_arm],**delta))
    out=[]
    for (name,scen,pol,t),g in groups.items():
        n=len(g)
        def total(k):return sum(x[k] for x in g)
        def count(k):return sum(x[k]>0 for x in g)
        def vals(k):return [x[k] for x in g if x[k]>=0]
        d=dict(study=name,scenario=scen,policy=pol,timeout_ms=t,n=n,
               elected=count('elections'),multiple_elections=sum(x['elections']>1 for x in g),
               leader_agreement=sum(x['agree_leader']==x['alive'] for x in g),
               new_grants=len(vals('replacement_grant_ms')),A_learned=len(vals('A_learn_ms')),
               prior_granted=count('grant_at_fault'),A_won=sum(x['first_value']==1 for x in g),
               B_won=sum(x['first_value']==2 for x in g),prior_chosen=sum(0<=x['first_chosen_ms']<1500 for x in g),
               chosen_by_4000=sum(0<=x['first_chosen_ms']<4000 for x in g),
               incumbent_retained=sum(x['final_leader']==0 and x['agree_leader']==x['alive'] for x in g))
        for k in ['conflict','converged','A_by_4000','dual_claim','recovered','elected_before_4000','old_stepdown','incumbent_granted','stable','stable_miss','stable_window','stable_window_miss','cross','cross_miss','ledger_violations','decode_errors']:
            d[k]=total(k)
        for k in ['election_ms','replacement_grant_ms','A_learn_ms','all_live_ms','old_return_ms','admin_bits','attempts','admission_waits','peak_admin_bits','session_age_p95_ms','session_frames']:
            d[k+'_med']=med(vals(k));d[k+'_p95']=q95(vals(k))
        for k in ['peak_peer_bits','stable_max_ms','peak_admin_bits']:
            d[k+'_max']=max(vals(k))
        out.append(d)
    write('summary.csv',out);write('paired.csv',paired)
    placement()
    print('Checked 66 excluded pilot rows, 960 primary rows, 120 timeout variants and 140 exploratory pre-vote rows.')
    print('Verified input pairing, reference hashes of study code, denominators, costs, ledger, election and partition accounting.')
    print('Study,scenario,policy,timer,n,elections_any,conflicts,all_live_agree_value,all_live_agree_leader,median_election_ms,median_new_grant_ms,median_bits')
    for x in out:
        print(','.join(str(x[k]) for k in ('study','scenario','policy','timeout_ms','n','elected','conflict','converged','leader_agreement','election_ms_med','replacement_grant_ms_med','admin_bits_med')))
    return roster
if __name__=='__main__':verify()
