"""Audit raw data and regenerate every numeric results table. Python 3.10+."""
import csv, statistics as st, itertools, collections, math, hashlib
from pathlib import Path
import run, extend, sweep, validation, intact
KINDS='req hb prepare promise accept ack nack probe support ping invite ready seal sealed install stored activate handoff'.split()
BYTES=[112,96,112,112,128,96,88,96,88,80,112,96,112,112,128,96,128,144]
def num(x):
    try:return int(x)
    except ValueError:
        try:return float(x)
        except ValueError:return x
def data(path):
    with open(path,newline='') as f:return [{k:num(v) for k,v in row.items()} for row in csv.DictReader(f)]
def write(name,rows):
    with open(name,'w',newline='') as f:
        w=csv.DictWriter(f,fieldnames=list(rows[0]))
        w.writeheader();w.writerows(rows)
def median(v):return round(st.median(v),4) if v else ''
def p95(v):return round(sorted(v)[math.ceil(.95*len(v))-1],4) if v else ''
def checkhash(path):
    for line in Path(path).read_text().splitlines():
        ref,file=line.split()
        assert hashlib.sha256(Path(file).read_bytes().replace(b'\r\n',b'\n')).hexdigest()==ref,file
def verify(d,job):
    seed,c,a,t=job
    assert tuple(d[k] for k in ('seed','case_id','arm_id','guard_ms'))==job
    assert (d['scenario'],d['policy'],d['timeout_ms'])==(run.CASES[c],run.ARMS[a],650)
    assert d['alive']==[64,61,62,61,64,61,62,61,61,61,64,61,60,61,61,61][c]
    assert d['stable']+d['cross']==d['all_owed']==d['on_time']+d['stable_miss']+d['cross_miss']
    assert d['stable_window_miss']<=d['stable_miss']<=d['stable']
    assert d['cross_miss']<=d['cross']
    assert d['admin_bits']==sum(d[k]*b*8 for k,b in zip(KINDS,BYTES,strict=True))
    assert 0<d['peak_admin_bits']<=d['peak_peer_bits']<=200000 and not d['ledger_violations'] and not d['decode_errors']
    assert (d['A_size'],d['voters_A'])==((61,2) if c in (4,10) else (64,5))
    assert d['converged']==int(d['learned']==d['alive'] and not d['disagree'] and not d['conflict'])
    assert d['grants_conflict']<=d['conflict']
    if d['old_choice'] and d['new_choice'] and d['old_choice']!=d['new_choice']:assert d['conflict']
    if d['first_value']:
        assert 0<=d['first_chosen_ms']<=d['first_grant_ms']
        if not d['conflict']:assert d['first_chosen']==d['first_value']
    if c in (5,6,14):assert (d['grant_at_fault'],d['learned_at_fault'])==(2,1)
    if a==1:assert d['mask']==d['changed']==d['seals']==0
    if a==2:assert not (d['seals'] or d['copies'])
    if d['mask']:
        seats=[j for j in range(13) if d['mask']&(1<<j)]
        assert len(seats)==5 and {j%8 for j in seats}==set(range(5))
    if d['activated_ms']>=0:
        assert 0<=d['begin_ms']<=d['ready_ms']<=d['activated_ms']
        assert d['readies']>=3 and d['mask'] and d['activator'] in (1,2)
        assert d['changed']>0
        if a>=3:
            assert 3<=d['seals']<=d['locked']<=5 and d['copies']>=3
            assert d['ready_ms']<=d['sealed_ms']<=d['stored_ms']<=d['activated_ms']
        if d['activator']==2:
            assert a==4 and d['sealed_ms']<=d['checkpoint_ms']<=d['resume_ms']<=d['activated_ms']
    else:assert d['activator']==-1 and d['changed']==0
    if d['resume_ms']>=0:assert a==4 and d['checkpoint_ms']>=0
    if a!=4:assert d['handoff']==0
    if d['new_value']:assert d['new_grant_ms']>=d['activated_ms']>=0
def proportions():
    pairs=[]
    old=set(range(5))
    def choices(a):return [set(x) for x in itertools.combinations(sorted(a),3)]
    for n in range(6):
        new=set(range(n,5)) | set(range(8,8+n))
        counts=collections.Counter(len(x & y) for x in choices(old) for y in choices(new))
        assert sum(counts.values())==100
        # Choose the number of surviving voters in the first majority.
        exact=sum(math.comb(5-n,k)*math.comb(n,3-k)*math.comb(5-k,3) for k in range(4))
        assert counts[0]==exact
        pairs.append(dict(replaced=n,shared=5-n,ordered_pairs=100,disjoint=counts[0],one_common=counts[1],
                          two_common=counts[2],three_common=counts[3]))
    assert [d['disjoint'] for d in pairs]==[0,6,18,37,64,100]
    write('majorities.csv',pairs)
def describe(label,group):
    d=group[0]
    r=dict(sample=label,scenario=d['scenario'],policy=d['policy'],guard_ms=d['guard_ms'],n=len(group))
    r['completed']=sum(x['converged'] for x in group)
    r['conflicts']=sum(x['conflict'] for x in group)
    r['unresolved']=r['n']-r['completed']-r['conflicts']
    assert r['unresolved']>=0
    for k in ['grants_conflict','dual_claim','recovered','stable','stable_miss','cross','cross_miss',
              'ledger_violations','decode_errors']:r[k]=sum(x[k] for x in group)
    for k,v in [('activated','activated_ms'),('sealed','sealed_ms'),('answered','A_learn_ms'),
                ('backed_up','checkpoint_ms'),('resumed','resume_ms')]:
        r[k]=sum(x[v]>=0 for x in group)
    r['new_agreement']=sum(x['changed']==x['alive'] for x in group)
    r['leader_agreement']=sum(x['agree_leader']==x['alive'] for x in group)
    r['backup_activated']=sum(x['activator']==2 for x in group)
    r['prior_B_kept']=sum(x['converged'] and x['A_value']==2 and x['grant_at_fault']==2 for x in group)
    for k in ['begin_ms','sealed_ms','activated_ms','after_poll_ms','checkpoint_ms','resume_ms','new_grant_ms',
              'grant_from_request_ms','A_learn_ms','all_live_ms','admin_bits','peak_admin_bits','session_age_p95_ms']:
        values=[x[k] for x in group if x[k]>=0]
        r[k+'_med']=median(values);r[k+'_p95']=p95(values)
    for k in ['stable_max_ms','peak_peer_bits','peak_admin_bits']:r[k+'_max']=max(x[k] for x in group)
    return r
def audit():
    if not __debug__:raise RuntimeError('Enable Python assertions')
    for f in ('design.sha256','extension.sha256','sweep.sha256','validation.sha256','intact.sha256'):checkhash(f)
    inputs={};refs={};summaries=[];pairs=[];allrows={}
    for part,plan in [('pilot',run.jobs('pilot')),('main',run.jobs('main')),('timing',run.jobs('timing')),('extension',extend.jobs()),('sweep',sweep.jobs()),('validation',validation.jobs()),('intact',intact.jobs())]:
        rows=data(part+'.csv')
        assert len(set(plan))==len(rows)==len(plan)
        for row,j in zip(rows,plan,strict=True):
            verify(row,j)
            tag=(row['input_id'],row['writer_physical'],row['all_owed'])
            assert inputs.setdefault(j[0],tag)==tag
            assert j not in refs
            refs[j]=row
            if part=='pilot':
                tr=Path('traces',row['scenario']+'_'+row['policy']+'.txt').read_text().splitlines()[-1]
                assert tr.startswith('RESULT ')
                assert {k:num(v) for k,v in (s.split('=') for s in tr.split()[1:])}=={k:v for k,v in row.items() if k not in ('scenario','policy')}
        allrows[part]=rows
        print(part,len(rows),'complete rows, paired input signatures and accounting verified')
    assert len(inputs)==37
    assert len(set(x[1] for x in inputs.values()))==37
    for part in ['main','timing','extension','sweep','validation','intact']:
        for x in allrows[part]:
            seed,c,a,t=(x[k] for k in ('seed','case_id','arm_id','guard_ms'))
            compare=[]
            if part in ('validation','intact'):compare=[4] if t==500 else []
            elif t!=650:compare=[3]
            else:
                if a!=1 and (seed,c,1,650) in refs:compare.append(1)
                if a==4:compare.append(3)
            for ref in compare:
                y=refs[seed,c,ref,650]
                assert y['ask_ms']==x['ask_ms']
                result=dict(sample=part,scenario=x['scenario'],seed=seed,policy=x['policy'],guard_ms=t,
                            reference=y['policy'],reference_ms=650)
                for k in ('converged','conflict','admin_bits','peak_peer_bits','stable_miss','cross_miss','session_age_p95_ms',
                          'activated_ms','A_learn_ms','all_live_ms'):
                    result[k]=round(x[k]-y[k],5) if min(x[k],y[k])>=0 else ''
                pairs.append(result)
    write('paired.csv',pairs)
    for part,arr in [('main',allrows['main']),('timing',allrows['timing']),('extension',allrows['extension']),
            ('sweep',allrows['sweep']),('validation',allrows['validation']),('intact',allrows['intact']),
            ('matched',allrows['main']+allrows['extension']+allrows['timing']+allrows['sweep'])]:
        groups=collections.defaultdict(list)
        for x in arr:groups[x['case_id'],x['arm_id'],x['guard_ms']].append(x)
        for k,g in sorted(groups.items()):
            summaries.append(describe(part,g))
    write('summary.csv',summaries)
    proportions()
    print('Verified all traces for the final pilot and enumerated 600 pairs of majorities.')
    print('Sample  Arm   N   Completed  Unresolved  Conflicting  Max sender bits  Same-side misses / total')
    for part in ('main','timing','extension','sweep','validation','intact'):
        for pol in run.ARMS[1:]:
            g=[x for x in allrows[part] if x['policy']==pol]
            if not g:continue
            s=describe(part,g)
            print(part,pol,*(s[k] for k in ('n','completed','unresolved','conflicts','peak_peer_bits_max','stable_miss')),'/',s['stable'])
    return allrows
if __name__=='__main__':audit()

