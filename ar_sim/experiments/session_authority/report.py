"""Typeset the fixed pilot edition after verifying the bundled data."""
from pathlib import Path
import csv, statistics as st,os
from reportlab.pdfgen.canvas import Canvas
from reportlab.lib.colors import HexColor as H
from reportlab.pdfbase import pdfmetrics as fm
from reportlab.pdfbase.ttfonts import TTFont
from reportlab.lib.utils import simpleSplit
root=Path(os.getenv('PILOT_FONTS','/usr/share/fonts/truetype/artifacts'))
for f,p in [('R','ibm-plex-sans/IBMPlexSans_400Regular.ttf'),('B','ibm-plex-sans/IBMPlexSans_700Bold.ttf'),('M','merriweather/Merriweather_700Bold.ttf')]:
    fm.registerFont(TTFont(f,str(root/p)))
rows=list(csv.DictReader(open('summary.csv')))
table={(x['study'],x['scenario'],x['policy']):x for x in rows}
paired=list(csv.DictReader(open('paired_minus_control.csv')))
assert len(rows)==36 and len(paired)==840
def S(s,p,k,stage='primary'): return float(table[stage,s,p][k])
pol=['writer','council','roster']
labels=['One writer','5 of 8 representatives','33 of 64 peers']
rec='complete_evidence'
held='one_report_withheld'
def delta(p,study='primary'):
    vals=[float(x['session_age_p95_ms']) for x in paired if x['study']==study and x['scenario']=='four_four' and x['policy']==p]
    return st.median(vals)
paper='Session_Authority_Pilot.pdf'
c=Canvas(paper,pagesize=(612,792),pageCompression=1)
c.setTitle("Session authority in a 64-peer AR network")
c.setAuthor("Spatial networking engineering study")
ink='#102C42'; muted='#425C70'; teal='#006F67'; gold='#A64D16'; light='#EDF4F5'; line='#C6D4DC'; white='#FFFFFF'; blue='#365F9B'
def box(x,y,w,h,col):
    c.setFillColor(H(col)); c.rect(x,792-y-h,w,h,stroke=0,fill=1)
def text(x,y,s,sz=10,font='R',col=ink,anchor='left'):
    c.setFillColor(H(col)); c.setFont(font,sz)
    fn={'left':c.drawString,'right':c.drawRightString,'center':c.drawCentredString}[anchor]
    fn(x,792-y,str(s))
def para(x,y,s,width=520,sz=10.8,lead=15,font='R',col=muted):
    lines=simpleSplit(s,font,sz,width)
    for t in lines:
        text(x,y,t,sz,font,col); y+=lead
    return y
def rule(y,x=46,w=520):
    box(x,y,w,.75,line)
def start(i,tag,title):
    text(46,39,'SPATIAL NETWORKING     /     ENGINEERING PILOT',9,'B',teal)
    text(566,39,tag,9,'B',muted,'right')
    rule(51)
    text(46,91,title,22,'M')
    rule(742)
    text(46,760,'64 PEERS    /    8 MULTICAST CELLS                                      31 DEC 2026',8.5,'B',muted)
    text(566,760,f'{i}   /   3',9,'B',teal,'right')
def heading(y,s): text(46,y,s,14.5,'B')
def grid(y,head,data,widths,rh=28,size=10.2,colors=False):
    assert sum(widths)==520
    for i,row in enumerate([head]+data):
        top=y+i*rh
        if i==0:box(46,top,520,rh,ink)
        elif i%2==1:box(46,top,520,rh,light)
        x=46
        for j,t in enumerate(row):
            col=white if not i else ink
            if i and j and colors:
                col=teal if t.startswith('A ') else (blue if t.startswith('B ') else gold)
            font='B' if i==0 or j==0 or colors else 'R'
            sz=size if i else min(9.6,size)
            if fm.stringWidth(t,font,sz)>widths[j]-11: raise ValueError(t)
            text(x+8 if not j else x+widths[j]/2,top+rh*.5+3.4,t,sz,font,col,'left' if not j else 'center')
            x+=widths[j]
    rule(y+rh*(len(data)+1))
def panel(y,title,s,h):
    box(46,y,520,h,'#E7F4F1');box(46,y,3,h,teal)
    text(61,y+21,title,11,'B',teal)
    assert para(61,y+39,s,492,10.5,14,'R',ink)<y+h+8
def link(x,y,title,path):
    text(x,y,title,10,'B',teal)
    c.linkURL('https://github.com/105thODay/Projects/'+path,(x,792-y-3,x+fm.stringWidth(title,'B',10),792-y+11),relative=0,thickness=0)
start(1,'01    /    DECISIONS','Who can grant the last marker slot?')
assert para(46,119,'An AR session has 49 retained items and room for one more. If the radio network splits, which group can allocate the last slot, and when will all 64 peers know the outcome?',520,12,17,'R',ink)<168
panel(167,'Keep the eight multicast cells independent of administrative decisions.',
      'For the prototype, use one authorized session writer if edits can wait during isolation. The writer used the fewest administrative bits in the intact trials. If the other 63 peers must keep editing, test quorum recovery before selecting a voting design.',87)
heading(286,'Which request committed before reconnection?')
para(46,305,'Each row shows the result in all 30 trials. A and B identify the side that submitted the request. The split lasted two seconds. Both sides submitted unless the row specifies a single request.',520,10.4,14)
grid(337,['Network and requests','One writer','5 of 8 reps','33 of 64 peers'],[
['63 vs. isolated writer  ·  A only','Waited','A (63)','A (63)'],
['32 vs. 32  ·  one request per side','B (32)','No grant','No grant'],
['32 vs. 32  ·  A only, writer on B','Waited','Waited','Waited'],
['40 vs. 24  ·  writer on B','B (24)','A (40)','A (40)'],
['31 vs. 33  ·  writer on B','B (33)','A (31)','B (33)'],
['31 vs. 33  ·  writer on A','A (31)','A (31)','B (33)']],[211,97,98,114],25,10.2,True)
para(46,530,'“Waited” means the request committed after reconnection. “No grant” means neither request committed by the seven-second cutoff. Parentheses give the number of peers on the winning side.',520,9.7,13)
heading(583,'Five representatives can speak for 31 of 64 people')
para(46,605,'In the uneven split, A held five representative seats. B held 33 participants. The two majorities therefore authorized different requests. Moving the writer before the fault reversed only the single-writer outcome. A council is a choice to give each cell one vote, even when its members become separated.',520,10.8,15)
rule(669)
para(46,690,'Across 720 primary authority trials, the models recorded 660 grants and no conflicting grants. In the remaining 60 trials, both requests stayed pending. An unresolved operation is a service failure even when the capacity limit holds.',520,10.6,14,'B',ink)
c.showPage()
start(2,'02    /    COST AND RECOVERY','The cost of waiting for agreement')
para(46,117,'With one request on an intact network, the writer decided first. The requester still had to hear back. Median requester latency was within 2 ms across all three designs.',520,11.4,16,'R',ink)
def fmt(p,k):
    return f"{S('intact_single',p,k):.1f} ms"
grid(157,['Intact network','Decision','Requester','All 64','Admin bits'],[
    [label,fmt(p,'decision_ms_median'),fmt(p,'A_response_ms_median'),fmt(p,'converged_ms_median'),f"{S('intact_single',p,'admin_bits_median'):,.0f}"] for p,label in zip(pol,labels)
    ],[167,83,87,80,103],26)
para(46,278,'Medians over 30 runs. Timing starts at the request. Bits include requests, votes and repeated decision notices across the whole seven-second run. The notices dominate the writer’s cost.',520,9.7,13)
heading(328,'Why a second request changed recovery')
para(46,349,'With one request, both voting designs completed after the link returned. With two requests, every voter had already backed its own side. The original rule let voters repeat their first vote indefinitely. Neither side could gain another vote.',520,10.7,14.5)
para(46,403,'A follow-up let one proposer collect the original votes. Only a complete record of an exact tie permitted a second round for a predetermined candidate. Both designs then converged in 30 of 30 runs. Withholding one voter’s report blocked all 30 attempts in each design.',520,10.7,14.5)
grid(450,['Tie recovery with all reports','Median','95th percentile','Median admin bits'],[
    [lab,f"{S('four_four',p,'heal_ms_median',rec):.0f} ms",f"{S('four_four',p,'heal_ms_p95',rec):,.0f} ms",f"{S('four_four',p,'admin_bits_median',rec):,.0f}"] for p,lab in zip(pol[1:],labels[1:])],[176,91,114,139],24)
para(46,539,'Recovery time runs from reconnection until all 64 know the grant. A missing report was suppressed only for the recovery procedure. The underlying participant continued sending other traffic.',520,9.7,13)
heading(590,'Retries also affected position freshness')
para(46,612,'During the unresolved 32–32 race, full-roster voting spent a median 1.019 Mbit on administration. Session position age rose in 28 of 30 paired runs. With one recovery report withheld, it rose in all 30.',520,10.5,14)
for j,(title,d) in enumerate([('One writer',delta('writer')),('Council',delta('council')),('Full roster',delta('roster')),('Roster, one report withheld',delta('roster',held))]):
    y=651+16*j
    text(46,y,title,9.6,'B')
    box(193,y-7,302,7,light);box(193,y-7,d*3.02,7,teal if j<3 else gold)
    text(561,y,'+'+f'{d:.1f} ms',9.8,'B',ink,'right')
para(46,724,'Median paired change in each run’s 95th-percentile session position age versus no administrative traffic.',520,9.4,12)
c.showPage()
start(3,'03    /    METHODS AND LIMITS','What the simulator establishes')
para(46,118,'The experiment added session decisions to a separate build of the Rev. 9 C++ simulator. It exercised the existing traffic scheduler, link model, repair mechanism and sender budget. The test modeled a slot reservation. It did not run the Rust library.',520,11.3,16,'R',ink)
heading(191,'Traffic continued inside connected groups')
para(46,212,'Across the 720 primary authority runs, all 10,421,784 urgent sender–recipient obligations on continuously connected paths met the modeled 100 ms deadline. The largest score was 67.86 ms. Peak sender load reached 164,840 bits in a rolling second against the 200,000-bit limit.',520,10.7,14.8)
para(46,272,'Of 4,846,392 obligations between peers on opposite sides of a cut, 2,082,214 missed the deadline across the full runs. All were eventually applied. These totals reuse 30 schedules across treatments. Actual radio reliability remains unmeasured.',520,10.7,14.8)
heading(348,'How the comparison was run')
def block(y,a,b):
    text(46,y,a,10.4,'B',teal)
    end=para(169,y,b,397,10.2,13.5)
    return end
block(370,'Design','Eight scenarios × 30 seeds × three authority rules, plus 240 matched controls without requests and 120 exploratory recovery runs. Each trial lasted 7 s. The cut, when present, ran from 1.5 to 3.5 s.')
rule(413)
block(431,'Direct publication','64 peers in eight cells. Each peer offered 15 Hz cell state, 3 Hz session state and 5 Hz summaries. Urgent events used three send opportunities at 90 Hz. No cell leader relayed motion or events.')
rule(475)
block(493,'Channel','One collision-free 20 Mbit/s shared channel, 0–14 ms latency draws and 1 ms propagation. A partition dropped traffic crossing the cut. The link otherwise had no random erasures. Admin packet sizes were assumed.')
rule(539)
block(557,'Decision rule','One fixed writer or one vote per voter for the first candidate seen. A proposer needed 5 or 33 votes. No automatic takeover. The recovery test used a trusted coordinator and a fixed tie preference for A.')
panel(606,'The next integration test should exercise the retained-item limit.',
      'Begin two Rust peers at 49 items. Let both pass the local placement check before either receives the other create. Require one grant, an explicit rejection for the losing request and identical retained sets after reconnect. Then repeat with a restart before the decision notice.',86)
link(46,715,'Rev. 9 reference (e7ac423)','tree/e7ac42328af09167de1a407f76168378d7395918/ar_sim')
link(212,715,'Rust session code (62b9cb5)','blob/62b9cb5bde3587e6dcfa383a63edb8dd31fec7ac/ar_sim_rs/crates/ar_net/src/session.rs')
text(566,715,'Source links require project access.',9,'R',muted,'right')
c.showPage()
c.save()
