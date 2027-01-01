void Simulation::reportTrial() {
   int stable=0,miss=0,cross=0,crossMiss=0,stableInputs=0,stableInputMiss=0;
   SimTime worst=0;
   uint64_t signature=0;
   for(const auto& o:mObligations) {
      const auto t=o.mInputTime;
      signature=signature*1000003ULL+static_cast<uint64_t>(t)*4099ULL+static_cast<uint64_t>(64*o.mOrigin+o.mRecipient);
      const auto latency=o.mPublish-t+FromUs(mConfig.mDisplayUs+mConfig.mUncertaintyUs);
      const bool good=!o.mRejected && o.mApplyCount==1 && o.mCorrect && latency<=FromUs(mConfig.mDeadlineUs);
      if(sideA(logical(o.mOrigin))==sideA(logical(o.mRecipient))) {
         ++stable;miss+=!good;
         if(o.mPublish>=0) worst=std::max(worst,latency);
         if(t>=cut && t<heal){++stableInputs;stableInputMiss+=!good;}
      } else {++cross;crossMiss+=!good;}
   }
   int alive=0,active=0,leader=-1,learned=0,disagree=0,side=0,voters=0;
   SimTime last=-1;
   for(int i=0;i<64;++i) {
      side+=sideA(i);voters+=sideA(i) && i<nv;
      const auto& p=peers[i];
      if(!p.up) continue;
      ++alive;
      if(p.active) {++active;leader=i;}
      if(p.known){++learned;disagree+=p.known!=firstVal;last=std::max(last,p.learnAt);}
   }
   int withLeader=0;
   if(active==1)for(const auto& p:peers)withLeader+=p.up && p.leader==leader;
   auto p95=[](const auto& values) {
      auto v=values;
      if(v.empty())return -1.;
      const size_t j=(v.size()*95-1)/100;
      std::nth_element(v.begin(),v.begin()+static_cast<long>(j),v.end());
      return static_cast<double>(v[j]);
   };
   auto diff=[](SimTime a,SimTime b){return a>=0 ? ToMs(a-b):-1.;};
   std::cout<<std::setprecision(12)<<"RESULT";
   auto field=[](const char* k,auto v){std::cout<<" "<<k<<"="<<v;};
   field("seed",mConfig.mSeed);field("case_id",scenario);field("arm_id",arm);field("timeout_ms",ToMs(timeout));
   field("input_id",signature);field("A_size",side);field("voters_A",voters);field("writer_physical",physical(0));
   field("ask_ms",ToMs(ask[1]));field("alive",alive);field("attempts",attempts);field("elections",elections);
   field("start_ms",diff(firstStart,cut));field("election_ms",diff(firstElection,cut));
   field("first_replacement",firstReplacement);field("final_leader",active==1?leader:-1);
   field("active",active);field("agree_leader",withLeader);
   field("preemptions",preemptions);field("dual_claim",overlap);field("old_stepdown",oldSteppedDown);
   field("leaders_at_4000",leadersAtHeal);field("learned_at_4000",learnedBefore);
   field("elected_before_4000",int(firstElection>=cut && firstElection<heal));
   field("first_grant_ms",diff(firstGrant,0));field("first_writer",firstWriter);
   field("first_value",firstVal);field("first_chosen",chosenVal);field("first_chosen_ms",diff(firstChosen,0));
   field("replacement_grant_ms",diff(nextGrant,cut));
   field("incumbent_granted",originalGranted);field("grant_at_fault",hadGrantAtFault);
   field("learned_at_fault",learnedAtFault);field("recovered",recovered);
   field("A_learn_ms",peers[17].known?std::max(0.,diff(peers[17].learnAt,ask[1])):-1.);
   field("A_by_4000",int(peers[17].learnAt>=0 && peers[17].learnAt<heal));
   field("A_value",peers[17].known);field("old_value",peers[0].known);
   field("conflict",conflict);field("learned",learned);field("disagree",disagree);
   const bool ok=learned==alive && disagree==0 && !conflict;
   field("converged",int(ok));field("all_live_ms",ok?diff(last,cut):-1.);
   field("old_return_ms",-1);
   field("stale_messages",stale);field("lost_admin",lostAdmin);field("admission_waits",waits);
   field("admin_bits",totalBits);field("peak_admin_bits",peakAdmin);
   const char* names[]={"req","hb","prepare","promise","accept","ack","nack","probe","support","ping","invite","ready","seal","sealed","install","stored","activate","handoff"};
   for(int i=0;i<18;i++)field(names[i],tx[i]);
   const auto& d=peers[1];const auto& src=peers[activator==2?2:1];int changed=0,locked=0,reachable=0;
   for(int i=0;i<64;i++){
      const auto& p=peers[i];
      locked+=p.locked!=0;
      changed+=p.up && p.roster!=original;
      reachable+=p.up && member(src.roster,i) && !(src.roster==original && p.locked);
   }
   field("guard_ms",ToMs(detect));field("mask",d.candidate);
   field("begin_ms",diff(began,cut));field("ready_ms",diff(readyAt,cut));
   field("sealed_ms",diff(sealedAt,cut));field("stored_ms",diff(storeAt,cut));
   field("activated_ms",diff(activeAt,cut));field("after_poll_ms",diff(activeAt,began));
   field("driver_phase",d.phase);field("readies",d.ready.size());
   field("seals",d.closed.size());field("copies",src.stored.size());field("locked",locked);
   field("seed_value",d.seedValue);field("changed",changed);field("voters_live",reachable);
   field("activator",activator);field("checkpoint_ms",diff(checkpoint,cut));
   field("resume_ms",diff(resume,cut));field("old_rejects",oldRejects);field("grants_conflict",lateGrantConflict);
   field("old_choice",oldChosen);field("new_choice",newChosen);
   field("new_grant_ms",diff(newGrant,cut));field("new_value",firstNewVal);
   field("first_grant_by_4000",beforeHealVal);
   field("grant_from_request_ms",firstGrant>=ask[1]?diff(firstGrant,ask[1]):-1.);
   field("peak_peer_bits",*std::max_element(mResult.maxRollingBits.begin(),mResult.maxRollingBits.end()));
   field("ledger_violations",mResult.ledgerViolations);field("decode_errors",mResult.wireDecodeFailures);
   field("stable",stable);field("stable_miss",miss);field("stable_max_ms",ToMs(worst));
   field("stable_window",stableInputs);field("stable_window_miss",stableInputMiss);
   field("cross",cross);field("cross_miss",crossMiss);
   field("all_owed",mResult.obligations);field("on_time",mResult.onTime);field("repairs",mResult.repairFrames);
   field("session_frames",mResult.sessionFrames);field("session_age_p95_ms",p95(mResult.sessionAge)/9000.);
   std::cout<<"\n";
}
