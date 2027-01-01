#pragma once
#include "policy.hpp"
#include <fstream>
#include <deque>
#include <vector>

namespace study {
struct Received {
    SimTime arrival;
    Track x;
    XY truth;
};
struct AlignmentSample { SimTime t; XY error; double yaw; };
struct Sender {
    Policy policy;
    std::vector<AlignmentSample> alignment;
    int64_t bits=0, packets=0, maxPacket=0;
    SimTime request=0,first=-1;
};
struct Trial {
    Sender senders[64];
    std::vector<Received> tracks[64][64];
    SimTime gap[64][64]={};
    long near=0,eligible=0,accepted=0,control=0,cell=0,peak=0;
    SimTime maxRecovery=0;
    std::deque<SimTime> recent;
    std::ofstream decisions,events;
    std::vector<double> delays;
    uint64_t fingerprint=0, inputs=0;
    Trial() {
        if(getenv("DETAIL")) {
            decisions.open("decisions.csv");
            decisions<<"sender,tick,slot,score_c,score_d,request,poor,offline_gain\n";
            events.open("events.csv");
            events<<"sender,viewer,revision,request,sample,admit,tx,publish,photon,bits\n";
        }
    }
    void anchor(int i,int j,SimTime t,bool ok) {
        if(i/8==j/8 || t<5*second || t>=65*second) return;
        ++near;
        eligible+=ok;
        if(!ok && !gap[i][j]) gap[i][j]=t;
        if(ok && gap[i][j]) {
            maxRecovery=std::max(maxRecovery,t-gap[i][j]);
            gap[i][j]=0;
        }
    }
};
}
