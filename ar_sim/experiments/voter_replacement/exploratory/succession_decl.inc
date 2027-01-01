   // One round of dynamic authority model. All identities here are logical session IDs.
   static constexpr int REQ=8, HB=9, PREP=10, PROMISE=11, ACCEPT=12, ACK=13, NACK=14, PROBE=15, SUPPORT=16,
      PING=17, INVITE=18, READY=19, SEAL=20, SEALED=21, INSTALL=22, STORED=23, ACTIVATE=24;
   static constexpr int original=31, fresh=8192;
   static constexpr SimTime MS=9000, cut=1500*MS, heal=4000*MS;
   struct Msg {int kind,from,to,term,val,prior,mask;};
   struct Peer {
      int floor=64,accepted=0,value=0,known=0,term=0,leader=0,offer=0,highest=0,carry=0,request=0;
      bool up=true, running=false, active=false;
      SimTime last=0,hold=0,start=0,nextPrepare=0,nextAccept=0,nextBeat=0,nextReq=0,learnAt=-1,leaderSince=0;
      std::set<int> promises,acks,support;
      SimTime nextProbe=0,probeAt=-1,deferProbe=0;
      int token=0, roster=original, locked=0, pending=0, saved=0;
      SimTime lastSeen[5]{}, nextPing=0;
      // Peer 1 proposes one transition. Only its local state drives the change.
      int candidate=0, phase=0, carryBallot=0, seedValue=0;
      SimTime retryAt=0;
      std::set<int> ready,closed,stored;
      std::deque<Msg> queue;
   } peers[64];
   int scenario=-1,arm=0,quorum=0,nv=0,rotation=0,offset=0,seq=0;
   SimTime timeout=650*MS, ask[3]{}, firstElection=-1, firstStart=-1, firstGrant=-1, nextGrant=-1, firstChosen=-1;
   int attempts=0,elections=0,firstWriter=-1,firstReplacement=-1,overlap=0,preemptions=0;
   int totalBits=0,waits=0,tx[17]{},lostAdmin=0,peakAdmin=0,recent[64]{};
   int firstVal=0,chosenVal=0,conflict=0,stale=0,originalGranted=0,recovered=0;
   int learnedBefore=0,learnedAtFault=0,leadersAtHeal=0,hadGrantAtFault=0,oldSteppedDown=0;
   bool startFault=false,endFault=false,trace=false;
   std::map<int,std::set<int>> votes;
   std::map<int,int> proposed;
   std::deque<std::pair<SimTime,int>> ledger[64];
   static bool member(int mask,int i) {return i>=0 && i<13 && (mask&(1<<i));}
   bool covered(const Peer&,const std::set<int>&) const;
   void configure(int);
   void installRoster(int,int,int);
   void stopService(int);
   bool adminConfig(int,const Msg&);
   bool later=false, joined=false;
   int oldRejects=0, lateGrantConflict=0, newChosen=0, oldChosen=0, firstNewVal=0, beforeHealVal=0;
   SimTime began=-1,readyAt=-1,sealedAt=-1,storeAt=-1,activeAt=-1,newGrant=-1,allAt=-1;
   SimTime third=-1,detect=650*MS;
   int physical(int) const;
   int logical(int) const;
   bool sideA(int) const;
   bool isCut(int,int,SimTime) const;
   bool adminLoss(const Frame&,int);
   void initTrial();
   void checkFault();
   void observe(const char*,int,int,int);
   void post(int,int,int,int,int=0,int=0,int=0);
   void learn(int,int);
   void record(int,int,int,bool);
   void stepUp(int);
   void stepDown(int,int);
   void receiveAdmin(int,Msg);
   void emitPending(Node&);
   Msg unpack(const Frame&) const;
   double pairedDraw(const Frame&) const;
   void accountAdmin(const Frame&);
   void reportTrial();
