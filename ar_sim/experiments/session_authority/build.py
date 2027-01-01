"""Build a separate copy. Run from the main or recovery experiment directory."""
from pathlib import Path
import sys, hashlib, subprocess, os
if len(sys.argv) != 2:
    raise SystemExit('usage: python3 build.py PATH_TO_AR_SIM')
src=Path(sys.argv[1]).resolve()
out=Path('build').resolve()
if out == src or out in src.parents or Path('build').is_symlink():
    raise ValueError('use a dedicated build directory separate from the reference source')
out.mkdir(exist_ok=True)
for line in Path('source.sha256').read_text().splitlines():
    check,base=line.split()
    data=(src/base).read_bytes().replace(b'\r\n',b'\n')
    if hashlib.sha256(data).hexdigest()!=check:
        raise ValueError('snapshot mismatch for '+base)
    (out/base).write_bytes(data)
def replace(s,key,new):
    if s.count(key)!=1: raise RuntimeError(key)
    return s.replace(key,new)
hpp=out/'simulation.hpp'
decl=Path('authority_decl.inc').read_text()
hpp.write_text(replace(hpp.read_text(),'   void Finish();','   void Finish();\n'+decl))
cpp=out/'simulation.cpp'
s='#include <cstdlib>\n#include <iostream>\n#include <iomanip>\n'+cpp.read_text()
s=replace(s,'void Simulation::Run()\n{','void Simulation::Run()\n{\n   initTrial();')
s=replace(s,'   mNow = mEnd;\n   Finish();','   mNow = mEnd;\n   Finish();\n   if (scenario>=0) reportTrial();')
key='   // Relayed control, state and repair, in class order, after this node\'s own urgent copies.'
s=replace(s,key,'   if (scenario>=0 && arm>0) emitPending(aNode);\n\n'+key)
s=replace(s,'      const double  draw  = Unit(mRngWifi);',
            '      const double  draw  = (scenario>=0 ? pairedDraw(aFrame) : Unit(mRngWifi));')
key='   aFrame.mTxStart = mNow;'
s=replace(s,key,key+'\n   if (aFrame.mOp>=REQ) accountAdmin(aFrame);')
key='bool Simulation::LinkUp(int aFrom, int aTo, SimTime aTime, const char*& aReason) const\n{'
s=replace(s,key,key+'''
   if (scenario>=0 && scenario!=0 && scenario!=6 && aTime>=cut &&
       aTime<heal && sideA(aFrom)!=sideA(aTo)) {
      aReason="partition";
      return false;
   }''')
key='void Simulation::OnPublish(Node& aNode, const Frame& aFrame)\n{'
s=replace(s,key,key+'''
   if (aFrame.mOp>=REQ) {
      receiveAdmin(aNode.mId,aFrame.mOp,aFrame.mClaimedOwner,aFrame.mSender);
      return;
   }''')
cpp.write_text(s+'\n'+Path('authority_core.inc').read_text()+'\n'+Path('authority_output.inc').read_text())
env={k:v for k,v in os.environ.items() if not k.startswith('SA_')}
subprocess.run(['bash','build.sh'],cwd=out,env=env,check=True)
for case in ['analytic','codec']:
    r=subprocess.run(['./ar_sim',case],cwd=out,env=env,check=True,capture_output=True,text=True)
    Path(case+'.log').write_text(r.stdout)
    print(r.stdout.splitlines()[-1])
