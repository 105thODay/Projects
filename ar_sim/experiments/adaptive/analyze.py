"""Paired inference and cost checks. Uses the collected data only."""
import argparse
import csv
import gzip
from pathlib import Path
from statistics import mean, stdev
import numpy as np

from collect import write, check
from run import pilot, test, stress, cases


def records(file):
    reader = gzip.open if file.suffix == '.gz' else open
    with reader(file, 'rt') as f:
        for row in csv.DictReader(f):
            yield {k: number(x) for k,x in row.items()}


def number(x):
    try:
        return int(x)
    except ValueError:
        try:
            return float(x)
        except ValueError:
            return x


def bootstrap(values):
    # Same seed indices across outcomes. No display-frame resampling.
    arr = np.array(values)
    rng = np.random.default_rng(640830)
    sims = rng.choice(arr, (20000,len(arr))).mean(axis=1)
    lo,hi = np.percentile(sims,[2.5,97.5])
    return dict(n=len(arr), gain=round(mean(values),7), lo=round(float(lo),7),
                hi=round(float(hi),7), positive=sum(x>0 for x in values))


def key(row):
    return tuple(row[k] for k in ('scenario','seed','arm','block'))


def interpolate(points, cost, name):
    ordered = sorted(points,key=lambda r:r['session_bits'])
    for left,right in zip(ordered,ordered[1:]):
        a,b = left['session_bits'],right['session_bits']
        if a <= cost <= b and a < b:
            return left[name]+(right[name]-left[name])*(cost-a)/(b-a)
    raise ValueError(f'No bracket at {cost} bits')


def analyze(root):
    trials = list(records(root/'runs.csv'))
    r = {key(x):x for x in trials}
    planned = {c for stage in ('tune','pilot','test','stress','sweep','smooth')
               for c in cases(stage) if c[1]!='101repeat'}
    check(set(r)==planned and len(trials)==len(planned), 'Missing, duplicate or unexpected trials')
    ledgers = list(records(root/'senders.csv.gz'))
    send = {(*key(x),x['id']):x for x in ledgers}
    check(len(ledgers)==len(send)==len(r)*64, 'Missing or duplicate sender rows')
    groups = {}
    for row in records(root/'windows.csv.gz'):
        k = (*key(row),row['group'],row['index'])
        check(k not in groups and row['frames']==45*row['windows'], k)
        groups[k] = row
        if row['group']=='all':
            r[key(row)].update({'window_'+k:row[k] for k in
                                ('motion_m','p95_m','outside_ms','unrecovered')})
    check(len(groups)==sum(c[3]+5 for c in planned), 'Missing window groups')
    by_window = []
    for group, ids in [('kind', range(1,5)), ('phase', range(1,6))]:
        for idx in ids:
            for arm in ('B1','C','D'):
                xs = [groups['primary',i,arm,5,group,idx] for i in test]
                check(all(row['windows'] > 0 for row in xs), (group,idx))
                by_window.append(dict(group=group,index=idx,arm=arm,n=len(xs),
                                      windows=sum(x['windows'] for x in xs),
                                      **{k:round(mean(x[k] for x in xs),7)
                                         for k in ('motion_m','p95_m','outside_ms')}))
    write(root/'maneuvers.csv',by_window)
    mismatches=[]
    for case, row in r.items():
        row['eligible_pct']=100*row['eligible']/row['near'] if row['near'] else -1
        row['kbps']=row['session_bits']/(64*75*1000)
        row['failures']=sum(row[k] for k in ('late','lost','rejected','incorrect'))
        row['missed_frames']=row['missing']+row['cell_missing']
        row['bad_senders']=0
        s,i,a,b=case
        ref=r[s,i,'B1',b]
        row['cost_delta_pct']=100*(row['session_bits']/ref['session_bits']-1)
        row['max_sender_pct']=0
        for j in range(64):
            x,y=send[*case,j],send[s,i,'B1',b,j]
            delta=abs(x['bits']-y['bits'])
            tolerance=max(x['max_packet'],y['max_packet'],.01*y['bits'])
            row['bad_senders']+=int(delta>tolerance)
            if delta>tolerance:
                mismatches.append(dict(scenario=s,seed=i,arm=a,block=b,sender=j,
                                       b1_bits=y['bits'],arm_bits=x['bits'],
                                       delta_bits=x['bits']-y['bits'],
                                       tolerance_bits=round(tolerance,2)))
            row['max_sender_pct']=max(row['max_sender_pct'],100*delta/y['bits'])
        row['matched']=int(row['bad_senders']==0 and abs(row['cost_delta_pct'])<=1)
    write(root/'mismatches.csv.gz',mismatches)

    # Assemble direct paired comparisons, retaining all seeds including cost misses.
    contrasts=[]
    def add(label, a, b, name, x):
        contrasts.append(dict(scenario=label, comparison=f'{a}-{b}',metric=name,**bootstrap(x)))

    measures=('p95_m','motion_m','cell_m','worst_m','window_p95_m','window_motion_m',
              'window_outside_ms','outside_frac','age95_ms','age99_ms','jump_deg','eligible_pct')
    for s in ('primary','smooth'):
        def values(a,name):
            return [r[s,i,a,5][name] for i in test]
        for a,b in [('B1','C'),('D','C'),('B0','C'),('B0','B1'),('B1','D')]:
            for name in measures:
                add(s,a,b,name,[x-y for x,y in zip(values(a,name),values(b,name))])
        add(s,'A','B0','p95_m',[x-y for x,y in zip(values('B0','hold_m'),values('B0','p95_m'))])
    curves=[]
    for i in test:
        base=r['primary',i,'B1',5]
        for a in ['C','D']:
            pts=[r['primary',i,a,b] for b in [6,5,4]]
            check(pts[0]['session_bits']<pts[1]['session_bits']<pts[2]['session_bits'], (i,a))
            cost=base['session_bits']
            item=dict(seed=i,arm=a,target_bits=cost)
            for name in ['p95_m','motion_m','window_motion_m','window_p95_m']:
                item[name]=interpolate(pts,cost,name)
            curves.append(item)
    for a in ['C','D']:
        for name in ['p95_m','motion_m','window_motion_m','window_p95_m']:
            add('aggregate_interpolation','B1',a,name,
                [r['primary',x['seed'],'B1',5][name]-x[name] for x in curves if x['arm']==a])
    write(root/'interpolated.csv',curves)
    write(root/'intervals.csv',contrasts)

    summary=[]
    by_run=[]
    for label in ['pilot','primary','smooth',*stress]:
        s='primary' if label=='pilot' else label
        seeds=pilot if label=='pilot' else test if label in ('primary','smooth') else test[:3]
        for b in ([6,5,4] if label=='primary' else [5]):
            for a in ['B0','B1','C','D']:
                if (s,seeds[0],a,b) not in r:
                    continue
                xs=[r[s,i,a,b] for i in seeds]
                summary_row=dict(scenario=label,arm=a,block=b,n=len(xs))
                for k in (*measures,'hold_m','kbps','air_pct','stale_ms','delay_s','cell_tx','control','session_tx'):
                    summary_row[k]=round(mean(x[k] for x in xs),7)
                for k in ('matched','bad_senders','failures','obligations','lost','missed_frames',
                          'violations','wire_errors','shed','requests','repairs','window_unrecovered'):
                    summary_row[k]=sum(x[k] for x in xs)
                for k in ('rolling','max_sender_pct','cost_delta_pct','peak100'):
                    summary_row['max_abs_'+k]=round(max(abs(x[k]) for x in xs),7)
                summary_row['failure_pct']=round(100*summary_row['failures']/summary_row['obligations'],8)
                summary.append(summary_row)
                for x in xs:
                    by_run.append({k:x[k] for k in ('scenario','seed','arm','block','session_bits',
                                                    'bad_senders','matched','max_sender_pct','cost_delta_pct')})
    write(root/'summary.csv',summary)
    write(root/'cost.csv',by_run)
    sd=stdev(r['primary',i,'B1',5]['p95_m']-r['primary',i,'C',5]['p95_m'] for i in pilot)
    print(f'Pilot SD {sd:.5f} m, estimated half-width {1.96*sd/len(test)**.5:.5f} m')
    for x in contrasts:
        if x['metric']=='p95_m':
            print(x)

    guards=[]
    for s in ['primary',*stress,'smooth']:
        base,candidate=[next(x for x in summary if x['scenario']==s and x['arm']==a
                             and x['block']==5) for a in ('B1','C')]
        def diff(k):
            return round(candidate[k]-base[k],8)
        bounded=s in ('mechanism','crowd','erased','nav')
        row=dict(scenario=s, cost_ok=candidate['matched']==candidate['n'],
                 wire_ledger_ok=candidate['violations']==candidate['wire_errors']==0
                 and candidate['max_abs_rolling']<=200000,
                 missing_delta=diff('missed_frames'),cell_delta_m=diff('cell_m'),
                 eligible_delta_pp=diff('eligible_pct') if s!='mechanism' else '',
                 failures_delta=diff('failures'),failure_delta_pp=diff('failure_pct'),
                 urgent_ok=diff('failures')<=0 if bounded else diff('failure_pct')<=.01)
        row['other_limits_ok']=(row['wire_ledger_ok'] and row['urgent_ok'] and
                                row['missing_delta']<=0 and row['cell_delta_m']<=.05 and
                                (s=='mechanism' or row['eligible_delta_pp']>=-1))
        guards.append(row)
    write(root/'guards.csv',guards)
    lower={x['comparison']:x['lo'] for x in contrasts if x['scenario']=='primary' and x['metric']=='p95_m'}
    adopt=lower['B1-C']>.10 and lower['D-C']>0 and all(
        g['cost_ok'] and g['other_limits_ok'] for g in guards if g['scenario']!='smooth')
    print('Adopt C' if adopt else 'Keep fixed publication')


if __name__=='__main__':
    p=argparse.ArgumentParser()
    p.add_argument('root',type=Path)
    analyze(p.parse_args().root)
