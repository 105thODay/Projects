// Compiled inside the temporary copy of simulation.cpp.
using namespace study;
#include "diagnostics.inc"

Track Simulation::ReadTrack(const Frame& f) {
    CotMessage m;
    std::string err;
    if(!mCodec->Decode(*f.mWire,m,err)) throw std::runtime_error(err);
    if(m.mFrameEpoch==2) { m.mPose[0]+=25; m.mPose[1]-=10; }
    return {FromUs(m.mSampleUs-mUtcEpochUs),{m.mPose[0],m.mPose[1]},{m.mVelocity[0],m.mVelocity[1]}};
}

void Simulation::Sample(Node& node) {
    int id=node.mId;
    auto& sender=trial.senders[id];
    auto& p=sender.policy;
    if(sender.first<0) sender.first=mNow;
    int index=node.mStateRevision-1;
    bool degraded=poor(id,mNow);
    double noise=degraded?0.35:0.02;
    double speed=degraded?0.65:0.08;
    XY difference=path[id].position(mNow)-path[id].position(mNow-FromUs(80000));
    node.mStatePose[0]+=noise*normal(10,id,index);
    node.mStatePose[1]+=noise*normal(11,id,index);
    node.mStateVel[0]=difference.x/0.08+speed*normal(12,id,index);
    node.mStateVel[1]=difference.y/0.08+speed*normal(13,id,index);
    node.mStatePose[3]+=0.005*normal(14,id,index);
    const double* e=mAlign[id].mError;
    audit.observe(id,mNow,e);
    sender.alignment.push_back({mNow,{e[0],e[1]},e[3]});
    Track observed{mNow,{node.mStatePose[0],node.mStatePose[1]},{node.mStateVel[0],node.mStateVel[1]}};
    p.posterior(observed,degraded);
    if(index==0) {
        node.mSessionPending=true;
        sender.request=mNow;
        ++p.requests;
        return;
    }
    if(arm=="B0" || index<=phase(id)) return;
    int slot=(index-1-phase(id))%block+1;
    int offset=slot-(block+1)/2;
    if(slot==1) p.chosen=false;
    if(p.chosen || offset < -1 || offset > 1) return;

    Frame f=NewFrame(node,FrameClass::cSTATE,FrameOp::cSTATE,-1,mConfig.mStateBits);
    f.mRevision=node.mStateRevision;
    f.mCalEpoch=node.mStateEpoch;
    f.mSampleTime=mNow;
    f.mSession=true;
    std::copy_n(node.mStatePose,4,f.mPose);
    std::copy_n(node.mStateVel,3,f.mVel);
    double bits=Prepare(node,f);
    auto x=ReadTrack(f);
    auto score=p.score(x,bits);
    bool send=arm=="B1" ? offset==0 : (offset==1 || score[arm=="D"]>cutoff);
    if(send) {
        node.mSessionPending=p.chosen=true;
        sender.request=mNow;
        ++p.requests;
        ++p.choices[offset+1];
    }
    // Evaluation only. This diagnostic never feeds back into the policy.
    if(trial.decisions.is_open()) {
        double gain=0;
        for(int h=0;h<3;++h) {
            double t=sec(mNow)+delay+(h+0.5)/9;
            XY y=path[id].position(SimTime(t*second));
            gain+=((p.sent[0].project(t)-y).sq()-(x.project(t)-y).sq())/3;
        }
        trial.decisions<<id<<','<<mNow<<','<<slot<<','<<score[0]<<','<<score[1]<<','
                       <<send<<','<<degraded<<','<<gain<<'\n';
    }
}

void Simulation::Transmit(Frame& f) {
    trial.fingerprint=mix(trial.fingerprint ^ mix(mNow) ^ mix(f.mSender*1000000+f.mOp*10000+f.mBits));
    if(f.mOp==FrameOp::cCONTROL_FIXTURE) ++trial.control;
    if(f.mOp!=FrameOp::cSTATE) return;
    if(!f.mSession) { ++trial.cell; return; }
    Sender& s=trial.senders[f.mSender];
    s.policy.emitted(ReadTrack(f));
    s.bits+=f.mBits;
    ++s.packets;
    s.maxPacket=std::max<int64_t>(s.maxPacket,f.mBits);
    auto& q=trial.recent;
    while(!q.empty() && q.front()<=mNow-second/10) q.pop_front();
    q.push_back(mNow);
    trial.peak=std::max<long>(trial.peak,q.size());
}

void Simulation::Accept(Node& node,const Frame& f) {
    ++trial.accepted;
    int i=node.mId,j=f.mOrigin;
    auto photon=PhotonTime(node,mNow);
    Track x{f.mSampleTime/9*9,{f.mPose[0],f.mPose[1]},{f.mVel[0],f.mVel[1]}};
    trial.tracks[i][j].push_back({mNow,x,path[j].position(f.mSampleTime)});
    trial.fingerprint=mix(trial.fingerprint ^ mix(mNow) ^ mix(f.mTxId*64+i));
    if(i/8!=j/8) {
        trial.delays.push_back(sec(photon-f.request));
        if(trial.events.is_open()) trial.events<<j<<','<<i<<','<<f.mRevision<<','<<f.request<<','
            <<f.mSampleTime<<','<<f.admit<<','<<f.mTxStart<<','<<mNow<<','<<photon<<','<<f.mBits<<'\n';
    }
}
