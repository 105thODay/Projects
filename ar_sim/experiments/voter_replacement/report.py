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
paper='Voter_Replacement.pdf'
c=Canvas(paper,pagesize=(612,792),pageCompression=1)
c.setTitle("Replacing voters in a 64-peer AR session")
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
    assert fm.stringWidth(title,'M',21)<521
    text(46,91,title,21,'M')
    rule(742)
    text(46,760,'64 PEERS    /    8 MULTICAST CELLS                                      01 JAN 2027',8.5,'B',muted)
    text(566,760,f'{i}   /   4',9,'B',teal,'right')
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
from analyze import data
summary={(d['sample'],d['scenario'],d['policy'],d['guard_ms']):d for d in data('summary.csv')}
def get(sc,pol='backup',ms=650,sample='matched'):return summary[sample,sc,pol,ms]
def frac(d,k='completed'):return f"{d[k]} / {d['n']}"
def pair(sc,k,pol='guarded'):
    return [frac(get(sc,p),k) for p in [pol,'backup']]
def body(y,s,sz=10.7,lead=15,col=muted,font='R',stop=741):
    bottom=para(46,y,s,520,sz,lead,font,col)
    assert bottom-lead<stop,(bottom,s[:25])
def intro(s):body(119,s,11.55,16,ink,stop=161)
start(1,'01    /    DECISION','Replacing voters in a 64-peer AR session')
intro('The session can elect a new writer when one leaves. What happens when the devices that authorize the writer also leave? We tested whether a new group could take over without allocating the same marker slot twice.')
panel(177,'Prototype recommendation     /     Keep three votes out of five',
      'Have three original voters stop accepting edits under the old list and report their latest records. Copy that approved handoff to a backup. Require three incoming voters, including every replacement, to store the decision before switching lists.',88)
heading(298,'What changed when the handoff had a backup?')
body(319,'The table counts trials in which every live service agreed on the final marker decision with no conflicting grant by seven seconds. Both columns use the same 650 ms voter timer and the same schedules.',10.4,14,stop=350)
cases=[('Two voters leave, then the writer','staggered'),('Coordinator stops during transfer','interrupted'),('Same failure with an earlier hidden grant','saved_grant'),('Coordinator stops, backup path blocked','no_copy'),('Alternates join before the third loss','early_join'),('Alternates join after the third loss','late_join')]
grid(355,['Scenario','Guarded transfer','With backup'],[[name,*pair(sc,'completed')] for name,sc in cases],[286,123,111],24,10)
body(540,'The backup completed 24 additional cases across 138 paired trials. All other completion outcomes matched. The early and late join rows use the follow-up sample for the backup. The first four rows use the main trial.',9.8,13.5,stop=575)
heading(600,'A backup cannot create missing votes')
body(622,'If the third original voter disappears before approval, two remaining voters cannot authorize the change. The session leaves the edit pending. If approval already exists and the backup has it, another peer can complete that same transfer.',10.7,14.5,stop=663)
rule(674)
body(696,'Across 594 trials of the guarded designs, 449 completed and 145 remained unresolved. We observed no conflicting decisions. The model covers one roster change and one marker slot.',10.6,15,ink,'B')
c.showPage()
start(2,'02    /    MECHANISM','Who can authorize the next voter list?')
intro('Five cells each supply a voter and an alternate. The other three cells have no assigned votes. All 64 peers stay eligible to become writer. The eight cells continue to publish live data directly.')
steps=[
 ('Check readiness','Peer 1 proposes one list. At least three incoming voters must answer, including every new voter. If the alternates are absent, the original list can still operate while three voters remain.'),
 ('Close the old list','Three original voters refuse further edits on the old list and report their last accepted record. The coordinator takes the value from the highest accepted term, if any.'),
 ('Copy the approval','Peer 2 receives the proposed list, the carried value and the identities of the original voters that approved it. After losing contact with peer 1 it may finish only that change.'),
 ('Activate and elect','Three incoming voters, including every replacement, record the snapshot. The coordinator announces the list. Peers run a new election and require three votes for a durable edit.')]
for j,(name,desc) in enumerate(steps):
    y=187+64*j
    box(46,y-13,23,23,teal if j!=2 else blue)
    text(57.5,y+3,str(j+1),11,'B',white,'center')
    text(80,y+2,name,10.7,'B')
    assert para(204,y,desc,362,10.25,13.2)<=y+53
    rule(y+47)
heading(455,'What if 61 people can reach only two original voters?')
body(477,'The writer and two other voters form the smaller group. They still hold three of five votes. Both groups ask for the last marker slot. The split lasts 2.5 seconds. Each row covers 12 paired schedules.',10.6,14.5,stop=508)
legs=[]
for pol,name in [('fixed','Fixed voter list'),('direct','Immediate replacement'),('guarded','Guarded transfer'),('backup','Guarded with backup')]:
    d=get('split',pol)
    legs.append([name,frac(d,'grants_conflict'),frac(d,'leader_agreement'),frac(d)])
grid(516,['Policy','Double grants','One final leader','Agreed outcome'],legs,[179,106,119,116],23.8,10.1)
body(659,'All 12 immediate replacements ended with a single leader even though both sides had granted the slot. Final leader agreement alone would have hidden every conflict. The three users granted the slot. The guarded policies kept their decision after reconnection.',10.7,14.7,ink,'B')
body(718,'Even one seat change allows six disjoint pairs among 100 possible old and new three-voter majorities.',9.65,12)
c.showPage()
start(3,'03    /    TIMING','How quickly should a voter be replaced?')
intro('Keep the writer election timeout at 650 ms. Vary only the voter suspicion threshold. The coordinator waits another 200 ms to group missing reports before proposing replacements.')
heading(181,'Two pressures on the same timer')
body(202,'In the rapid-loss test, two voters stop and the writer stops 710 ms later. A successful run resolves the edit. In the brief split, a 390 ms link outage ends with everyone still present. Any voter change is unnecessary.',10.5,14.5,stop=237)
text(46,253,'GUARDED TRANSFER     /     12 ORIGINAL SCHEDULES',9.2,'B',teal)
for j,(lab,col) in enumerate([('Rapid losses resolved',teal),('Unnecessary changes',gold)]):
    text([236,451][j],276,lab,10.1,'B',col,'center')
for j,t in enumerate((350,400,450,500,550,600,650,950)):
    y=297+j*22
    if t==500:box(46,y-14,520,21,'#E7F4F1')
    text(56,y,str(t)+' ms',10.3,'B')
    for start_x,count,col in [(144,get('race','guarded',t)['completed'],teal),(354,get('brief','guarded',t)['activated'],gold)]:
        for k in range(12):box(start_x+12*k,y-8,10,9,col if k<count else '#DDE6E9')
        text(start_x+151,y,f'{count} / 12',9.5,'B',col)
rule(465)
heading(493,'A second test on 24 previously unused schedules')
body(514,'We compared 500 and 650 ms with the backup enabled. Each schedule ran under both fault patterns. A further control kept all links intact. The fault timing stayed the same as in the first test.',10.5,14,stop=543)
grid(550,['Threshold','Rapid losses resolved','Brief split changes','Intact changes'],
 [[f'{t} ms',frac(get('race','backup',t,'validation')),frac(get('brief','backup',t,'validation'),'activated'),frac(get('intact','backup',t,'intact'),'activated')] for t in (500,650)],[100,159,146,115],25,10.4)
body(651,'The 500 ms setting preserved editing in all 24 rapid-loss trials. Users learned the result a median 675 ms after the request. Two short splits triggered unnecessary voter changes. Keep 500 ms as a test candidate until longer outages and different traffic loads are measured.',10.8,15,ink,'B')
c.showPage()
start(4,'04    /    EVIDENCE','What a successful handoff costs')
intro('After the coordinator fails, the backup must collect confirmations, announce the new voter list and wait for a writer to take office. An edit can be confirmed only after that election.')
heading(184,'Recovery after the coordinator stopped')
metrics=[('Backup resumes','resume_ms_med'),('New list activated','activated_ms_med'),('New writer confirms slot','new_grant_ms_med'),('All live services agree','all_live_ms_med')]
grid(203,['Median elapsed time','New request','Earlier hidden grant'],
    [[name,*[f"{get(sc)[k]-1000:,.0f} ms" for sc in ('interrupted','saved_grant')]] for name,k in metrics],[213,133,174],24.2,10.2)
body(345,'Each column uses 12 schedules. Times start at the coordinator failure at 2.5 s. The old writer remains online in the hidden-grant test, but its announcements are suppressed. The backup preserves the earlier decision in all 12 cases.',9.85,13.5,stop=382)
heading(409,'Live traffic during the trial')
body(430,'Across all 858 comparison runs, none of 18,344,409 urgent deliveries between peers on the same side missed the modeled 100 ms target. Of 422,283 deliveries between opposite sides, 85,241 missed it. Both counts span the full runs, including time outside outages.',10.6,14.5,stop=475)
body(491,'The busiest sender reached 161,144 bits in one rolling second against a cap of 200,000. In the staggered departure case, median session-wide administrative traffic over seven seconds was 104,032 bits for guarded transfer and 105,152 bits with a backup.',10.6,14.5,stop=538)
heading(560,'How far the evidence extends')
body(581,'The C++ study used 36 workload schedules, a single-hop 20 Mbit/s model, trusted peers, assumed frame sizes and in-memory records. Authority services stopped or joined while background traffic continued. We excluded 91 development runs. Physical radios, the Rust API and complete device departures remain untested.',10.4,14,stop=636)
body(652,'Next, require acknowledgment of the backup copy. Test loss of the proposer before approval, consecutive roster changes and recovery of a multi-entry log before allowing changes to the shared geographic frame.',10.4,14.2,ink,'B',stop=701)
rule(703)
text(46,722,'Background',9,'B')
for x,title,url in [(111,'Lamport et al., Reconfiguring a State Machine (2010)','https://lamport.azurewebsites.net/pubs/reconfiguration-tutorial.pdf'),(354,'Ongaro and Ousterhout, Raft, §6 (2014)','https://raft.github.io/raft.pdf')]:
    text(x,722,title,8.8,'R',teal)
    c.linkURL(url,(x,66,x+fm.stringWidth(title,'R',8.8),80),relative=0,thickness=0)
c.showPage();c.save()

