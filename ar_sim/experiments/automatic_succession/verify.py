"""Regression tests for this run, separate from the descriptive analysis."""
from analyze import data
from collections import Counter
import csv,hashlib
from pathlib import Path
r=data('primary.csv')
s=data('sensitivity.csv')
p=data('prevote/followup.csv')
assert (len(r),len(s),len(p))==(960,120,140)
for row in data('pilot.csv'):
    log=Path('traces',row['scenario']+'_'+row['policy']+'.txt').read_text().splitlines()
    assert log[-1].startswith('RESULT ')
    fields=dict(x.split('=') for x in log[-1].split()[1:])
    assert all((float(v) if '.' in v else int(v))==row[k] for k,v in fields.items())
print('All 66 pilot traces agree with the pilot table.')
full=[x for x in r if x['arm_id'] in (3,4,5)]
assert len(full)==570
def count(rows,scenario,fn):
    g=[d for d in rows if d['scenario']==scenario]
    return sum(bool(fn(d)) for d in g),len(g)
assert count(full,'hidden',lambda x:x['grant_at_fault']==2 and x['learned_at_fault']==1 and x['recovered'] and x['A_value']==2)==(90,90)
assert count(full,'isolated',lambda x:x['dual_claim'] and x['A_value']==1 and x['old_value']==1 and x['old_stepdown'])==(90,90)
assert count(full,'two_stops',lambda x:x['first_replacement']==2 and x['converged'])==(30,30)
assert count(full,'restart',lambda x:x['old_return_ms']>=0 and x['old_value']==x['A_value']==1)==(30,30)
assert count(full,'stop',lambda x:x['first_replacement']==1 and x['converged'])==(90,90)
assert len(set(x['writer_physical'] for x in full if x['scenario']=='stop'))==30
assert not any(x['conflict'] for x in full+p+s)
for a in (2,6):
    weak=[x for x in r if x['arm_id']==a]
    assert count(weak,'hidden',lambda x:x['conflict'])==(30,30)
    assert count(weak,'isolated',lambda x:x['conflict'])==(30,30)
print('Passed stop, isolation, hidden-decision, restart and first-backup failure regression tests.')
for d in r+p+s:
    assert 0<d['peak_peer_bits']<=200000
    assert not d['ledger_violations'] and not d['decode_errors']
    if d['conflict']:assert not d['converged']
for title,rows in [('Primary replicated',full),('Timing sensitivity',s),('Exploratory pre-vote',p)]:
    print(title,len(rows),'conflict',sum(x['conflict'] for x in rows),'value convergence',sum(x['converged'] for x in rows),
          'leader agreement',sum(x['agree_leader']==x['alive'] for x in rows),
          'same-side misses',sum(x['stable_miss'] for x in rows),'of',sum(x['stable'] for x in rows))
print('Excluded pilot and reported all unresolved or inconsistent trials separately.')

# The 650 ms comparison uses identical heartbeat interruption schedules.
def scenario(rows,c):
    return [x for x in rows if x['scenario']==c and x['policy']=='quorum5']
def changes(rows):
    return {x['seed'] for x in scenario(rows,'brief') if x['elections']}
plain=changes(r)
polled=changes(p)
assert len(plain)==7 and len(polled)==1 and polled<plain
assert len(changes([x for x in s if x['timeout_ms']==350]))==30
assert len(changes([x for x in s if x['timeout_ms']==950]))==0
for rows,retained in [(r,0),(p,20)]:
    both=scenario(rows,'even')+scenario(rows,'A33')
    assert len(both)==20
    assert sum(x['final_leader']==0 and x['agree_leader']==x['alive'] for x in both)==retained
for name,peer,n in [('stop',1,30),('two_stops',2,10)]:
    rows=scenario(p,name)
    assert len(rows)==n and all(x['first_replacement']==peer and x['replacement_grant_ms']>=0 and x['converged'] for x in rows)
assert all(x['agree_leader']==x['alive'] and x['converged'] for x in full+s+p)
print('Validated paired false elections, incumbent retention, backup order, final values and leaders.')
