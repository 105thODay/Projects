"""Regression checks for the archived edition. Run analyze.py first."""
from analyze import data,median
from collections import Counter
from pathlib import Path
if not __debug__:raise RuntimeError('Enable assertions')
raw={k:data(k+'.csv') for k in ('main','timing','extension','sweep','validation','intact')}
allrows=sum(raw.values(),[])
assert len(allrows)==858
assert len(set(r['seed'] for r in allrows))==36
for x in allrows:
    if x['activated_ms']>=0:assert x['changed']==x['alive']
    if x['policy']!='direct':assert not x['conflict']
    if x['policy'] in ('guarded','backup') and x['activated_ms']>=0:
        assert x['copies']>=3 and x['seals']>=3
    if x['scenario']=='split' and x['policy'] in ('guarded','backup'):
        assert x['activated_ms']>=2500 and x['first_grant_by_4000']==x['A_value']==x['seed_value']==2
assert sum(d['grants_conflict'] for d in allrows)==sum(d['conflict'] for d in allrows)==31
assert Counter(x['scenario'] for x in allrows if x['conflict'])=={'split':12,'hidden_three':6,'hidden_two':1,'saved_grant':12}
paired=data('paired.csv')
p=[x for x in paired if x['reference']=='guarded' and x['policy']=='backup']
assert len(p)==138 and Counter(x['converged'] for x in p)=={0:114,1:24}
assert Counter(x['scenario'] for x in p if x['converged']==1)=={'interrupted':12,'saved_grant':12}
print('Matched guard vs. backup on 138 identical 650 ms schedules. Added 24 completions, no regressions in this matrix.')
def bucket(rows,sc,arm='backup',timer=650):
    return [x for x in rows if (x['scenario'],x['policy'],x['guard_ms'])==(sc,arm,timer)]
original=raw['main']+raw['extension']
for tag in ('interrupted','saved_grant'):
    g=bucket(original,tag)
    assert len(g)==12 and all(x['activator']==2 and x['converged'] and x['checkpoint_ms']<1000 and x['resume_ms']>=1000 and x['new_grant_ms']>1000 for x in g)
    assert all(x['A_value']==x['new_value']==(2 if tag=='saved_grant' else 1) for x in g)
    assert not any(x['converged'] for x in bucket(original,tag,'guarded'))
    print(tag,'n',len(g),'medians since coordinator stopped (ms)',*(f"{k}={median([x[k]-1000 for x in g])}" for k in ('resume_ms','activated_ms','new_grant_ms','all_live_ms')))
g=bucket(original,'no_copy')
assert len(g)==6 and all(x['handoff']>0 and x['checkpoint_ms']==x['activated_ms']==-1 and not x['converged'] for x in g)
early=bucket(original,'early_join')
late=bucket(original,'late_join')
assert len(early)==len(late)==12
assert all(x['converged'] and x['sealed_ms']<1500 for x in early)
assert all(not x['converged'] and x['seals']<3 for x in late)
assert all(x['converged'] and x['changed']==0 for x in bucket(original,'absent'))
assert all(x['grants_conflict'] and x['agree_leader']==x['alive'] for x in bucket(original,'split','direct'))
assert all(x['recovered'] and x['converged'] and x['A_value']==2 for x in bucket(original,'hidden_two'))
print('Validated split decisions, incoming readiness, lost handoff and recovery of prior grants.')
for t,races,edits in ((500,24,2),(650,1,0)):
    v=raw['validation']
    race=bucket(v,'race',timer=t);brief=bucket(v,'brief',timer=t)
    healthy=bucket(raw['intact'],'intact',timer=t)
    assert len(race)==len(brief)==len(healthy)==24
    assert set(x['seed'] for x in brief)==set(range(7213,7237))
    assert sum(x['converged'] for x in race)==races
    assert sum(x['activated_ms']>=0 for x in brief)==edits
    assert all(x['converged'] and x['activated_ms']==-1 for x in healthy)
    assert all(x['converged'] for x in brief)
    print(t,'ms','race completions',races,'/ 24','brief split replacements',edits,'/ 24','intact replacements 0 / 24')
for label,g in [('all',allrows),('guarded with or without backup',[x for x in allrows if x['arm_id']>=3])]:
    print(label,'N',len(g),'converged',sum(x['converged'] for x in g),'conflicts',sum(x['conflict'] for x in g),
          'unresolved',sum(not(x['converged'] or x['conflict']) for x in g),
          'urgent misses same side',sum(x['stable_miss'] for x in g),'/',sum(x['stable'] for x in g),
          'opposite sides',sum(x['cross_miss'] for x in g),'/',sum(x['cross'] for x in g),
          'peak sender bits',max(x['peak_peer_bits'] for x in g))
for case in data('exploratory/pilot.csv'):
    log=Path('exploratory/traces',case['scenario']+'_'+case['policy']+'.txt').read_text().splitlines()
    assert log[-1].startswith('RESULT ')
    for token in log[-1].split()[1:]:
        k,v=token.split('=')
        assert case[k]==(float(v) if '.' in v else int(v))
assert len(data('exploratory/pilot.csv'))==39
print('Checked all 39 earlier pilot traces. Both development passes remain excluded.')

