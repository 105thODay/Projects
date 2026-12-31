// Additional observables for post-hoc replays. No changes to the primary decision rule.
namespace study {
struct Audit {
    bool enabled=std::getenv("AUDIT")!=nullptr;
    bool wrapped=std::getenv("WRAP_YAW")!=nullptr;
    std::ofstream yaw,viewers;
    double worstYaw[64]={},worstHorizontal[64]={};
    long count[64]={};
    Audit() {
        if(enabled) {
            yaw.open("yaw.csv");
            yaw<<"tick,viewer,peer,sample,fix,observed,published,residual\n";
            viewers.open("viewers.csv");
            viewers<<"viewer,p95_m,max_yaw_deg,max_translation_m,large_innovations\n";
        }
    }
    double innovation(int viewer,int peer,SimTime t,SimTime sample,SimTime fix,
                      double observed,double published) {
        double d=observed-published;
        if(enabled && fabs(d)>1) {
            ++count[viewer];
            yaw<<t<<','<<viewer<<','<<peer<<','<<sample<<','<<fix<<','<<observed<<','
               <<published<<','<<d<<'\n';
        }
        return wrapped ? std::remainder(d,6.283185307179586) : d;
    }
    void observe(int id,SimTime t,const double* err) {
        if(!enabled || t<5*second || t>=65*second) return;
        worstYaw[id]=std::max(worstYaw[id],fabs(err[3])*57.295779513);
        worstHorizontal[id]=std::max(worstHorizontal[id],std::hypot(err[0],err[1]));
    }
};
inline Audit audit;
}
