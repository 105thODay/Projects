"""Fast checks for the trial executable and the analysis conventions."""
import argparse
import csv
import filecmp
import os
from pathlib import Path
import subprocess
import tempfile

from analyze import bootstrap, interpolate
from run import frozen
from pilot import rows


def smoke(exe, directory, arm, block=5):
    directory.mkdir()
    env=dict(os.environ, DETAIL='1')
    for key in ('SMOOTH_YAW','WRAP_YAW','AUDIT'):
        env.pop(key, None)
    subprocess.run([exe, 'primary', '101', arm, str(block), str(frozen.get(arm,0)),
                    str(frozen['delay']), '3'], env=env, check=True, cwd=directory)
    m, = rows(directory, 'metrics')
    assert int(m['frames'])+int(m['missing']) == 64*56*90*3
    assert int(m['violations']) == int(m['wire_errors']) == 0
    assert int(m['rolling']) <= 200000
    senders=list(rows(directory,'senders'))
    assert len(senders) == 64
    assert sum(int(r['bits']) for r in senders) == int(m['session_bits'])
    last={}
    for x in rows(directory,'decisions'):
        if x['request'] == '0':
            continue
        slot=int(x['slot'])
        center=(block+1)//2
        assert abs(slot-center)<=1
        assert arm!='B1' or slot==center
        now=int(x['tick'])
        who=x['sender']
        if who in last:
            gap=now-last[who]
            assert (block-2)*600000 <= gap <= (block+2)*600000
            if arm=='B1':
                assert gap==block*600000
        last[who]=now
    assert len(last)==64
    with (directory/'events.csv').open() as f:
        count=0
        for data in csv.reader(f):
            if data[0]=='sender':
                continue
            i,j,rev,request,sample,admit,tx,publish,photon,bits=map(int,data)
            assert i//8 != j//8 and rev>0 and bits>0
            assert 0<=request<=admit<=tx<publish<photon
            assert 0<=sample<=admit and photon-publish<=30*9000
            count+=1
        assert count>0
    return m['input_trace']


def check(exe):
    pts=[dict(session_bits=c,p95_m=y) for c,y in ((4,3),(2,7),(6,1))]
    assert interpolate(pts,3,'p95_m')==5
    try:
        interpolate(pts,7,'p95_m')
    except ValueError:
        pass
    else:
        raise AssertionError('extrapolation accepted')
    assert bootstrap([.25]*30)['lo']==.25
    with tempfile.TemporaryDirectory() as tmp:
        root=Path(tmp)
        expected=smoke(exe,root/'B1','B1')
        assert smoke(exe,root/'repeat','B1')==expected
        for f in (root/'B1').iterdir():
            assert filecmp.cmp(f,root/'repeat'/f.name,shallow=False)
        for arm,block in [('C',4),('C',5),('D',6)]:
            assert smoke(exe,root/f'{arm}{block}',arm,block)==expected
    print('Repeatability, event order, phase bounds, paired inputs and inference checks passed')


if __name__=='__main__':
    p=argparse.ArgumentParser()
    p.add_argument('exe',type=Path)
    check(p.parse_args().exe.resolve())
