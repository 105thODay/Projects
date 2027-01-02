"""Check archived or repeated runtime results using Python 3.10 or later."""
from pathlib import Path
from statistics import median
import sys

def check(path):
    rows = []
    for line in path.read_text().splitlines():
        d = dict(field.split('=') for field in line.split())
        assert d['loss'] in ('true','false')
        d['loss'] = int(d['loss']=='true')
        rss = list(map(int,d.pop('rss_kib').split(',')))
        r = {key:int(value) for key,value in d.items()}
        assert len(rss) >= 2 and min(rss)>0
        assert r['owed']==r['seconds']*(r['peers']-1)*(r['peers']-2)
        for k in ('missing','duplicates','rev_conflicts','revivals','errors'):
            assert r[k]==0, (k,r)
        assert 0<=r['late_or_missing']<=r['owed']
        assert 0<=r['agreement_ms']<=r['tombstone_ms']<(r['seconds']-2)*1000
        assert 0<r['p50_us']<=r['p99_us']<=r['max_us']
        assert 0<r['peak_bits']<=200000
        rows.append(r)
    plan=[(n,12,f) for n in (8,64) for f in (0,1,1,0,0,1)]+[(64,120,1)]
    assert [(r['peers'],r['seconds'],r['loss']) for r in rows]==plan
    for n,sec,f in dict.fromkeys(plan):
        g=[r for r in rows if (r['peers'],r['seconds'],r['loss'])==(n,sec,f)]
        owed=sum(r['owed'] for r in g)
        misses=sum(r['late_or_missing'] for r in g)
        print(n,sec,'loss' if f else 'intact',misses,owed,round(100*misses/owed,4),
            'p99_ms',median(r['p99_us'] for r in g)/1000,
            'agreement_ms',median(r['agreement_ms'] for r in g),
            'delete_ms',median(r['tombstone_ms'] for r in g),
            'peak_bits',max(r['peak_bits'] for r in g))
    print('Extended process RSS KiB (start, end, max)',rss[0],rss[-1],max(rss))
    print('Total deliveries',sum(r['owed'] for r in rows),'late',sum(r['late_or_missing'] for r in rows))
    return rows

if __name__=='__main__':
    check(Path(sys.argv[1]) if len(sys.argv)>1 else Path(__file__).with_name('load.txt'))
