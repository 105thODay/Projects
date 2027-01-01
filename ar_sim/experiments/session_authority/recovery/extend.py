"""Generate the follow-up variant in this directory from the primary study."""
from pathlib import Path
for f in ['authority_decl.inc','authority_core.inc','authority_output.inc','source.sha256','build.py','run.py']:
    Path(f).write_text((Path('..')/f).read_text())
def patch(name,edits):
    path=Path(name)
    s=path.read_text()
    for a,b in edits:
        assert s.count(a)==1,a
        s=s.replace(a,b)
    path.write_text(s)
patch('authority_decl.inc',[('int tx[3]','int tx[7]'),('   void initTrial();','''   static constexpr int COLLECT=11, REPORT=12, RETRY=13, ACK=14;
   int mode=0;
   std::set<int> reports[3],second;
   SimTime nextCollect=0,tied=0;
   bool contender=false, votedAgain[64]{};
   void initTrial();''')])
patch('authority_core.inc',[
('   scenario=std::atoi(s);', '''   mode=std::atoi(std::getenv("SA_MODE"));
   if(mode<1 || mode>2) throw std::runtime_error("bad recovery mode");
   scenario=std::atoi(s);'''),
('static_cast<int>(yes[c].size())<quorum','(static_cast<int>(yes[c].size())<quorum && !(c==1 && tied && static_cast<int>(second.size())>=quorum))'),
('   if (kind==REQ) {','''   // Only proposer A coordinates. A must first receive the other proposal.
   if(kind==REQ && c==2 && id==proposer[1]) contender=true;
   if(kind==COLLECT && src==proposer[1] && elector(id) && ballot[id]) {
      if(mode==2 && logical(id)==56) return; // suppress just this evidence, not ordinary traffic
      if(id==proposer[1]) receiveAdmin(id,REPORT,ballot[id],id);
      else enqueueAdmin(id,REPORT,ballot[id]);
   } else if(kind==REPORT && id==proposer[1] && elector(src)) {
      if(reports[3-c].count(src)) throw std::runtime_error("contradictory evidence");
      reports[c].insert(src);
      if(!tied && int(reports[1].size())==quorum-1 && int(reports[2].size())==quorum-1) {
         tied=mNow;
         nextCollect=mNow;
      }
   } else if(kind==RETRY && src==proposer[1] && c==1 && elector(id)) {
      // Trusted coordinator, modeled 160 B retry includes voter bitmaps.
      // This assertion is an observer check, not a lookup of the other replicas' votes.
      if(!tied || !ballot[id]) throw std::runtime_error("no complete tie evidence");
      votedAgain[id]=true;
      if(id==proposer[1]) receiveAdmin(id,ACK,1,id);
      else enqueueAdmin(id,ACK,1);
   } else if(kind==ACK && id==proposer[1] && c==1 && elector(src)) {
      if(!tied || !votedAgain[src]) throw std::runtime_error("invalid second vote");
      second.insert(src);
      if(int(second.size())>=quorum) commit(id,1);
   } else if (kind==REQ) {'''),
('   auto& q=waiting[id];\n   while','''   if(id==proposer[1] && !learned[id] && contender && mNow>=nextCollect) {
      const int kind=tied?RETRY:COLLECT;
      nextCollect=mNow+FromUs(250000);
      enqueueAdmin(id,kind,1);
      if(elector(id)) receiveAdmin(id,kind,1,id);
   }
   auto& q=waiting[id];
   while'''),
('const int bits=8*(kind==REQ ? 128 : (kind==VOTE ? 96 : 144));','''const int bytes[]={128,96,144,96,96,160,96};
      const int bits=8*bytes[kind-REQ];'''),
('kind==VOTE ? proposer[c] : -1','kind==VOTE ? proposer[c] : ((kind==REPORT || kind==ACK)?proposer[1]:-1)')])
patch('authority_output.inc',[('   field("case_id",scenario);','''   field("mode",mode); field("reports_A",reports[1].size()); field("reports_B",reports[2].size());
   field("tied",int(tied!=0)); field("tie_after_heal_ms",tied ? ms(tied-heal) : -1.);
   field("acks",second.size()); field("collect_tx",tx[3]); field("report_tx",tx[4]);
   field("retry_tx",tx[5]); field("ack_tx",tx[6]);
   field("case_id",scenario);''')])
patch('run.py',[('seed,case,arm=job','seed,case,arm,mode=job'),('SA_CASE=str(case)','SA_MODE=str(mode),SA_CASE=str(case)'),
("cases[case]+'_'+arms[arm]+'.log'","cases[case]+'_'+arms[arm]+'_'+str(mode)+'.log'"),
("int(d['arm_id']))==job","int(d['arm_id']),int(d['mode']))==job"),
("*1152==int(d['admin_bits'])","*1152+768*sum(int(d[k]) for k in ('collect_tx','report_tx','ack_tx'))+1280*int(d['retry_tx'])==int(d['admin_bits'])"),
('jobs=[(s,c,a) for s in range(5001,5002 if smoke else 5031) for c in range(8) for a in range(4)]',
'jobs=[(s,2,a,m) for s in range(5001,5002 if smoke else 5031) for a in [2,3] for m in [1,2]]'),
('(i+1)%32','(i+1)%4')])

