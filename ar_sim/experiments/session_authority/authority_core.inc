// Integrated into a scratch build of the Rev. 9 discrete event simulator.
// A voter remembers its first choice for this slot across disconnection.
// No election timeout or decay may convert an existing vote to another one.
int Simulation::physical(int l) const { return 8*((l/8+rotation)%8) + (l%8+shift)%8; }
int Simulation::logical(int i) const { return 8*((i/8+8-rotation)%8) + (i%8+8-shift)%8; }

bool Simulation::sideA(int id) const {
   const int p = logical(id);
   if (scenario==1) return p!=56;                        // everyone except the designated writer
   if (scenario==3) return p<40;                         // five entire cells
   if (scenario==4 || scenario==5)
      return p<30 || p==32;                             // 31, including 0,8,16,24,32
   return p<32;                                          // four entire cells, or labels only
}
bool Simulation::elector(int id) const {
   return arm==1 ? id==writer : (arm==2 ? logical(id)%8==0 : arm==3);
}
void Simulation::initTrial() {
   const char *s=std::getenv("SA_CASE"), *a=std::getenv("SA_ARM");
   if (!s || !a) return;
   scenario=std::atoi(s); arm=std::atoi(a);
   if (mNodes.size()!=64 || mConfig.mCells!=8 || scenario<0 || scenario>7 || arm<0 || arm>3)
      throw std::runtime_error("invalid experiment configuration");
   const int k=static_cast<int>(mConfig.mSeed)-5001;
   if (k<0) throw std::runtime_error("seed out of range");
   rotation=k%8; shift=(k/8 + 3*k)%8;
   writer=physical(scenario==5 ? 0 : 56);
   proposer[1]=physical(1); proposer[2]=physical(57);
   nreq=arm==0 ? 0 : ((scenario==0 || scenario==1 || scenario==7) ? 1 : 2);
   quorum=arm==1 ? 1 : (arm==2 ? 5 : 33);
   // The stimulus is exogenous. A fixed label permutation rotates roles per seed.
   requested=FromUs(1750000+(k*13849)%220000);
   for(int c=1;c<=nreq;++c) repeatAt[c]=requested;
}
void Simulation::enqueueAdmin(int id, int kind, int c) {
   auto& q=waiting[id];
   auto msg=std::make_pair(kind,c);
   if (std::find(q.begin(),q.end(),msg)==q.end()) q.push_back(msg);
}
void Simulation::commit(int id, int c) {
   if(decided[c]) return;
   if (arm==1 ? (id!=writer) : (id!=proposer[c] || static_cast<int>(yes[c].size())<quorum))
      throw std::runtime_error("illegal decision");
   if(decided[3-c]) ++both;
   decided[c]=mNow; publisher[c]=id; announce[c]=mNow+FromUs(250000);
   receiveAdmin(id,NOTICE,c,id);
   enqueueAdmin(id,NOTICE,c);
}
void Simulation::receiveAdmin(int id,int kind,int c,int src) {
   if (kind==NOTICE) {
      if (!decided[c] || src!=publisher[c]) throw std::runtime_error("invalid publisher");
      if (learned[id] && learned[id]!=c) ++both;
      if (!learned[id]) { learned[id]=c; seen[id]=mNow; }
      return;
   }
   if (learned[id]) return;
   if (kind==REQ) {
      if (!elector(id) || src!=proposer[c]) return;
      if (!ballot[id]) ballot[id]=c;
      if (ballot[id]!=c) return;
      if (arm==1) commit(id,c);
      else if (id==proposer[c]) receiveAdmin(id,VOTE,c,id);
      else enqueueAdmin(id,VOTE,c);
   } else if (kind==VOTE && id==proposer[c] && elector(src)) {
      yes[c].insert(src);
      if (static_cast<int>(yes[c].size())>=quorum) commit(id,c);
   }
}
void Simulation::emitPending(Node& node) {
   const int id=node.mId;
   for(int c=1;c<=nreq;++c) {
      if(id==proposer[c] && !learned[id] && mNow>=repeatAt[c]) {
         repeatAt[c]=mNow+FromUs(250000);
         enqueueAdmin(id,REQ,c);
         if(elector(id)) receiveAdmin(id,REQ,c,id);  // local vote, no loopback required
      }
      if(decided[c] && id==publisher[c] && mNow>=announce[c]) {
         announce[c]=mNow+FromUs(250000);
         enqueueAdmin(id,NOTICE,c);                  // fixed refresh even on an intact network
      }
   }
   auto& q=waiting[id];
   while (!q.empty()) {
      auto [kind,c]=q.front();
      if (learned[id] && kind!=NOTICE) { q.pop_front(); ++staleDrops; continue; }
      const int bits=8*(kind==REQ ? 128 : (kind==VOTE ? 96 : 144));
      if(!Admit(node,FrameClass::cCONTROL,bits)) { ++blocked; break; }
      q.pop_front();
      // Requests and decisions multicast. Votes are unicast to the proposer.
      auto f=NewFrame(node,FrameClass::cCONTROL,kind,kind==VOTE ? proposer[c] : -1,bits);
      f.mWide=true; f.mClaimedOwner=c; f.mRevision=++seq;
      Encode(node,f);
   }
}
void Simulation::accountAdmin(const Frame& f) {
   const int i=f.mSender;
   auto& q=ledger[i];
   while(!q.empty() && q.front().first<=mNow-TimeUnit::cPER_S) {
      recent[i]-=q.front().second; q.pop_front();
   }
   q.emplace_back(mNow,f.mBits); recent[i]+=f.mBits;
   peakAdmin=std::max(peakAdmin,recent[i]);
   ++tx[f.mOp-REQ]; cost+=f.mBits;
   if (mNow<heal) beforeHeal+=f.mBits;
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
