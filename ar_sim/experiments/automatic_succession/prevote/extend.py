"""Create the exploratory pre-vote variant in the prevote directory."""
from pathlib import Path
for name in ('source.sha256','build.py','run.py','succession_core.inc','succession_decl.inc','succession_output.inc'):
    Path(name).write_bytes((Path('..')/name).read_bytes())
def patch(name, pairs):
    p=Path(name);s=p.read_text()
    for a,b in pairs:
        assert s.count(a)==1,a
        s=s.replace(a,b)
    p.write_text(s)
patch('succession_decl.inc',[
 ('NACK=14;', 'NACK=14, PROBE=15, SUPPORT=16;'),
 ('tx[7]','tx[9]'),
 ('      std::set<int> promises,acks;', '''      std::set<int> promises,acks,support;
      SimTime nextProbe=0,probeAt=-1,deferProbe=0;
      int token=0;''')])
patch('succession_core.inc',[
('   p.floor=t;p.active=p.running=false;p.leader=-1;', '   p.floor=t;p.active=p.running=false;p.leader=-1;p.support.clear();p.probeAt=-1;'),
('      p.leader=src;p.last=mNow;p.hold=0;','      p.leader=src;p.last=mNow;p.hold=0;p.support.clear();p.probeAt=-1;'),
('   if(m.kind==REQ) {','''   // A probe never changes a promised term or dismisses an incumbent.
   if(m.kind==PROBE) {
      if(!p.active && !p.running && mNow>=p.last+timeout) {
         if(src<i) p.deferProbe=mNow+320*MS;  // a reachable earlier candidate is trying
         if(i<nv && t>p.floor) post(i,SUPPORT,src,t,m.val);
      }
      return;
   }
   if(m.kind==SUPPORT) {
      if(!p.active && !p.running && p.probeAt>=0 && mNow-p.probeAt<=240*MS &&
         t==((p.floor/64)+1)*64+i && m.val==p.token && src<nv) p.support.insert(src);
      return;
   }
   if(m.kind==REQ) {'''),
('   if(arm!=1 && !p.active && !p.running && mNow>=p.last+timeout+rankDelay && mNow>=p.hold) {','''   const bool due=!p.active && !p.running && mNow>=p.last+timeout+rankDelay && mNow>=p.hold;
   if(due && mNow>=p.nextProbe && mNow>=p.deferProbe) {
      p.probeAt=mNow;p.nextProbe=mNow+250*MS;p.support.clear();++p.token;
      int t=((p.floor/64)+1)*64+i;
      post(i,PROBE,-1,t,p.token);
      if(i<nv) p.support.insert(i);
   }
   if(due && p.probeAt>=0 && mNow-p.probeAt<=240*MS && int(p.support.size())>=quorum) {
      p.probeAt=-1;p.support.clear();'''),
('if((m.kind==REQ && p.known) ||','if((m.kind==PROBE && (p.probeAt<0 || m.val!=p.token || mNow-p.probeAt>240*MS)) || (m.kind==REQ && p.known) ||'),
('112,96,112,112,128,96,88','112,96,112,112,128,96,88,96,88')])
patch('succession_output.inc',[
 ('"ack","nack"','"ack","nack","probe","support"'),
 ('for(int i=0;i<7;i++)field','for(int i=0;i<9;i++)field')])
patch('run.py',[
 ("    if mode=='pilot':","""    if mode=='followup':
        return [(s,c,3,650) for s in range(6102,6132) for c in (1,2,3,4,5,6,7,8,9,10)
                if s<6112 or c in (1,7)]
    if mode=='pilot':"""),
 ("'ack','nack'),(112,96,112,112,128,96,88)","'ack','nack','probe','support'),(112,96,112,112,128,96,88,96,88)"),
 ("else 'pilot'\n    Path", "else 'followup'\n    if mode!='followup': raise ValueError('use followup')\n    Path")])

