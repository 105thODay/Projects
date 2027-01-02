"""Validate the published matrix and recompute paper summaries without running sockets."""
import csv
from pathlib import Path
from check import check

root = Path(__file__).resolve().parent
rows = check(root/'load.txt')
assert sum(r['owed'] for r in rows)==752976
assert sum(r['late_or_missing'] for r in rows)==4691
assert max(r['peak_bits'] for r in rows)==103120
records = {}
for line in (root/'simulation.txt').read_text().splitlines():
    case,*fields=line.split()
    records.setdefault(case,[]).append({k:int(v) for k,v in (x.split('=') for x in fields)})
assert {(r['seed'],r['ppm']) for r in records['channel']}=={(s,p) for s in (101,202,303) for p in (-100,100)}
assert sum(r['events'] for r in records['channel'])==600
assert all(r['late']==r['repaired']==10 and r['peak_bits']<=200000 and r['out_of_order']>0 for r in records['channel'])
assert {r['peers'] for r in records['partition']}=={8,64}
assert all(r['split_ms']==6000 and r['heal_ms']==366 for r in records['partition'])
assert {r['shift_us'] for r in records['restart']}=={-60000000,0,60000000}
assert all(r['new']==2 and r['old_replays']==r['duplicates']==0 for r in records['restart'])
assert records['stall']==[dict(seconds=60,virtual_s=1801,total=9000,drained=8955,drops=45,peak=256,tx_history=1024,rx_window=1024)]
with (root/'memory.csv').open() as f:
    samples=[{k:int(v) for k,v in r.items()} for r in csv.DictReader(f)]
assert all(0<r['rss_kib'] and 0<=r['peak_bits']<=200000 and r['max_tx_history']<=1024 and r['max_rx_window']<=1024 for r in samples)
assert all(a['elapsed_s']<b['elapsed_s'] for a,b in zip(samples,samples[1:]))
last=samples[-1]
assert last['elapsed_s']>=211 and last['issued']==last['accepted']+last['refused']==80640
assert last['max_rx_window']==last['max_tx_history']==1024
print('Final memory control',last,'delivery count delta',last['received']-63*last['accepted'])
assert (last['accepted'],last['refused'],last['received'],last['errors'],last['peak_bits'])==(80499,141,5071437,0,198656)
assert last['received']==63*last['accepted']
assert [(r['elapsed_s'],r['rss_kib']) for r in samples if r['elapsed_s'] in (0,171,212)]==[(0,23244),(171,183040),(212,184156)]
print('Verified 13 load runs, 12 virtual schedules and the memory control')
