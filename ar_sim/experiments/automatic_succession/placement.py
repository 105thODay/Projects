"""Exact conditional placement counts, independent of radio timing and simulations."""
from math import comb
from collections import Counter
from itertools import combinations
import csv
def write(path,rows):
    with open(path,'w',newline='') as f:
        w=csv.DictWriter(f,fieldnames=list(rows[0]))
        w.writeheader();w.writerows(rows)
def summarize(model,a,v,counts):
    # The incumbent always belongs to B and holds one vote. Counts indexed by A votes.
    q=v//2+1;total=sum(counts.values())
    qa=sum(n for k,n in counts.items() if k>=q)
    qb=sum(n for k,n in counts.items() if v-k>=q)
    assert not any(k>=q and v-k>=q for k,n in counts.items() if n)
    neither=total-qa-qb
    return dict(model=model,peers_A=a,voters=v,quorum=q,placements=total,
                A_eligible=qa,B_eligible=qb,neither=neither,
                A_pct=round(100*qa/total,5),B_pct=round(100*qb/total,5),neither_pct=round(100*neither/total,5))
def run():
    out=[]
    for v in (5,8,64):
        for a in range(1,64):
            hist={k:comb(a,k)*comb(63-a,v-1-k) for k in range(v)}
            assert sum(hist.values())==comb(63,v-1)
            out.append(summarize('uniform_peer_split',a,v,hist))
        for cells_A in range(1,8):
            # Fix the cells of the voters, enumerate all intact splits excluding cell 0.
            # For v=5 or 8, one voter each in cells 0 through v-1.
            counts=Counter(sum((8 if v==64 else int(cell<v)) for cell in group)
                           for group in combinations(range(1,8),cells_A))
            out.append(summarize('whole_cells',8*cells_A,v,counts))
    write('placement.csv',out)
    # Verify fixed-set quorum intersection sizes without enumerating 2^64 voter sets.
    intersections=[]
    for v in (5,8,64):
        q=v//2+1
        for k in range(2*q-v,q+1):
            n=comb(v,q)*comb(q,k)*comb(v-q,q-k)
            assert k>=1 and n>0
            intersections.append(dict(voters=v,quorum=q,common=k,ordered_quorum_pairs=n))
        assert sum(x['ordered_quorum_pairs'] for x in intersections if x['voters']==v)==comb(v,q)**2
    write('intersection.csv',intersections)
    print('Checked 210 placement cases and all quorum sizes.')
if __name__=='__main__':run()
