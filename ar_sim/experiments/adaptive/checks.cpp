// Standalone invariants for the trajectory and score calculations.
#include "policy.hpp"
#include <cassert>
#include <iostream>

int main() {
    using namespace study;
    seed=101;
    block=5;
    delay=0.0497;
    for(int id=0;id<64;++id) {
        Path p;
        p.init(id);
        for(int i=0;i<14;++i) {
            const Leg& prev=p.legs[(i+13)%14];
            const Leg& next=p.legs[i];
            assert((prev.at(i?next.start:40.)-next.p).sq()<1e-20);
            assert((prev.v+prev.dv-next.v).sq()<1e-20);
            assert(next.dv.sq()<=36*next.ramp*next.ramp+1e-10);
            double t=next.start, left=i ? t-1e-7 : 40.-1e-7;
            assert(fabs(p.heading(left)-p.heading(t))<1e-5);
        }
        // A dense sweep guards against instantaneous yaw flips in the sensitivity run.
        for(int k=1;k<=40000;++k) {
            double t=k/1000.;
            assert(fabs(p.heading(t)-p.heading(t-.001))<.0052);
        }
        assert(phase(id)>=0 && phase(id)<5);
    }
    Policy p;
    Track old{second,{1.,0.},{1.,0.}};
    Track x{2*second,{2.,0.},{1.,0.}};
    p.emitted(old);
    p.last=x;
    auto cruise=p.score(x,3200);
    assert(std::abs(cruise[0])<1e-9 && std::abs(cruise[1])<1e-15);
    Track spike=x;
    spike.p.x+=1.;
    auto bad=p.score(spike,3200);
    assert(bad[0]<0 && bad[1]>0);
    p.last=spike;
    auto good=p.score(spike,3200);
    assert(good[0]>0 && good[1]==bad[1]);
    assert(std::abs(good[0]-2*p.score(spike,6400)[0])<1e-12);
    assert(std::abs(good[1]-2*p.score(spike,6400)[1])<1e-12);
    Policy q;
    q.last=old;
    q.posterior(spike,true);
    assert(q.score(spike,3200)[0]==0);
    q.emitted(old);
    assert(q.score(spike,3200)[0]<0);
    assert(uniform(51,76,123)!=uniform(51,76,124));
    assert(uniform(51,76,123)!=uniform(51,77,123));
    std::cout<<"trajectory and policy checks passed\n";
}
