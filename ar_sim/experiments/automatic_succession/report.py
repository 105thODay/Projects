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
paper='Automatic_Succession.pdf'
c=Canvas(paper,pagesize=(612,792),pageCompression=1)
c.setTitle("Automatic session leader succession in a 64-peer AR network")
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
r=data('primary.csv');follow=data('prevote/followup.csv')
s={(d['study'],d['scenario'],d['policy'],d['timeout_ms']):d for d in data('summary.csv')}
def row(sc,pol='quorum5',stage='primary',timer=650):
    return s[stage,sc,pol,timer]
def pick(sc,p,k):return row(sc,p)[k]
def frac(x,k):return str(x[k])+' / '+str(x['n'])
def fmt(x,k):return '—' if x[k]=='' else f"{float(x[k]):,.0f}"
def label(i):return ['3 of 5','5 of 8','33 of 64'][i]
pols=['quorum5','quorum8','quorum64']
full=[x for x in r if x['arm_id'] in (3,4,5)]
assert len(full)==570 and not any(d['conflict'] for d in full)
start(1,'01    /    DECISION','Automatic session leader succession')
para(46,118,'Any of the 64 peers can take a turn as session writer. The eight cells keep publishing live state directly. The challenge is to prevent conflicting edits when the old writer can still reach part of the network.',520,11.6,16,'R',ink)
panel(176,'Prototype candidate     /     One writer, five voters, three confirmations',
      'Choose five voters from five different cells. After 650 ms of silence, the first available candidate polls the voters. Require three promises to change leaders and three recorded acceptances for each durable edit. A handover leaves the coordinate origin unchanged.',86)
heading(292,'What happened when the writer stopped?')
para(46,312,'The initial writer’s authority service stopped at 1.5 s. An edit arrived 123–179 ms later. Each row uses the same 30 schedules. Times start at failure. This first comparison omits the preliminary poll.',520,10.4,14)
rows=[]
for pol,lab in zip(['fixed','timeout','election_only']+pols,['Fixed writer','Timeout only','Election only']+[label(i)+' at both steps' for i in range(3)]):
    d=row('stop',pol)
    rows.append([lab,frac(d,'new_grants'),fmt(d,'election_ms_med'),fmt(d,'replacement_grant_ms_med'),fmt(d,'admin_bits_med')])
grid(350,['Policy','New grants','Election (ms)','Grant (ms)','Admin bits'],rows,[154,85,95,88,98],23,10)
para(46,527,'Medians over the full seven-second trial for traffic and over completed operations for time. A dash means no successor. The fixed writer left the request pending. The two unilateral controls failed under partitions.',520,9.6,13)
heading(585,'An election alone did not protect the edit')
para(46,606,'When the original writer was isolated, timeout-only takeover and election-only takeover each produced incompatible grants in all 30 trials. Requiring a majority to record the edit prevented that outcome in the tested cases.',520,10.8,15)
rule(662)
para(46,685,f'In all {len(full)} main trials that required a majority at both steps, live peers agreed on the final writer and slot value. No conflicting grants occurred. These results cover one slot and a fixed roster.',520,10.8,15,'B',ink)
c.showPage()
start(2,'02    /    MECHANISM','How a successor earns authority')
para(46,118,'Suppose two users each want to place the fiftieth marker. One can still reach the old writer. The other can reach a majority of voters. Both requests must compete for one durable slot.',520,11.5,16,'R',ink)
steps=[
('Detect silence','The writer sends a heartbeat every 200 ms. Peer 1 can act after 650 ms of silence. Later peers wait another 120 ms per rank. The follow-up adds a poll before the formal vote.'),
('Collect promises','A candidate proposes a higher-numbered term. Each voter records its promise to reject older terms and returns its highest accepted term and slot value. Three of five promises allow the candidate to take office.'),
('Recover or propose','If any reply contains a prior acceptance, the candidate carries forward the highest-term value. Otherwise it can propose a new request. Three matching acceptances choose the value.'),
('Publish the result','After the writer receives the acknowledgments, it announces the decision in its heartbeat. An isolated writer steps down on seeing a higher term. A second leader can exist briefly without a second grant.')]
for j,(name,body) in enumerate(steps):
    y=174+68*j
    box(46,y-13,23,23,teal if j!=2 else blue)
    text(57.5,y+3,str(j+1),11,'B',white,'center')
    text(80,y+2,name,10.6,'B')
    end=para(207,y,body,359,10.2,13.5)
    if end>y+57:print('step height',j,end-y)
    rule(y+52)
heading(465,'A decision can survive even if the announcement never arrives')
para(46,486,'In this example the old writer confirmed request B locally and then stopped. Only that writer had learned the result. Voters still held their acceptance records. The successor recovered B despite a competing request A.',520,10.4,14)
grid(535,['Elapsed time','Event in excluded pilot seed 6101'],[
['−412 ms','The original writer confirms B. Its announcement is suppressed.'],
['0 ms','The authority service stops. Peer 9 asks for A 120 ms later.'],
['+491 ms','Peer 1 takes office with B in its promise replies.'],
['+524 ms','Peer 1 reconfirms B. The last slot remains allocated once.']],[110,410],21,9.8)
para(46,666,'The three replicated rules preserved B in 90 of 90 trials. Voting only at election time let A win a second grant in 30 of 30. In a separate test, when both the writer and its first backup stopped, the second backup took over in all 30 trials.',520,10.5,14,'B',ink)
c.showPage()
start(3,'03    /    PARTITIONS','Who can keep editing during a split?')
para(46,117,'A is the group without the original writer. B contains the writer. Each side submits a different request. The table shows which side secured the slot before the link returned at 4 s.',520,11.3,16,'R',ink)
cells=[]
for case,title in [('isolated','63 vs. 1'),('even','32 vs. 32'),('A33','33 vs. 31'),('A31','31 vs. 33')]:
    def side(p):
        d=row(case,p)
        if not d['chosen_by_4000']:return 'Waited'
        if d['chosen_by_4000']==d['n'] and d['A_won']==d['n']:return 'A won'
        if d['chosen_by_4000']==d['n'] and d['B_won']==d['n']:return 'B won'
        return 'Mixed'
    votes=next(z['voters_A'] for z in r if z['scenario']==case and z['policy']=='quorum5')
    cells.append([title,f'{votes} of 5',*[side(p) for p in pols]])
grid(167,['Peers A vs. B','A’s seats (5)','3 of 5','5 of 8','33 of 64'],cells,[123,91,100,99,107],26)
para(46,315,'The isolation case used 30 paired schedules. Each other row used ten. “Waited” means no choice until reconnection. In the 33-person group, A held three of the eight seats. In the 31-person group, it held five.',520,9.9,13.5)
panel(366,'A smaller voting group changes who has authority.',
      'If A contains 33 uniformly selected peers and the incumbent stays on B, A would hold a majority of the five voters in only 34.35% of possible placements. All-peer voting always gives those 33 the numerical majority. This is a count of hypothetical placements.',87)
heading(486,'Can a minority displace a healthy writer?')
para(46,507,'In the 32–32 and 33–31 tests above, B held three of five votes and could still commit. A kept trying to elect a replacement. Its higher terms reached the incumbent when the link returned.',520,10.7,14.5)
base=[row(k) for k in ('even','A33')]
pv=[row(k,stage='prevote') for k in ('even','A33')]
grid(551,['Five-voter policy','Writer retained','Median bits, 32–32','Median bits, 33–31'],[
 [lab,str(sum(x['incumbent_retained'] for x in g))+' / 20',*[fmt(x,'admin_bits_med') for x in g]]
 for lab,g in [('Direct campaign',base),('Preliminary poll',pv)]],[137,107,138,138],25,10.1)
g=row('stop',stage='prevote')
para(46,651,f'In the follow-up, candidates first checked whether enough voters were ready to change leaders. Lower-ranked candidates also deferred to earlier ones. In 30 writer-stop trials, this combination produced a median time to a new grant of {fmt(g,"replacement_grant_ms_med")} ms. The follow-up reused the original schedules.',520,10.7,15)
c.showPage()
start(4,'04    /    TIMING AND LIMITS','How long should the backup wait?')
para(46,118,'A shorter timeout restores editing sooner after a real failure. To measure unnecessary elections, we ran a separate test with a healthy writer and a 390 ms gap in heartbeat delivery.',520,11.3,16,'R',ink)
table=[]
for stage,timer,name in [('sensitivity',350,'350 ms'),('primary',650,'650 ms'),('prevote',650,'650 ms + poll'),('sensitivity',950,'950 ms')]:
    stop=row('stop',stage=stage,timer=timer)
    brief=row('brief',stage=stage,timer=timer)
    table.append([name,fmt(stop,'replacement_grant_ms_med'),fmt(stop,'replacement_grant_ms_p95'),frac(brief,'elected'),fmt(stop,'admin_bits_med')])
grid(167,['Five voters','Median (ms)','P95 (ms)','False changes','Admin bits'],table,[123,93,82,123,99],25,10.3)
para(46,310,'Times run from failure to the first confirmed grant. Traffic covers the full seven seconds. False changes count heartbeat outages that triggered an election. Each scenario used 30 schedules.',520,9.7,13)
para(46,347,'Start with 650 ms and a preliminary poll. It added 33 ms to the median recovery time and avoided six of seven unnecessary elections. A 950 ms timeout avoided all seven but took longer to recover.',520,10.3,13,'B',teal)
heading(391,'What happened to live updates?')
allstable=sum(x['stable'] for x in full); misses=sum(x['stable_miss'] for x in full)
xmiss=sum(x['cross_miss'] for x in full); owed=sum(x['cross'] for x in full)
para(46,412,f'In the 570 primary replicated runs, {misses:,} of {allstable:,} urgent deliveries on continuously connected paths missed the 100 ms target. Across pairs on opposite sides of a cut, {xmiss:,} of {owed:,} missed it over the full runs. The peak sender charge reached {max(x["peak_peer_bits"] for x in full):,} bits in a rolling second against a limit of 200,000.',520,10.7,14.5)
heading(484,'What remains untested')
para(46,506,'The study ran inside a separate C++ build of the 64-peer simulator. A service stop left live traffic running. An isolation cut all radio paths to that device. The single-hop channel serialized frames at 20 Mbit/s. The sender budget included assumed administrative packet sizes.',520,10.5,14.5)
para(46,566,'The simulator assumed trusted peers and retained voter records. It did not run the Rust API, physical radios or storage hardware. Before deploying, test a durable multi-entry log, loss of voter state, membership changes and manual coordinate-frame changes.',520,10.5,14.5)
rule(629)
para(46,650,'Study design    /    960 main trials, 120 timer variants and 140 exploratory pre-vote trials. A separate 66-run pilot informed the design. The comparisons reuse 30 schedules, with ten schedules for diagnostic cases. Counts describe simulated outcomes.',520,9.9,13,'B',muted)
text(46,713,'Protocol background',9.5,'B',ink)
text(155,713,'L. Lamport, Paxos Made Simple (2001), §§ 2.2–2.5',9.5,'R',teal)
c.linkURL('https://lamport.azurewebsites.net/pubs/paxos-simple.pdf',(154,76,405,92),relative=0,thickness=0)
c.showPage();c.save()
