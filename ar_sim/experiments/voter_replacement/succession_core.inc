// Rotate identities and spread the first eight eligible peers over eight cells.
int Simulation::physical(int l) const {return 8*((l%8+rotation)%8)+(l/8+offset)%8;}
int Simulation::logical(int p) const {return 8*((p%8+8-offset)%8)+(p/8+8-rotation)%8;}
bool Simulation::sideA(int i) const {
   if(scenario==4 || scenario==10) return i!=0 && i!=3 && i!=4;
   return true;
}
bool Simulation::isCut(int from,int to,SimTime t) const {
   return t>=cut && t<(scenario==10?cut+390*MS:heal) && sideA(logical(from))!=sideA(logical(to));
}
bool Simulation::adminLoss(const Frame& f,int dst) {
   const auto t=f.mTxStart;
   // Restrict the earlier hidden decision to 0, 3 and 4 until the fault.
   if(((scenario==5 || scenario==6) && t<cut && f.mOp==ACCEPT &&
      (logical(dst)==1 || logical(dst)==2)) ||
      (scenario==14 && t<cut && f.mOp==ACCEPT && (logical(dst)==1 || logical(dst)==2))) {++lostAdmin;return true;}
   // In the interruption test block transmission of the snapshot until driver failure.
   if((scenario==7 || scenario==14 || scenario==15) && f.mOp==INSTALL && t<2500*MS) {++lostAdmin;return true;}
   if(scenario==15 && f.mOp==HANDOFF) {++lostAdmin;return true;}
   if(scenario==9 && t>=cut) {
      // Isolated per-link administration loss stress. Live layer keeps the reference channel.
      uint64_t x=static_cast<uint64_t>(mConfig.mSeed)*0xd1342543de82ef95ULL+
          static_cast<uint64_t>(t)*0x9e3779b97f4a7c15ULL+static_cast<uint64_t>(dst+64*f.mSender);
      x=(x^(x>>30))*0xbf58476d1ce4e5b9ULL;
      x=(x^(x>>27))*0x94d049bb133111ebULL;
      if ((x^(x>>31))%100<5) {++lostAdmin;return true;}
   }
   return false;
}
void Simulation::observe(const char* event,int i,int term,int v) {
   if(trace) std::cout<<"EVENT "<<ToMs(mNow)<<" "<<event<<" "<<i<<" "<<term<<" "<<v<<"\n";
}
void Simulation::initTrial() {
   const char *s=std::getenv("LS_CASE"),*a=std::getenv("LS_ARM");
   if(!s || !a) return;
   scenario=std::atoi(s);arm=std::atoi(a);
   if(mNodes.size()!=64 || mConfig.mCells!=8 || arm<1 || arm>4 || scenario<0 || scenario>15)
      throw std::runtime_error("invalid configuration");
   if(const char* t=std::getenv("LS_TIMEOUT")) timeout=MS*std::atoi(t);
   trace=std::getenv("LS_TRACE")!=nullptr;
   int k=int(mConfig.mSeed)-7200;
   if(k<0 || timeout<250*MS) throw std::runtime_error("invalid seed or timeout");
   rotation=k%8;offset=(3*k+k/8)%8;
   for(int i=0;i<64;++i) if(logical(physical(i))!=i) throw std::runtime_error("permutation");
   nv=5;quorum=3;
   peers[0].active=true;peers[0].term=64;
   for(int i=0;i<5;++i) peers[i].nextPing=i*30*MS;
   if(const char* b=std::getenv("LS_GUARD")) detect=MS*std::atoi(b);
   if(detect<300*MS)throw std::runtime_error("suspicion interval too short");
   if(scenario==1 || scenario==8 || scenario==9)third=3000*MS;
   if(scenario==11)third=2210*MS;
   if(scenario==7 || scenario==14 || scenario==15)third=2500*MS;
   if(scenario==13)third=3000*MS;
   ask[1]=(third>0?third:3000*MS)+(120+(k*23)%60)*MS;
   if(scenario==4) ask[2]=ask[1];
   if(scenario==5 || scenario==6)ask[1]-=1200*MS;
   if(scenario==5 || scenario==6 || scenario==14) ask[2]=1050*MS;
   if(scenario==8 || scenario==12 || scenario==13)for(int i:{11,12})peers[i].up=false;
}
void Simulation::stopService(int i) {
   auto& p=peers[i];
   p.up=p.active=p.running=false;p.queue.clear();
   observe("stop",i,p.floor,p.known);
}
void Simulation::checkFault() {
   if(!startFault && mNow>=cut) {
      startFault=true;
      hadGrantAtFault=firstVal;
      for(auto& p:peers) learnedAtFault+=p.up && p.known;
      if(scenario!=0 && scenario!=4 && scenario!=10) {
         stopService(3);
         if(scenario!=6)stopService(4);
         if(scenario==3 || scenario==5 || scenario==6)stopService(0);
      }
   }
   if(third>0 && !later && mNow>=third) {
      later=true;
      stopService((scenario==7 || scenario==14 || scenario==15)?1:0);
   }
   if(!joined && ((scenario==8 && mNow>=3500*MS) || (scenario==13 && mNow>=2500*MS))) {
      joined=true;
      for(int i:{11,12}) {
         peers[i].up=true;peers[i].last=mNow;peers[i].leader=-1;
         observe("join",i,0,0);
      }
   }
   if(!endFault && mNow>=heal) {
      endFault=true;beforeHealVal=firstVal;
      for(const auto& p:peers) {
         learnedBefore+=p.up && p.known;
         leadersAtHeal+=p.up && p.active;
      }
   }
}

// One durable slot. Monitor chosen values independently of notification delivery.
// Observers never drive the protocol.
void Simulation::record(int i,int t,int v,bool grant) {
   if(!grant) {
      if(!votes[t].insert(i).second) return;
      if(int(votes[t].size())!=quorum) return;
   }
   if(!chosenVal){chosenVal=v;firstChosen=mNow;}
   if(chosenVal!=v) conflict=1;
   if(t>=fresh) newChosen=v; else oldChosen=v;
   if(grant) {
      if(!firstVal){firstGrant=mNow;firstVal=v;firstWriter=i;}
      if(v!=firstVal) lateGrantConflict=1;
      if(t>=fresh && newGrant<0) {newGrant=mNow;firstNewVal=v;}
      if(i==0) originalGranted=1;
      if(i!=0 && nextGrant<0) nextGrant=mNow;
      if(i!=0 && hadGrantAtFault==v) recovered=1;
   }
   observe(grant?"grant":"chosen",i,t,v);
}
void Simulation::learn(int i,int v) {
   auto& p=peers[i];
   if(p.known && p.known!=v) {conflict=1;return;}
   if(!p.known) {p.known=v;p.learnAt=mNow;}
}
void Simulation::post(int i,int kind,int dst,int t,int val,int prior,int mask) {
   Msg m{kind,i,dst,t,val,prior,mask?mask:peers[i].roster};
   if(dst==i) {receiveAdmin(i,m);return;}
   auto& q=peers[i].queue;
   for(auto& waiting:q) if(waiting.kind==kind && waiting.to==dst) {waiting=m;return;}
   q.push_back(m);
}
void Simulation::stepDown(int i,int t) {
   auto& p=peers[i];
   if(p.active || p.running) {
      observe("stepdown",i,t,p.known);
      ++preemptions;
      if(!i) oldSteppedDown=1;
   }
   p.floor=t;p.active=p.running=false;p.leader=-1;p.support.clear();p.probeAt=-1;
   p.hold=mNow+timeout;p.last=mNow;
}
void Simulation::stepUp(int i) {
   auto& p=peers[i];
   if(int(p.promises.size())<quorum)throw std::runtime_error("elected without quorum");
   p.running=false;p.active=true;p.leader=i;p.leaderSince=mNow;
   p.offer=p.carry;p.acks.clear();p.nextBeat=p.nextAccept=mNow;
   if(firstElection<0){firstElection=mNow;firstReplacement=i;}
   ++elections;
   observe("elected",i,p.term,p.offer);
   for(int j=0;j<64;++j) if(j!=i && peers[j].active && peers[j].up) overlap=1;
}
void Simulation::receiveAdmin(int i,Msg m) {
   auto& p=peers[i];
   if(!p.up) return;
   const int t=m.term,src=m.from;
   if(adminConfig(i,m)) return;
   if(m.kind!=REQ && m.mask!=p.roster){++oldRejects;return;}
   const bool eligible=member(p.roster,i) && !(p.roster==original && p.locked);
   // A probe never changes a promised term or dismisses an incumbent.
   if(m.kind==PROBE) {
      if(!p.active && !p.running && mNow>=p.last+timeout) {
         if(src<i) p.deferProbe=mNow+320*MS;  // a reachable earlier candidate is trying
         if(eligible && t>p.floor) post(i,SUPPORT,src,t,m.val);
      }
      return;
   }
   if(m.kind==SUPPORT) {
      if(!p.active && !p.running && p.probeAt>=0 && mNow-p.probeAt<=240*MS &&
         t==((p.floor/64)+1)*64+i && m.val==p.token && member(p.roster,src)) p.support.insert(src);
      return;
   }
   if(m.kind==REQ) {
      if(!p.request) p.request=m.val;
      return;
   }
   if(m.kind==HB) {
      if(t<p.floor) {++stale;return;}
      if(t>p.floor)stepDown(i,t);
      p.leader=src;p.last=mNow;p.hold=0;p.support.clear();p.probeAt=-1;
      if(m.val) learn(i,m.val);
      return;
   }
   if(m.kind==PREP || m.kind==ACCEPT) {
      if(!eligible) return;
      if(t<p.floor) {post(i,NACK,src,p.floor);++stale;return;}
      if(t>p.floor) stepDown(i,t);
      if(m.kind==PREP) {
         post(i,PROMISE,src,t,p.value,p.accepted);
      } else {
         if(p.accepted==t && p.value!=m.val)throw std::runtime_error("two values in term");
         p.accepted=t;p.value=m.val;
         record(i,t,m.val,false);
         post(i,ACK,src,t,m.val);
      }
      return;
   }
   if(m.kind==NACK) {
      if(t>p.floor) stepDown(i,t);
      return;
   }
   if(t!=p.term || t!=p.floor || !member(p.roster,src)) return;
   if(m.kind==PROMISE && p.running) {
      p.promises.insert(src);
      if(m.prior>p.highest) {p.highest=m.prior;p.carry=m.val;}
      if(int(p.promises.size())>=quorum) stepUp(i);
   } else if(m.kind==ACK && p.active && !p.known && p.offer==m.val) {
      p.acks.insert(src);
      if(int(p.acks.size())>=quorum) {
         record(i,t,m.val,true);learn(i,m.val);p.nextBeat=mNow;
      }
   }
}
void Simulation::emitPending(Node& node) {
   const int i=logical(node.mId);
   auto& p=peers[i];
   if(!p.up)return;
   configure(i);
   if(member(original,i) && p.roster==original && mNow>=p.nextPing) {
      p.nextPing=mNow+200*MS;
      post(i,PING,-1,0);
      p.lastSeen[i]=mNow;
   }
   const bool eligible=member(p.roster,i) && !(p.roster==original && p.locked);
   const int req=i==17?1:(i==0?2:0);
   if(req && ask[req] && mNow>=ask[req] && !p.known && mNow>=p.nextReq) {
      p.nextReq=mNow+250*MS;
      if(!((scenario==5 || scenario==6 || scenario==14) && req==2)) post(i,REQ,-1,0,req);
      if(!p.request)p.request=req;
   }
   // A timeout starts a campaign. A new term is unique to its initiator.
   const SimTime rankDelay=(i==0?63:i-1)*120*MS;
   const bool due=!p.active && !p.running && mNow>=p.last+timeout+rankDelay && mNow>=p.hold;
   if(due && mNow>=p.nextProbe && mNow>=p.deferProbe) {
      p.probeAt=mNow;p.nextProbe=mNow+250*MS;p.support.clear();++p.token;
      int t=((p.floor/64)+1)*64+i;
      post(i,PROBE,-1,t,p.token);
      if(eligible) p.support.insert(i);
   }
   if(due && p.probeAt>=0 && mNow-p.probeAt<=240*MS && int(p.support.size())>=quorum) {
      p.probeAt=-1;p.support.clear();
      p.running=true;p.term=((p.floor/64)+1)*64+i;p.floor=p.term;p.leader=-1;
      p.nextPrepare=p.start=mNow;p.promises.clear();p.highest=p.carry=0;
      ++attempts;
      if(firstStart<0)firstStart=mNow;
      observe("campaign",i,p.term,0);
   }
   if(p.running && mNow>=p.nextPrepare) {
      p.nextPrepare=mNow+250*MS;
      post(i,PREP,-1,p.term);
      if(eligible)post(i,PREP,i,p.term);
   }
   if(p.active) {
      if(!p.known && (p.offer || p.request)) {
         if(!p.offer)p.offer=p.request;
         if(mNow>=p.nextAccept) {
            if(proposed.count(p.term) && proposed[p.term]!=p.offer)throw std::runtime_error("term mutation");
            proposed[p.term]=p.offer;
            p.nextAccept=mNow+250*MS;
            post(i,ACCEPT,-1,p.term,p.offer);
            if(eligible)post(i,ACCEPT,i,p.term,p.offer);
         }
      }
      if(mNow>=p.nextBeat) {
         // The hidden-decision test stops dissemination between local grant and crash.
         const int announce=((scenario==5 || scenario==6 || scenario==14) && i==0 && (mNow<cut || scenario==14))?0:p.known;
         p.nextBeat=mNow+200*MS;
         post(i,HB,-1,p.term,announce);
      }
   }
   auto& q=p.queue;
   while(!q.empty()) {
      auto m=q.front();
      if((m.kind<PING && m.kind!=REQ && m.mask!=p.roster) || (m.kind==PROBE && (p.probeAt<0 || m.val!=p.token || mNow-p.probeAt>240*MS)) || (m.kind==REQ && p.known) ||
         ((m.kind==HB || m.kind==ACCEPT) && (!p.active || m.term!=p.term)) ||
         (m.kind==ACCEPT && p.known) ||
         (m.kind==PREP && (!p.running || m.term!=p.term))) {q.pop_front();continue;}
      const int bytes[]={112,96,112,112,128,96,88,96,88,80,112,96,112,112,128,96,128,144};
      const int bits=8*bytes[m.kind-REQ];
      if(!Admit(node,FrameClass::cCONTROL,bits)) {++waits;break;}
      q.pop_front();
      auto f=NewFrame(node,FrameClass::cCONTROL,m.kind,m.to<0?-1:physical(m.to),bits);
      f.voterMask=m.mask;f.mWide=true;f.mClaimedOwner=m.val;f.mRevision=++seq;
      f.mSummaryWide=m.term;f.mSummaryComplete=m.prior;
      Encode(node,f);
   }
}
Simulation::Msg Simulation::unpack(const Frame& f) const {
   return {f.mOp,logical(f.mSender),f.mFinalRecipient<0?-1:logical(f.mFinalRecipient),
           int(f.mSummaryWide),f.mClaimedOwner,int(f.mSummaryComplete),f.voterMask};
}
void Simulation::accountAdmin(const Frame& f) {
   const int i=f.mSender;
   auto& q=ledger[i];
   while(!q.empty() && q.front().first<=mNow-TimeUnit::cPER_S) {
      recent[i]-=q.front().second;q.pop_front();
   }
   q.emplace_back(mNow,f.mBits);recent[i]+=f.mBits;
   peakAdmin=std::max(peakAdmin,recent[i]);
   ++tx[f.mOp-REQ];totalBits+=f.mBits;
}
// A time-indexed latency draw prevents extra control traffic from consuming the
// next random number that would otherwise belong to a different participant.
// Standard SplitMix64 finalizer used only to index the simulated uniform delays.
double Simulation::pairedDraw(const Frame& f) const {
   uint64_t z=static_cast<uint64_t>(mConfig.mSeed)*0x9e3779b97f4a7c15ULL
      ^ (static_cast<uint64_t>(f.mSender)<<51) ^ (static_cast<uint64_t>(f.mOp)<<43)
      ^ static_cast<uint64_t>(mNow) ^ (static_cast<uint64_t>(f.mSession)<<42);
   z=(z^(z>>30))*0xbf58476d1ce4e5b9ULL;
   z=(z^(z>>27))*0x94d049bb133111ebULL;
   z=z^(z>>31);
   return static_cast<double>(z>>11) * (1.0/9007199254740992.0);
}

// A single trusted proposer makes one immutable roster proposal. It is NOT
// granted power to choose a marker or bypass an absent outgoing majority.
bool Simulation::covered(const Peer& p,const std::set<int>& a) const {
   if(int(a.size())<quorum)return false;
   for(int j=8;j<13;++j)if(member(p.candidate,j) && !a.count(j))return false;
   return true;
}
void Simulation::installRoster(int i,int mask,int v) {
   auto& p=peers[i];
   if(p.roster!=original) {
      if(p.roster!=mask)throw std::runtime_error("two new rosters");
      return;
   }
   if(p.pending && (p.pending!=mask || p.saved!=v))throw std::runtime_error("snapshot mutation");
   // The activation bulletin includes the immutable seed for voters that missed INSTALL.
   p.roster=mask;
   p.floor=fresh;p.term=0;p.accepted=v?fresh:0;p.value=v;
   p.offer=p.carry=p.highest=0;
   p.active=p.running=false;p.leader=-1;p.last=mNow;p.hold=0;
   p.nextProbe=p.deferProbe=0;p.probeAt=-1;
   p.support.clear();p.promises.clear();p.acks.clear();
   if(i==1 || i==0 || member(mask,i))observe("activate",i,mask,v);
}
bool Simulation::adminConfig(int i,const Msg& m) {
   auto& p=peers[i];
   const int src=m.from;
   if(m.kind==PING) {
      if(member(original,src))p.lastSeen[src]=mNow;
      return true;
   }
   if(m.kind<INVITE)return false;
   if(m.mask==original)throw std::runtime_error("empty replacement");
   // Staging and activation are idempotent. Only the original proposer
   // issues a handoff. It carries the fixed mask, seed and old voter IDs.
   if(m.kind==HANDOFF && arm==4 && i==2 && src==1 && p.roster==original && p.phase==0) {
      if((m.prior & ~original)!=0)throw std::runtime_error("unknown seal");
      for(int j=0;j<5;++j)if(member(m.prior,j))p.closed.insert(j);
      if(p.closed.size()<3)throw std::runtime_error("incomplete handoff");
      p.candidate=m.mask;p.phase=5;p.seedValue=m.val;
      checkpoint=mNow;observe("checkpoint",i,m.mask,m.val);
   }
   if(src==1 || (arm==4 && src==2 && (m.kind==INSTALL || m.kind==ACTIVATE))) {
      if(m.kind==INVITE && member(m.mask,i))post(i,READY,1,0,0,0,m.mask);
      if(m.kind==SEAL && member(original,i) && p.roster==original &&
         (!p.locked || p.locked==m.mask)) {
         // Refuse ALL new old-roster proposals, including higher ballots and local calls.
         p.locked=m.mask;
         post(i,SEALED,1,0,p.value,p.accepted,m.mask);
      }
      if(m.kind==INSTALL && member(m.mask,i) && p.roster==original) {
         if(p.pending && (p.pending!=m.mask || p.saved!=m.val))
            throw std::runtime_error("staged twice with different history");
         p.pending=m.mask;p.saved=m.val;
         post(i,STORED,src,0,m.val,0,m.mask);
      }
      if(m.kind==ACTIVATE)installRoster(i,m.mask,m.val);
   }
   if((i==1 || (arm==4 && i==2)) && p.candidate==m.mask) {
      if(m.kind==READY && p.phase==1 && member(m.mask,src)) p.ready.insert(src);
      if(m.kind==SEALED && p.phase==2 && member(original,src)) {
         p.closed.insert(src);
         if(m.prior>p.carryBallot){p.carryBallot=m.prior;p.seedValue=m.val;}
      }
      if(m.kind==STORED && p.phase==3 && member(m.mask,src) && m.val==p.seedValue)
         p.stored.insert(src);
   }
   return true;
}
void Simulation::configure(int i) {
   if(arm==1 || (i!=1 && !(arm==4 && i==2))) return;
   auto& p=peers[i];
   if(i==2) {
      if(!p.phase || (p.roster!=original && p.phase!=4))return;
      if(p.phase==5) {
         if(mNow<p.lastSeen[1]+timeout)return;
         p.phase=3;p.retryAt=0;resume=mNow;
         observe("resume",i,p.candidate,p.seedValue);
      }
   }
   if(!p.phase) {
      int mask=original;
      // Give all five heartbeat streams time to settle. Batch the first suspicions.
      if(mNow<1000*MS)return;
      SimTime oldest=mNow;
      for(int j=0;j<5;++j)if(j!=i)oldest=std::min(oldest,p.lastSeen[j]);
      if(mNow<oldest+detect+200*MS)return;
      for(int j=0;j<5;++j)if(j!=i && mNow>=p.lastSeen[j]+detect)
         mask=(mask & ~(1<<j)) | (1<<(8+j));
      if(mask==original)return;
      p.candidate=mask;p.phase=1;began=mNow;
      observe("invite",i,mask,0);
   }
   if(p.phase==1 && covered(p,p.ready)) {
      readyAt=mNow;p.phase=arm==2?4:2;p.retryAt=0;
      observe("ready",i,p.candidate,int(p.ready.size()));
   }
   if(p.phase==2 && int(p.closed.size())>=quorum) {
      sealedAt=mNow;p.phase=3;p.retryAt=0;
      observe("sealed",i,p.candidate,p.seedValue);
   }
   if(p.phase==3 && covered(p,p.stored)) {
      storeAt=mNow;p.phase=4;p.retryAt=0;
      observe("stored",i,p.candidate,p.seedValue);
   }
   if(mNow<p.retryAt)return;
   p.retryAt=mNow+200*MS;
   int op=p.phase==1?INVITE:(p.phase==2?SEAL:(p.phase==3?INSTALL:ACTIVATE));
   if(op==ACTIVATE && activeAt<0) {
      if(arm>=3 && (p.closed.size()<3 || !covered(p,p.stored)))
         throw std::runtime_error("premature activation");
      activator=i;activeAt=mNow;observe("announce",i,p.candidate,p.seedValue);
   }
   if(arm==4 && i==1 && op==INSTALL) {
      int signers=0;
      for(auto j:p.closed)signers|=1<<j;
      post(i,HANDOFF,2,0,p.seedValue,signers,p.candidate);
   }
   post(i,op,-1,0,p.seedValue,0,p.candidate);
   post(i,op,i,0,p.seedValue,0,p.candidate);
}

