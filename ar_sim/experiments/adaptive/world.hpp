#pragma once
#include "alignment.hpp"
#include <algorithm>
#include <cmath>
#include <string>

// One process per trial. All exogenous draws are independent of event processing order.
namespace study {
inline uint64_t seed;
inline bool smooth=false;
inline std::string scenario, arm;
inline int block;
inline double cutoff, delay;
inline bool navigation() { return scenario=="nav" || scenario=="navburst"; }
inline bool synchronized() { return scenario=="crowd" || scenario=="erased"; }
constexpr SimTime second = TimeUnit::cPER_S;
constexpr SimTime step = second/15;
inline double sec(SimTime t) { return double(t)/second; }

inline uint64_t mix(uint64_t x) {
    x += 0x9e3779b97f4a7c15ULL;
    x = (x ^ (x >> 30)) * 0xbf58476d1ce4e5b9ULL;
    x = (x ^ (x >> 27)) * 0x94d049bb133111ebULL;
    return x ^ (x >> 31);
}
inline double uniform(int stream, int id, SimTime t=0) {
    uint64_t key = (seed << 32) | (uint64_t(stream)<<16) | unsigned(id);
    return (double(mix(mix(key)^uint64_t(t)) >> 12)+0.5)*0x1p-52;
}
inline double normal(int stream, int id, SimTime t) {
    return sqrt(-2*log(uniform(2*stream,id,t)))*cos(6.28318530718*uniform(2*stream+1,id,t));
}
struct XY {
    double x=0, y=0;
    XY operator+(XY b) const { return {x+b.x,y+b.y}; }
    XY operator-(XY b) const { return {x-b.x,y-b.y}; }
    XY operator*(double q) const { return {x*q,y*q}; }
    double sq() const { return x*x+y*y; }
};
struct Leg {
    double start, ramp;
    XY p,v,dv;
    int kind; // 0 cruise, 1 stop, 2 restart, 3 cut, 4 reverse, 5 speed change
    XY at(double t) const {
        double u=t-start, a=std::min(u,ramp);
        return p+v*u+dv*(a*(u-0.5*a)/ramp);
    }
};
struct Path {
    Leg legs[14];
    double phase;
    // Post-hoc sensitivity. Follow the walking, cutting and reversing legs with
    // bounded, continuous turns. The end of the path joins its beginning.
    double heading(double t) const {
        constexpr double pi=3.141592653589793;
        auto ramp=[](double u,double duration) {
            double a=std::clamp(u/duration,0.,1.);
            return a*a*(3-2*a);
        };
        double u=t<20?t:t-20;
        double theta=pi*(1-ramp(u,1.0)) + 0.5*pi*ramp(u-10,0.8)
                    -pi*ramp(u-12,1.33) + 0.5*pi*ramp(u-16.5,0.8);
        if(t>=20) theta=pi*ramp(u,1.0) + 0.5*pi*ramp(u-10,0.8)
                         - pi*ramp(u-12,1.33) + 0.5*pi*ramp(u-16.5,0.8);
        XY e=legs[0].dv;
        return atan2(e.y,e.x)+theta+0.15*sin(pi*t*0.8);
    }
    void init(int id) {
        double a=6.28318530718*uniform(1,id);
        XY e{cos(a),sin(a)}, n{-sin(a),cos(a)};
        int center=navigation()?id%8:id;
        double span=navigation()?28:60;
        XY p{10+span*uniform(2,center),10+span*uniform(3,center)};
        if(navigation()) p=p+e*1.5;
        phase=synchronized()?0:uniform(4,id)*40;
        XY v=e*(-1.4);
        for(int half=0;half<2;++half) {
            double s=half?-1:1;
            int k=half*7;
            auto add=[&](double t,XY next,int kind){
                int i=k++;
                t+=20*half;
                if(i) p=legs[i-1].at(t);
                XY dv=next-v;
                legs[i]={t,std::max(0.35,sqrt(dv.sq())/6),p,v,dv,kind};
                v=next;
            };
            add(0,e*(1.4*s),4);
            add(5,{},1);
            add(7,e*(4*s),2);
            add(10,n*(4*s),3);
            add(12,n*(-4*s),4);
            add(15,{},1);
            add(16.5,e*(1.4*s),2);
        }
    }
    const Leg& leg(double &t) const {
        t+=phase;
        t-=40*floor(t/40);
        int i=13;
        while(i && t<legs[i].start) --i;
        return legs[i];
    }
    XY position(SimTime time) const {
        double t=sec(time);
        const auto& l=leg(t); return l.at(t);
    }
    TruthPose pose(SimTime time) const {
        double t=sec(time);
        const auto& l=leg(t);
        XY p=l.at(t), v=l.v+l.dv*std::min(1.,(t-l.start)/l.ramp);
        TruthPose out;
        out.mX=p.x; out.mY=p.y; out.mZ=1.6;
        out.mVx=v.x; out.mVy=v.y;
        if(v.sq()<1e-10) v=l.v;
        out.mYaw=smooth ? heading(t) : atan2(v.y,v.x)+0.15*sin(2.5*t);
        return out;
    }
};
inline Path path[64];
inline int phase(int i) { return int(uniform(5,i)*block); }
inline SimTime clockBias(int i,SimTime t) {
    return FromUs(int64_t((uniform(6,i)-0.5)*800+(uniform(7,i)-0.5)*sec(t)*12));
}
inline bool poor(int id,SimTime t) {
    return navigation() && (t+second*(id%8))%(12*second)<second;
}
}
