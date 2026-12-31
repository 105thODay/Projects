"""Freeze the cutoffs from fixed-schedule decision opportunities. No held-out inputs."""
from pathlib import Path
import csv
import json
import statistics as st
import sys

def rows(folder, name):
    with (folder / (name + '.csv')).open() as f:
        yield from csv.DictReader(f)

def tune(work):
    def run(i):
        return work / f'primary-{i}-B1-5'
    scores = {a: [] for a in ('C','D')}
    delays = []
    for i in range(101,106):
        delays.append(float(next(rows(run(i),'metrics'))['delay_s']))
        for r in rows(run(i),'decisions'):
            if 45_000_000 <= int(r['tick']) < 585_000_000 and r['slot']=='2':
                for a in scores:
                    scores[a].append(float(r['score_'+a.lower()]))
    return dict(delay=round(st.mean(delays),4),
                **{a:st.quantiles(s,n=100,method='inclusive')[69] for a,s in scores.items()})

if __name__=='__main__':
    print(json.dumps(tune(Path(sys.argv[1])),indent=2))
