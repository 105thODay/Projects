void Simulation::reportTrial() {
   int which=decided[1]?1:(decided[2]?2:0);
   int a=0,va=0, ca=0, cb=0, nseen=0, liveSeen=0, reach=0, first=0, accepted=0, rejected=0;
   SimTime all=0, local=0;
   for(int i=0;i<64;i++) {
      a+=sideA(i); va+=sideA(i)&&elector(i);
      ca+=ballot[i]==1; cb+=ballot[i]==2;
      bool reachable=which && (scenario==0 || scenario==6 || decided[which]>=heal ||
                               sideA(i)==sideA(publisher[which]));
      if (reachable) ++reach;
      if (which && learned[i]==which) {
         ++nseen; liveSeen+=(seen[i]<heal); all=std::max(all,seen[i]);
         if(reachable) { ++first; local=std::max(local,seen[i]); }
      }
   }
   for(int c=1;c<=nreq;++c) {
      int w=learned[proposer[c]];
      if(w) { accepted+=w==c; rejected+=w!=c; }
   }
   int same=0, sameMiss=0, across=0, acrossMiss=0, missingAcross=0, after=0, afterMiss=0;
   int during=0, duringMiss=0;
   SimTime worst=0;
   uint64_t signature=0;
   for(const auto& o:mObligations) {
      const auto t=o.mInputTime;
      signature=signature*1000003ULL+static_cast<uint64_t>(t)*4099ULL+
          static_cast<uint64_t>(64*o.mOrigin+o.mRecipient);
      const auto latency=o.mPublish-t+FromUs(mConfig.mDisplayUs+mConfig.mUncertaintyUs);
      const bool good=(!o.mRejected && o.mApplyCount==1 && o.mCorrect && latency<=FromUs(mConfig.mDeadlineUs));
      bool stable=scenario==0 || scenario==6 || sideA(o.mOrigin)==sideA(o.mRecipient);
      if(stable) {
         ++same; sameMiss+=!good;
         if(o.mPublish>=0) worst=std::max(worst,latency);
         if(t>=cut && t<heal) { ++during; duringMiss+=!good; }
      } else {
         ++across; acrossMiss+=!good; missingAcross+=(o.mApplyCount==0);
      }
      if(t>=heal) {++after; afterMiss+=!good;}
   }
   auto p95=[](const auto& values) {
      auto v=values;
      if(v.empty()) return -1.;
      const size_t j=(v.size()*95-1)/100;
      std::nth_element(v.begin(),v.begin()+static_cast<long>(j),v.end());
      return static_cast<double>(v[j]);
   };
   auto ms=[](SimTime v){return v<0 ? -1. : ToMs(v);};
   std::cout<<std::setprecision(12);
   std::cout<<"RESULT";
   auto field=[](const char* key,auto val){std::cout<<" "<<key<<"="<<val;};
   field("case_id",scenario); field("arm_id",arm); field("seed",mConfig.mSeed);
   field("input_id",signature); field("A_size",a); field("voters_A",va);
   field("writer",writer); field("origin_A",proposer[1]); field("origin_B",proposer[2]);
   field("requests",nreq); field("at_ms",ms(requested)); field("winner",which);
   field("committed_by_3500",int(which && decided[which]<heal));
   field("decision_ms",which?ms(decided[which]-requested):-1.);
   for(int c=1;c<=2;++c)
      field(c==1?"A_response_ms":"B_response_ms",c<=nreq && learned[proposer[c]] ? ms(seen[proposer[c]]-requested) : -1.);
   field("locks_A",ca); field("locks_B",cb);
   field("accepted",accepted); field("rejected",rejected); field("pending",nreq-accepted-rejected);
   field("deferred",int(nreq>=1 && (!seen[proposer[1]]||seen[proposer[1]]>=heal))+
                    int(nreq==2 && (!seen[proposer[2]]||seen[proposer[2]]>=heal)));
   field("conflict",int(both>0)); field("at_3500",liveSeen); field("learned",nseen);
   field("component_ms",which&&first==reach?ms(local-requested):-1.);
   field("converged_ms",nseen==64?ms(all-requested):-1.);
   field("heal_ms",nseen==64&&scenario!=0&&scenario!=6?ms(std::max<SimTime>(0,all-heal)):-1.);
   field("requests_tx",tx[0]); field("votes_tx",tx[1]); field("notices_tx",tx[2]);
   field("admission_waits",blocked); field("cancelled",staleDrops);
   field("admin_bits",cost); field("bits_before_3500",beforeHeal); field("peak_admin_bits",peakAdmin);
   field("peak_peer_bits",*std::max_element(mResult.maxRollingBits.begin(),mResult.maxRollingBits.end()));
   field("ledger_violations",mResult.ledgerViolations); field("decode_errors",mResult.wireDecodeFailures);
   field("stable",same); field("stable_miss",sameMiss); field("stable_max_ms",ms(worst));
   field("stable_window",during); field("stable_window_miss",duringMiss);
   field("cross",across); field("cross_miss",acrossMiss); field("cross_unapplied",missingAcross);
   field("post",after); field("post_miss",afterMiss);
   field("all_owed",mResult.obligations); field("on_time",mResult.onTime);
   field("repairs",mResult.repairFrames); field("session_frames",mResult.sessionFrames);
   field("session_age_p95_ms",p95(mResult.sessionAge)/9000.);
   field("avatar_near_p95_m",p95(mResult.avatarNear)); field("avatar_far_p95_m",p95(mResult.avatarFar));
   std::cout<<"\n";
}
