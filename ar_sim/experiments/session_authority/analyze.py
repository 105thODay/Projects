"""Check replication invariants, summarize every seed, and retain paired impacts."""
import csv, math, statistics as stats, collections
from pathlib import Path
from run import cases,arms

def read(path):
    out=[]
    with open(path) as f:
        for d in csv.DictReader(f):
            for k,v in list(d.items()):
                if k not in ['scenario','policy']:
                    d[k]=float(v) if '.' in v or 'e' in v else int(v)
            out.append(d)
    return out

def save(path,rows):
    with open(path,'w',newline='') as f:
        w=csv.DictWriter(f, fieldnames=list(rows[0]))
        w.writeheader()
        w.writerows(rows)

primary=read('runs.csv')
extra=read('recovery/runs.csv')
assert len(primary)==960 and len(extra)==120
lookup={(x['seed'],x['case_id'],x['arm_id'],x.get('mode',0)):x for x in primary+extra}
assert len(lookup)==1080
assert set(lookup)=={(s,c,a,0) for s in range(5001,5031) for c in range(8) for a in range(4)}|{(s,2,a,m) for s in range(5001,5031) for a in (2,3) for m in (1,2)}
for s in range(5001,5031):
    key=[x for x in primary+extra if x['seed']==s]
    assert len(set((x['input_id'],x['all_owed'],x['at_ms']) for x in key))==1
    for a in [0,2,3]:
        u,v=lookup[s,4,a,0],lookup[s,5,a,0]
        assert all(u[k]==v[k] for k in u if k not in ('scenario','case_id','writer')), 'irrelevant writer affected vote'
    for c,k in [(6,0),(7,2)]:
        u,v=lookup[s,c,0,0],lookup[s,k,0,0]
        assert all(u[n]==v[n] for n in u if n not in ('scenario','case_id'))
for x in primary+extra:
    a,c=x['arm_id'],x['case_id']
    assert x['all_owed']==x['stable']+x['cross']==x['on_time']+x['stable_miss']+x['cross_miss']
    assert x['requests']==x['accepted']+x['rejected']+x['pending']
    assert x['ledger_violations']==x['decode_errors']==0 and x['peak_peer_bits']<=200000
    assert x['A_size']==[32,63,32,40,31,31,32,32][c]
    assert x['votes_tx']*768+x['notices_tx']*1152+x['requests_tx']*1024+sum(x.get(k,0) for k in ['collect_tx','report_tx','ack_tx'])*768+x.get('retry_tx',0)*1280==x['admin_bits']
    assert x['conflict']==0 and x['accepted']<=1
    assert x['learned']==64 if x['winner'] else x['learned']==0
    if a==0:
        assert x['requests']==x['admin_bits']==x['winner']==0
    if a==2:
        assert x['voters_A']==[4,7,4,5,5,5,4,4][c]
    if a==3:
        assert x['voters_A']==x['A_size']
    if x['winner'] and x['committed_by_3500'] and c not in (0,6):
        in_a=x['voters_A']
        assert (in_a if x['winner']==1 else [0,1,8,64][a]-in_a)>=[0,1,5,33][a]
    if x.get('mode',0):
        q=[0,1,5,33][a]
        if x['tied']:
            assert x['reports_A']==x['reports_B']==q-1
        if x['winner']:
            assert x['winner']==1 and x['tied'] and x['acks']>=q and not x['committed_by_3500']
    elif x['winner']:
        assert x['locks_A' if x['winner']==1 else 'locks_B']>=[0,1,5,33][a]
        assert x['locks_A']+x['locks_B']<=[0,1,8,64][a]
    if x['pending']:
        assert x['decision_ms']<0
groups=collections.defaultdict(list)
pair=[]
for r in primary+extra:
    seed,c,a,mode=r['seed'],r['case_id'],r['arm_id'],r.get('mode',0)
    group=['primary','complete_evidence','one_report_withheld'][mode]
    groups[group,r['scenario'],r['policy']].append(r)
    if not a: continue
    base=lookup[seed,c,0,0]
    delta={k:r[k]-base[k] for k in ('stable_max_ms','stable_miss','cross_miss','cross_unapplied','post_miss','session_frames','repairs','session_age_p95_ms','avatar_near_p95_m','avatar_far_p95_m','peak_peer_bits')}
    pair.append(dict(study=group,scenario=r['scenario'],policy=r['policy'],seed=seed,**delta))
save('paired_minus_control.csv',pair)
def med(v):
    return round(stats.median(v),4) if v else ''
def p95(v):
    return round(sorted(v)[math.ceil(.95*len(v))-1],4) if v else ''
out=[]
for (stage,case,policy),rows in groups.items():
    assert len(rows)==30
    def vals(k):
        return [r[k] for r in rows if r[k]>=0]
    def total(k):
        return sum(vals(k))
    commits=sum(bool(r['winner']) for r in rows)
    summary=dict(study=stage,scenario=case,policy=policy,n=len(rows),
            grants_before_3500=total('committed_by_3500'),grants=commits,
            A_grants=sum(x['winner']==1 for x in rows),B_grants=sum(x['winner']==2 for x in rows),
            converged=sum(x['learned']==64 for x in rows),
            admin_bits_per_grant=round(total('admin_bits')/commits,3) if commits else '')
    for k in ['requests','accepted','rejected','pending','deferred','conflict','stable','stable_miss','stable_window','stable_window_miss','cross','cross_miss','cross_unapplied','post','post_miss','all_owed','on_time','ledger_violations','decode_errors']:
        summary[k]=total(k)
    for k in ['decision_ms','component_ms','converged_ms','heal_ms','A_response_ms','B_response_ms','admin_bits','peak_admin_bits','admission_waits','session_frames','session_age_p95_ms','avatar_near_p95_m','avatar_far_p95_m']:
        summary[k+'_median']=med(vals(k))
        summary[k+'_p95']=p95(vals(k))
    for k in ['stable_max_ms','peak_admin_bits','peak_peer_bits']:
        summary[k+'_max']=max(vals(k))
    out.append(summary)
save('summary.csv',out)
# Negative control for the capacity invariant. Abstract set union, no Rust code.
both=set(range(49))
left,right=set(both),set(both)
if len(left)<50: left.add(50)
if len(right)<50: right.add(51)
assert len(left)==len(right)==50 and len(left|right)==51
print('1080 rows, 30 paired schedules, 36 groups. All accounting and safety assertions passed.')
print('Two local checks with distinct IDs and no admission order give',len(left|right),'items on union.')
for d in out:
    if d['policy']=='none':continue
    print(*(d[k] for k in ['study','scenario','policy','grants_before_3500','A_grants','B_grants','decision_ms_median','decision_ms_p95','converged_ms_median','heal_ms_median','admin_bits_median','stable_miss','cross_unapplied','post_miss']))

