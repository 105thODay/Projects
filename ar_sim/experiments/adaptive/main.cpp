#include "simulation.hpp"
#include <iostream>

int main(int argc, char** argv) {
    using namespace study;
    if(argc!=8) throw std::invalid_argument("scenario seed arm block cutoff delay active_seconds");
    smooth=std::getenv("SMOOTH_YAW")!=nullptr;
    scenario=argv[1]; seed=std::stoul(argv[2]); arm=argv[3]; block=std::stoi(argv[4]);
    cutoff=std::stod(argv[5]); delay=std::stod(argv[6]);
    if(block<4 || block>6 || (arm!="B0" && arm!="B1" && arm!="C" && arm!="D"))
        throw std::invalid_argument("invalid arm or block");
    for(int i=0;i<64;++i) path[i].init(i);
    DoeConfig c=MakeCase("Q0");
    for(auto s:{"nodes=64","cells=8","sessionHz=3","controlHz=5","repairCommon=1","fanout=common",
                "sharedEncode=1","lendUrgentShare=0","repairShareBits=32000","repairHz=0","stateHz=15",
                "warmupS=5","drainS=10","wire=tak_lean","align=1","urgentShareBits=86184",
                "channel=manet","phyBps=20000000","manetTail=0","widePct=100","inputMinGapUs=154000"})
        if(!ApplyOverride(s,c)) throw std::invalid_argument(s);
    c.mSeed=seed;
    c.mDurationS=std::stoi(argv[7])+15;
    if(scenario=="primary") c.mLossProb=0.03;
    else if(scenario=="burst" || scenario=="navburst") {
        c.mLossProb=0.03; c.mLossBurstUs=22000;
    } else if(scenario=="loss10") c.mLossProb=0.1;
    else if(scenario=="outage") c.mBlackoutUs=100000;
    else if(scenario=="erased") {
        c.mSyncPhases=2; c.mEraseCopies=2; c.mInputMinGapUs=0;
    } else if(scenario!="crowd" && scenario!="nav" && scenario!="mechanism")
        throw std::invalid_argument("unknown scenario");
    Simulation sim(c);
    sim.Run();
}
