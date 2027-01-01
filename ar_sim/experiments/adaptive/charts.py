"""Render the recorded run pairs and the observed cost sweep, without extrapolation."""
from pathlib import Path
import argparse
import matplotlib
matplotlib.use("Agg")
import matplotlib.pyplot as plt
import numpy as np
from analyze import records, key
from run import test

INK="#112f47"
MUTED="#425b70"
RULE="#d9e3ea"
TEAL="#00766c"
RUST="#bb4a29"
VIOLET="#715597"

plt.rcParams.update({"font.family":"DejaVu Sans", "font.size":11,
                     "axes.labelcolor":MUTED, "text.color":INK, "axes.edgecolor":RULE,
                     "xtick.color":MUTED,"ytick.color":MUTED, "axes.spines.top":False,
                     "axes.spines.right":False,"axes.spines.left":False,
                     "axes.spines.bottom":False,"axes.axisbelow":True,
                     "axes.titleweight":"bold","axes.titlelocation":"left",
                     "svg.fonttype":"none","svg.hashsalt":"64fps-stage1"})
def save(fig, name):
    fig.savefig(name,metadata={"Date":None},facecolor="white")
    plt.close(fig)
    # Keep Matplotlib's multiline paths free of trailing spaces in source control.
    name.write_bytes(b"\n".join(line.rstrip() for line in name.read_bytes().splitlines()) + b"\n")

def charts(root):
    r={key(x):x for x in records(root/'runs.csv')}
    stats=list(records(root/'intervals.csv'))
    scores={(x["scenario"],x["comparison"],x["metric"]):x for x in stats}
    fig,axes=plt.subplots(1,2,figsize=(12,5.45))
    fig.subplots_adjust(left=.083,right=.974,top=.73,bottom=.25,wspace=.20)
    fig.text(.035,.91,"What changed on the wearer’s display?",fontsize=19,weight="bold")
    fig.text(.035,.837,"Each dot is one held-out seed. Positive values favor adaptive timing. The bar shows the paired 95% interval.",color=MUTED)
    for ax,(s,title) in zip(axes,[('primary','Original heading model'),('smooth','Continuous heading · exploratory')]):
        row=scores[s,"B1-C","p95_m"]
        g=[r[s,i,"B1",5]['p95_m']-r[s,i,"C",5]['p95_m'] for i in test]
        for j,y in enumerate(g):
            ax.plot(j+1,y,'o',ms=5.6,color=TEAL if y>=0 else RUST)
        ax.axhline(0,color=INK,lw=1.1)
        ax.axhline(.10,color=TEAL,ls='--',lw=1)
        ax.axvline(31.7,color=RULE,lw=1.1)
        ax.plot([34,34],[row['lo'],row['hi']],lw=3,color=INK)
        ax.plot(34,row['gain'],'D',color=INK,ms=7)
        ax.set_xticks([1,5,10,15,20,25,30,34],['1','5','10','15','20','25','30','Avg'])
        ax.set_xlim(-.4,36)
        ax.set_xlabel('Seed number minus 1000')
        ax.grid(axis='y',color=RULE)
        ax.tick_params(length=0,pad=5)
        ax.set_title(title,fontsize=12.5,pad=13)
        ax.text(.5,-.335,f"Mean {row['gain']:+.3f} m    [ {row['lo']:+.3f}, {row['hi']:+.3f} ]",
                ha='center',transform=ax.transAxes,fontsize=11,weight='bold')
        if s=='primary':
            ax.set_ylabel('P95 reduction, B1 − C (m)')
    fig.text(.5,.029,'Dashed line = 0.10 m study threshold. Vertical scales differ. Both panels use the same 30 seeds.',ha='center',color=MUTED,fontsize=9)
    save(fig,root/'paired.svg')

    fig,axes=plt.subplots(1,2,figsize=(12,5.35))
    fig.subplots_adjust(left=.085,right=.97,top=.73,bottom=.24,wspace=.28)
    fig.text(.035,.91,'What did the extra bandwidth buy?',weight='bold',fontsize=19)
    fig.text(.035,.838,'Means over 30 seeds at 2.5, 3 and 3.75 requested reports/s. Lower error is better in both panels.',color=MUTED)
    for ax,(metric,title) in zip(axes,[('p95_m','Integrated display error'),('motion_m','Motion-only error')]):
        for a,label,col,marker in [('B1','Fixed, aligned',INK,'o'),('C','Uncertainty',TEAL,'s'),('D','Discrepancy',VIOLET,'^')]:
            x=[]; y=[]
            for b in [6,5,4]:
                vals=[r['primary',i,a,b] for i in test]
                x.append(np.mean([v['session_bits'] for v in vals])/4.8e6)
                y.append(np.mean([v[metric] for v in vals]))
            ax.plot(x,y,marker=marker,ms=7.5,lw=2,label=f"{a}   {label}",color=col)
        ax.grid(axis='y',color=RULE)
        ax.tick_params(length=0,pad=6)
        ax.set_xlabel('Charged session state per sender (kbit/s)')
        ax.set_ylabel('Mean run P95 (m)')
        ax.set_title(title,pad=12,fontsize=12.5)
    fig.legend(*axes[0].get_legend_handles_labels(),loc='lower center',bbox_to_anchor=(.5,.045),
               frameon=False,ncol=3,fontsize=10)
    fig.text(.5,.025,'Original heading model. Lines connect measured points. Sender-level budgets differ.',ha='center',color=MUTED,fontsize=9)
    save(fig,root/'sweep.svg')

    table={(x['group'],x['index'],x['arm']):x['motion_m']*100
           for x in records(root/'maneuvers.csv')}
    fig,axes=plt.subplots(1,2,figsize=(12,5.1))
    fig.subplots_adjust(left=.11,right=.96,top=.70,bottom=.26,wspace=.38)
    fig.text(.035,.90,'When does moving one report help?',weight='bold',fontsize=19)
    fig.text(.035,.818,'Mean motion-only P95 in the first 500 ms, in centimeters. Lower values are better.',color=MUTED)
    for ax,group,labels,title in [
            (axes[0],'kind',['Stop','Restart','90° cut','Reversal'],'By maneuver'),
            (axes[1],'phase',[f'Slot {i}' for i in range(1,6)],'By first sample after onset')]:
        idx=np.arange(1,len(labels)+1)
        b=np.array([table[group,i,'B1'] for i in idx])
        c=np.array([table[group,i,'C'] for i in idx])
        ax.set_xlim(19,51)
        ax.set_ylim(len(labels)+.55,.45)
        ax.set_yticks(idx,labels)
        ax.set_xticks([20,25,30,35,40,45])
        ax.grid(axis='x',color=RULE)
        ax.hlines(idx,b,c,color='#a3b5c2',lw=2)
        ax.scatter(b,idx,color=INK,s=55,label='B1   Fixed, aligned',zorder=3)
        ax.scatter(c,idx,color=TEAL,s=55,marker='s',label='C   Uncertainty',zorder=3)
        for i,d in zip(idx,b-c):
            ax.text(50.5,i,f'{d:+.1f}',ha='right',va='center',weight='bold',
                    color=TEAL if d>=0 else RUST)
        ax.set_xlabel('Motion-only P95 (cm)')
        ax.set_title(title,pad=12,fontsize=12.5)
        ax.tick_params(length=0,pad=6)
    fig.legend(*axes[0].get_legend_handles_labels(),loc='lower center',bbox_to_anchor=(.5,.061),
               frameon=False,ncol=2,fontsize=10)
    fig.text(.5,.035,'Labels give B1 − C in cm. Positive values favor adaptive timing. Original heading model, 30 paired seeds.',
             ha='center',color=MUTED,fontsize=9)
    save(fig,root/'maneuvers.svg')


if __name__=='__main__':
    p=argparse.ArgumentParser()
    p.add_argument('root',type=Path)
    charts(p.parse_args().root)
