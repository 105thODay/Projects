// Rotate identities and spread the first eight eligible peers over eight cells.
int Simulation::physical(int l) const {return 8*((l%8+rotation)%8)+(l/8+offset)%8;}
int Simulation::logical(int p) const {return 8*((p%8+8-offset)%8)+(p/8+8-rotation)%8;}
bool Simulation::sideA(int i) const {
   if (scenario==2) return i!=0;
   if (scenario==3) return i%2==1;
   if (scenario==4) return i==1 || i==3 || i==5 || (i>=8 && i<38); // 33 peers, 2/5 and 3/8
   if (scenario==5) return i==1 || i==2 || i==3 || i==5 || i==7 || (i>=8 && i<34); // 31, 3/5 and 5/8
   return true;
}
bool Simulation::isCut(int from,int to,SimTime t) const {
   return t>=cut && t<heal && sideA(logical(from))!=sideA(logical(to));
}
bool Simulation::adminLoss(const Frame& f,int dst) {
   const auto t=f.mTxStart;
   if(scenario==7 && f.mOp==HB && t>=cut && t<cut+390*MS) {++lostAdmin;return true;}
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
   if(mNodes.size()!=64 || mConfig.mCells!=8 || arm<1 || arm>6 || scenario<0 || scenario>10)
      throw std::runtime_error("invalid configuration");
   if(const char* t=std::getenv("LS_TIMEOUT")) timeout=MS*std::atoi(t);
   trace=std::getenv("LS_TRACE")!=nullptr;
   int k=int(mConfig.mSeed)-6101;
   if(k<0 || timeout<250*MS) throw std::runtime_error("invalid seed or timeout");
   rotation=k%8;offset=(3*k+k/8)%8;
   for(int i=0;i<64;++i) if(logical(physical(i))!=i) throw std::runtime_error("permutation");
   nv=arm==3?5:(arm==4?8:(arm==5?64:(arm==6?5:0)));quorum=nv?nv/2+1:0;
   peers[0].active=true;peers[0].term=64;
   ask[1]=cut+(120+(k*23)%60)*MS;
   if(scenario>=2 && scenario<=5) ask[2]=ask[1];
   if(scenario==6) ask[2]=1050*MS; // previous grant is hidden from learners until failure
}
void Simulation::checkFault() {
   if(!startFault && mNow>=cut) {
      startFault=true;
      hadGrantAtFault=firstVal;
      for(auto& p:peers) learnedAtFault+=p.known!=0;
      if(scenario==1 || scenario==6 || scenario==8 || scenario==9 || scenario==10) {
         for(int i=0;i<=(scenario==8?1:0);++i) {
            auto& p=peers[i];
            p.up=p.active=p.running=false; p.queue.clear();
            observe("stop",i,p.floor,p.known);
         }
      }
   }
   if(!endFault && mNow>=heal) {
      endFault=true;
      for(const auto& p:peers) {
         learnedBefore+=p.up && p.known;
         leadersAtHeal+=p.up && p.active;
      }
      if(scenario==10) {
         auto& p=peers[0];
         Peer restart;
         restart.floor=p.floor;restart.accepted=p.accepted;restart.value=p.value;
         restart.last=mNow;restart.leader=-1;
         p=restart;
         if(arm==1) {p.active=true;p.leader=0;p.term=64;}
         observe("restart",0,p.floor,p.value);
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
   if(grant) {
      if(!firstVal){firstGrant=mNow;firstVal=v;firstWriter=i;}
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
void Simulation::post(int i,int kind,int dst,int t,int val,int prior) {
   Msg m{kind,i,dst,t,val,prior};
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
   p.floor=t;p.active=p.running=false;p.leader=-1;
   p.hold=mNow+timeout;p.last=mNow;
}
void Simulation::stepUp(int i) {
   auto& p=peers[i];
   if(nv && int(p.promises.size())<quorum)throw std::runtime_error("elected without quorum");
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
   if(m.kind==REQ) {
      if(!p.request) p.request=m.val;
      return;
   }
   if(m.kind==HB) {
      if(t<p.floor) {++stale;return;}
      if(t>p.floor)stepDown(i,t);
      p.leader=src;p.last=mNow;p.hold=0;
      if(m.val) learn(i,m.val);
      return;
   }
   if(m.kind==PREP || m.kind==ACCEPT) {
      if(i>=nv) return;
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
   if(t!=p.term || t!=p.floor || src>=nv) return;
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
   const int req=i==9?1:(i==0?2:0);
   if(req && ask[req] && mNow>=ask[req] && !p.known && mNow>=p.nextReq) {
      p.nextReq=mNow+250*MS;
      if(!(scenario==6 && req==2)) post(i,REQ,-1,0,req);
      if(!p.request)p.request=req;
   }
   // A timeout starts a campaign. A new term is unique to its initiator.
   const SimTime rankDelay=(i==0?63:i-1)*120*MS;
   if(arm!=1 && !p.active && !p.running && mNow>=p.last+timeout+rankDelay && mNow>=p.hold) {
      p.running=true;p.term=((p.floor/64)+1)*64+i;p.floor=p.term;p.leader=-1;
      p.nextPrepare=p.start=mNow;p.promises.clear();p.highest=p.carry=0;
      ++attempts;
      if(firstStart<0)firstStart=mNow;
      observe("campaign",i,p.term,0);
      if(!nv)stepUp(i);
   }
   if(p.running && mNow>=p.nextPrepare) {
      p.nextPrepare=mNow+250*MS;
      post(i,PREP,-1,p.term);
      if(i<nv)post(i,PREP,i,p.term);
   }
   if(p.active) {
      if(!p.known && (p.offer || p.request)) {
         if(!p.offer)p.offer=p.request;
         if(!nv || arm==6) {
            record(i,p.term,p.offer,true);learn(i,p.offer);p.nextBeat=mNow;
         } else if(mNow>=p.nextAccept) {
            if(proposed.count(p.term) && proposed[p.term]!=p.offer)throw std::runtime_error("term mutation");
            proposed[p.term]=p.offer;
            p.nextAccept=mNow+250*MS;
            post(i,ACCEPT,-1,p.term,p.offer);
            if(i<nv)post(i,ACCEPT,i,p.term,p.offer);
         }
      }
      if(mNow>=p.nextBeat) {
         // The hidden-decision test stops dissemination between local grant and crash.
         const int announce=(scenario==6 && i==0 && mNow<cut)?0:p.known;
         p.nextBeat=mNow+200*MS;
         post(i,HB,-1,p.term,announce);
      }
   }
   auto& q=p.queue;
   while(!q.empty()) {
      auto m=q.front();
      if((m.kind==REQ && p.known) ||
         ((m.kind==HB || m.kind==ACCEPT) && (!p.active || m.term!=p.term)) ||
         (m.kind==ACCEPT && p.known) ||
         (m.kind==PREP && (!p.running || m.term!=p.term))) {q.pop_front();continue;}
      const int bytes[]={112,96,112,112,128,96,88};
      const int bits=8*bytes[m.kind-REQ];
      if(!Admit(node,FrameClass::cCONTROL,bits)) {++waits;break;}
      q.pop_front();
      auto f=NewFrame(node,FrameClass::cCONTROL,m.kind,m.to<0?-1:physical(m.to),bits);
      f.mWide=true;f.mClaimedOwner=m.val;f.mRevision=++seq;
      f.mSummaryWide=m.term;f.mSummaryComplete=m.prior;
      Encode(node,f);
   }
}
Simulation::Msg Simulation::unpack(const Frame& f) const {
   return {f.mOp,logical(f.mSender),f.mFinalRecipient<0?-1:logical(f.mFinalRecipient),
           int(f.mSummaryWide),f.mClaimedOwner,int(f.mSummaryComplete)};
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
