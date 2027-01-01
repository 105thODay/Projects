#pragma once
#include "world.hpp"
#include <array>

namespace study {
struct Track {
    SimTime time=0;
    XY p,v;
    XY project(double t) const { return p+v*(t-sec(time)); }
};
struct Policy {
    Track sent[3], last;
    int count=0, requests=0, choices[3]={};
    bool chosen=false;
    double residual=0;
    void emitted(Track x) {
        sent[2]=sent[1]; sent[1]=sent[0]; sent[0]=x;
        ++count;
    }
    // A conditional mean in the local navigation frame. Common absolute error
    // belongs to both hypotheses. It cannot be eliminated by re-sending.
    Track posterior(Track x,bool degraded) {
        double dt=sec(x.time-last.time);
        if(!last.time || dt<=0) return last=x;
        XY innovation=x.v-last.v;
        double q=std::clamp(0.7*residual+0.3*innovation.sq()/2,0.,0.36);
        double priorV=0.012+q, priorP=0.0008+q*dt*dt;
        double noiseP=degraded?0.35:0.02, noiseV=degraded?0.65:0.08;
        double kp=priorP/(priorP+noiseP*noiseP), kv=priorV/(priorV+noiseV*noiseV);
        XY pred=last.p+last.v*dt;
        if(!degraded) residual=q;
        return last={x.time,pred+(x.p-pred)*kp,last.v+innovation*kv};
    }
    // Three prior receptions, two equally likely delays and three midpoint
    // samples of the next 333 ms. Units are square metres per kilobit.
    std::array<double,2> score(Track x,double bits) const {
        double c=0,d=0;
        constexpr double loss=0.03;
        int n=std::min(3,count);
        for(int h=0;h<3;++h) {
            double t=sec(x.time)+delay+(h+0.5)/9;
            d+=(x.project(t)-sent[0].project(t)).sq();
            for(double jitter:{-0.006,0.006}) {
                double u=t+jitter;
                XY estimate=last.project(u);
                double cost=(x.project(u)-estimate).sq(), mass=1;
                for(int j=0;j<n;++j) {
                    double w=j==n-1?mass:mass*(1-loss);
                    double age=u-sec(sent[j].time);
                    // Relative clock offset plus an uncertain rate error.
                    double clock=(0.0004*0.0004+age*age*36e-12)*sent[j].v.sq();
                    double nextClock=(0.0004*0.0004+(u-sec(x.time))*(u-sec(x.time))*36e-12)*x.v.sq();
                    c+=w*(1-loss)*((sent[j].project(u)-estimate).sq()+clock-cost-nextClock);
                    mass*=loss;
                }
            }
        }
        return {1000*c/(6*bits),1000*d/(3*bits)};
    }
};
}
