#include <iomanip>
#include <iostream>
#include <numeric>

namespace study {
// Round to nearest mm (or ms for age, millidegree for jumps). Overflow
// is an error if it reaches a reported quantile.
struct Hist {
    std::vector<int> bins=std::vector<int>(180002);
    int total=0;
    void add(double x) {
        if(!std::isfinite(x) || x<0) throw std::runtime_error("bad observation");
        ++bins[std::min(180001,int(x*1000+0.5))]; ++total;
    }
    double q(int pct=95) const {
        if(!total) return -1;
        int n=(total*pct+99)/100;
        for(int i=0;i<180001;++i) if((n-=bins[i])<=0) return i/1000.;
        throw std::runtime_error("histogram overflow");
    }
};
struct Window {
    Hist motion, integrated;
    long frames=0, outside=0, windows=0, recovered=0;
    double recovery=0;
};
}

void Simulation::Score() {
    const SimTime start=5*second,end=mEnd-10*second;
    const SimTime render=FromUs(mConfig.mDisplayUs)-mDisplayPeriod;
    Hist cross,cellError,hold,motion,age,jump;
    Window all,kind[5],byPhase[6];
    long missing=0,outside=0,staleMax=0,localMissing=0;
    double worst=0;
    std::ofstream phases("windows.csv");
    phases<<"group,index,frames,windows,motion_m,p95_m,outside_ms,unrecovered,recovery_ms\n";
    for(const auto& v:mNodes) {
        int i=v.mId;
        const auto& alignment=trial.senders[i].alignment;
        Hist wearer;
        std::vector<XY> eyes,errors;
        std::vector<double> cs,sn;
        size_t ai=0;
        SimTime first=v.mDisplayPhase;
        while(first+render<start) first+=mDisplayPeriod;
        for(SimTime f=first;f+render<end;f+=mDisplayPeriod) {
            while(ai+1<alignment.size() && alignment[ai+1].t<=f) ++ai;
            const auto& a=alignment[ai];
            errors.push_back(a.error);
            cs.push_back(cos(a.yaw)); sn.push_back(sin(a.yaw));
            eyes.push_back(path[i].position(f+render));
        }
        for(int j=0;j<64;++j) {
            if(i==j) continue;
            const auto& tr=trial.tracks[i][j];
            bool local=i/8==j/8;
            size_t k=0;
            long stale=0;
            int good=0,idx=0;
            bool recovered=false;
            SimTime onset=-second;
            Window *group[3]={};
            for(SimTime f=first;f+render<end;f+=mDisplayPeriod,++idx) {
                SimTime time=f+render;
                double t=sec(time);
                const Leg& l=path[j].leg(t);
                double elapsed=t-l.start;
                bool window=!local && elapsed<0.5 && sec(time-start)>=elapsed-1e-9 &&
                            sec(end-time)+elapsed>=0.5-1e-9;
                // Compare onset timestamps directly. Rounding a fractional onset
                // can otherwise split the final frame into a second window.
                if(window && time-llround(elapsed*second)!=onset) {
                    onset=time-llround(elapsed*second);
                    int sample=int((onset-trial.senders[j].first+step-1)/step);
                    int slot=(sample-1-phase(j))%block;
                    group[0]=&all; group[1]=&kind[l.kind]; group[2]=&byPhase[slot];
                    for(auto g:group) ++g->windows;
                    good=0; recovered=false;
                }
                while(k+1<tr.size() && tr[k+1].arrival<=f) ++k;
                bool absent=tr.empty() || tr[k].arrival>f;
                double err=0,m=0;
                if(absent) {
                    if(local) { ++localMissing; continue; }
                    ++missing;
                } else {
                    const auto& r=tr[k];
                    double dt=sec(time-r.x.time+clockBias(i,time)-clockBias(j,r.x.time));
                    XY truth=l.at(t),eye=eyes[idx],relative=truth-eye;
                    XY target=eye+errors[idx]+XY{cs[idx]*relative.x-sn[idx]*relative.y,
                                                sn[idx]*relative.x+cs[idx]*relative.y};
                    XY offset=r.x.v*dt, pos=r.x.p+offset;
                    err=sqrt((pos-target).sq());
                    if(local) { cellError.add(err); continue; }
                    cross.add(err); wearer.add(err); age.add(dt);
                    if(arm=="B0") hold.add(sqrt((r.x.p-target).sq()));
                    m=sqrt((r.truth+offset-truth).sq());
                    motion.add(m);
                    if(k && r.arrival>f-mDisplayPeriod) {
                        const auto& prev=tr[k-1].x;
                        XY a=prev.project(sec(time+clockBias(i,time)-clockBias(j,prev.time)))-eye-errors[idx];
                        XY b=pos-eye-errors[idx];
                        jump.add(std::abs(atan2(a.x*b.y-a.y*b.x,a.x*b.x+a.y*b.y))*57.295779513);
                    }
                }
                bool bad=absent || m>0.5;
                outside+=bad;
                stale=absent || time-tr[k].x.time>second/2 ? stale+1 : 0;
                staleMax=std::max(staleMax,stale);
                if(window) {
                    good=bad?0:good+1;
                    for(auto g:group) {
                        ++g->frames; g->outside+=bad;
                        if(!absent) { g->integrated.add(err); g->motion.add(m); }
                        if(!recovered && good==10) {
                            ++g->recovered; g->recovery+=1000*elapsed-100;
                        }
                    }
                    if(good==10) recovered=true;
                }
            }
        }
        worst=std::max(worst,wearer.q());
        if(audit.enabled) audit.viewers<<i<<','<<wearer.q()<<','<<audit.worstYaw[i]<<','
            <<audit.worstHorizontal[i]<<','<<audit.count[i]<<'\n';
    }
    auto emit=[&](const char* key,int i,const Window& w) {
        phases<<key<<','<<i<<','<<w.frames<<','<<w.windows<<','<<w.motion.q()<<','<<w.integrated.q()
              <<','<<(w.windows?1000.*w.outside/(90*w.windows):-1)<<','<<w.windows-w.recovered<<','
              <<(w.recovered?w.recovery/w.recovered:-1)<<'\n';
    };
    emit("all",0,all);
    for(int i=1;i<=4;++i) emit("kind",i,kind[i]);
    for(int i=0;i<block;++i) emit("phase",i+1,byPhase[i]);
    std::ofstream send("senders.csv");
    send<<"id,bits,tx,max_packet,rolling,total_bits,requests,early,center,late\n";
    long bits=0,packets=0;
    const auto& r=mResult;
    for(int i=0;i<64;++i) {
        const auto& s=trial.senders[i];
        send<<i<<','<<s.bits<<','<<s.packets<<','<<s.maxPacket<<','<<r.maxRollingBits[i]<<','
            <<r.chargedBits[i]<<','<<s.policy.requests;
        for(int quantity:s.policy.choices) send<<','<<quantity;
        send<<'\n';
        bits+=s.bits; packets+=s.packets;
    }
    std::ofstream out("metrics.csv");
    out<<std::setprecision(11);
    out<<"frames,missing,p95_m,hold_m,motion_m,cell_m,cell_missing,worst_m,age95_ms,age99_ms,stale_ms,jump_deg,"
         "outside_frac,near,eligible,anchor_gap_ms,obligations,late,lost,rejected,incorrect,violations,wire_errors,"
         "requests,repairs,control,cell_tx,shed,accepted,delivered,air_pct,peak100,session_bits,session_tx,rolling,"
         "delay_s,trace,input_trace,control_bits,repair_bits,calibrations,unrecovered,all_bits\n";
    out<<cross.total<<','<<missing<<','<<cross.q()<<','<<hold.q()<<','<<motion.q()<<','<<cellError.q()
       <<','<<localMissing<<','<<worst<<','<<age.q()*1000<<','<<age.q(99)*1000<<','<<staleMax*1000./90
       <<','<<jump.q()<<','<<double(outside)/(cross.total+missing)<<','<<trial.near<<','<<trial.eligible
       <<','<<ToMs(trial.maxRecovery)<<','<<r.obligations<<','<<r.late<<','<<r.missing<<','<<r.rejected
       <<','<<r.incorrect<<','<<r.ledgerViolations<<','<<r.wireDecodeFailures+r.wireOversize+r.wireMismatches
       <<','<<r.repairRequests<<','<<r.repairFrames<<','<<trial.control<<','<<trial.cell<<','<<r.shedFixtures
       <<','<<trial.accepted<<','<<r.deliveries-r.deliveriesLost<<','<<100.*r.airtime/mEnd<<','<<trial.peak
       <<','<<bits<<','<<packets<<','<<*std::max_element(r.maxRollingBits.begin(),r.maxRollingBits.end())
       <<','<<std::accumulate(trial.delays.begin(),trial.delays.end(),0.)/trial.delays.size()
       <<','<<trial.fingerprint<<','<<trial.inputs<<','<<r.bitsByClass[FrameClass::cCONTROL]
       <<','<<r.bitsByClass[FrameClass::cREPAIR]<<','<<r.calibrationFrames<<','<<r.unrecovered
       <<','<<std::accumulate(r.chargedBits.begin(),r.chargedBits.end(),int64_t(0))<<'\n';
}
