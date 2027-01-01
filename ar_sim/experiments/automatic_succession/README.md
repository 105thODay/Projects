# Automatic succession for a 64-peer AR session

This experiment adds leader selection, a term number and recovery of one retained-marker reservation to the C++ simulator used in the session authority pilot. The simulated protocol runs inside a separate build. This overlay leaves the reference C++ simulator and the Rust API unchanged.

[Results report](Automatic_Succession.pdf) · [Summary](summary.csv) · [Main trials](primary.csv) · [Timeout comparison](sensitivity.csv) · [Pre-vote trial](prevote/followup.csv) · [Paired changes](paired.csv) · [Placement counts](placement.csv)

## Question

A 64-person session has 49 retained items and one remaining slot. Peer 0 is the initial session writer. If the writer stops responding, who can take over, how quickly can a new edit be confirmed, and can a second claimant overwrite a decision that had already been granted? These are different tests. A leader may be elected and still be unable to commit a change. A temporarily disconnected leader may still believe it holds authority.

No election changes the coordinate origin or assigns a live-data relay. The session keeps eight multicast cells of eight peers. Movement and urgent traffic stay peer-published. Logical IDs 0 through 63 define the study order. The experiment does not rank devices by capability. To distribute voters, the first eight logical IDs are in different cells. A seeded permutation rotates the physical participants. Candidate 1 has the first opportunity, then 2 through 63 at 120 ms intervals, then the original writer. The seven-second trial cannot exercise the complete order. At a 650 ms base timeout the last ordinary candidate would have to wait 8.09 s after the last accepted heartbeat.

## Prototype recommendation

Use a 200 ms heartbeat and a 650 ms silence timer. Let the next ranked peer poll for support before it requests a new term. Require three of five voters to promise a term, then three to record an edit. If three are unreachable, keep the last confirmed world frame, leave new durable edits pending and continue sending live data among reachable peers. Selecting a new writer does not authorize a coordinate change. The frame policy is a design recommendation. The trial exercised one marker slot.

| Five-voter treatment | Median to grant after failure | P95 | Elections during 30 brief heartbeat outages |
| --- | ---: | ---: | ---: |
| 350 ms | 323 ms | 343 ms | 30 |
| 650 ms | 625 ms | 657 ms | 7 |
| 650 ms plus preliminary poll and deferral | 657 ms | 691 ms | 1 |
| 950 ms | 926 ms | 967 ms | 0 |

The first backup took over in 30/30 ordinary stop trials with the poll. Where the first two services stopped together, the second backup did so in 10/10, with a 792 ms median to grant. Requiring a majority to record the edit prevented conflicting grants in the tested schedules, including the cases with two simultaneous claims to leadership. Election-only voting produced conflicting grants in 30/30 primary isolation trials.

A five-voter group can allow 31 players to edit while the other 33 wait. If the larger group must control edits, use the 33-of-64 rule and accept that a 32–32 split pauses writes. This larger voter set used 132,992 median authority bits per seven-second stop trial, versus 34,816 with three of five under the same direct election policy. Only the five-voter model was tested with a preliminary poll.

## Reproduction

To recheck archived evidence, run the commands below from its root with Python 3.10 or later. Leave assertions enabled. No simulator build is required for this step.

~~~sh
python3 analyze.py
python3 verify.py
~~~

To generate the trial data from scratch, obtain the [Rev. 9 simulator source](https://github.com/105thODay/Projects/tree/e7ac42328af09167de1a407f76168378d7395918/ar_sim). Access to the project may be required. The 25 base files matched the source used by the [previous session-authority study](https://github.com/105thODay/Projects/tree/214d4dd239ae8f9e58d315b30b4421a0dc213d93/ar_sim/experiments/session_authority). Use Linux, Bash and g++ with C++17 support. The pilot used g++ 14.2. Start with a fresh copy of the study as the commands below replace the saved measurements there.

~~~sh
export AR=/absolute/path/to/Projects/ar_sim
export WORKERS=8
python3 build.py "$AR"
python3 run.py pilot
python3 run.py primary
python3 run.py sensitivity
(
  cd prevote
  python3 extend.py
  python3 build.py "$AR"
  python3 run.py followup
)
python3 analyze.py
python3 verify.py
~~~

The build normalizes CRLF and checks the source file digests in source.sha256 before creating a separate build directory. It inserts the study code from the three .inc files and compiles the result. The analytic and codec self-checks run with the experiment disabled. The pre-vote extension generates an independent variant in its own directory. The baseline build is reused for the timer comparisons. Only the report formatter needs ReportLab and the fonts identified in report.py. The supplied narrative reflects the original measurement set.

## Workload and protocol

Each run lasts seven seconds with live inputs in [1, 6) seconds. The main fault starts at 1.5 s. Partitions heal at 4 s. Single-hop delivery uses the Rev. 9 collision-free 20 Mbit/s medium, 0–14 ms time-indexed delay draws, 1 ms propagation, 250 µs each for encoding and decoding, and a 90 Hz sender opportunity. The trial reuses 15 Hz cell state, 3 Hz session state, 5 Hz summaries, lean CoT for background traffic, 100% session-wide urgent events, three copies, repairs and alignment. The network continues to serialize traffic from both sides of a cut. The model captures no spatial reuse or RF behavior. The sender ledger caps a rolling second at 200,000 bits, with 86,184 bits held for urgent traffic and 32,000 for repairs. Incremental authority traffic uses the ordinary control budget after urgent copies and previously admitted control, before replaceable state.

Administrative messages carry simulator metadata and assumed charged sizes. The requester sends 112 bytes, a heartbeat with decision costs 96, a prepare and promise each cost 112, acceptance costs 128, an acknowledgment costs 96 and a lower-term refusal costs 88. Exploratory probes cost 96 and support replies cost 88. Responses travel by unicast. Control proposals, heartbeats and requests use multicast. Local calls within a peer require no emission. The sender coalesces pending messages by type and destination. A queued message can wait for budget and some obsolete messages are canceled. Owners attempt heartbeats every 200 ms or after deciding, with retries for outstanding requests, prepares and proposals every 250 ms, rounded to the next send opportunity. The main timer is 650 ms from local heartbeat receipt, with the rank delay above. Observing a higher term also delays the next campaign. A heartbeat from a lower term is ignored.

| Policy in CSV | How a replacement takes office | What can confirm the edit |
| --- | --- | --- |
| fixed | No automatic replacement | Original writer alone |
| timeout | First eligible timer expires | Local writer alone |
| election_only | 3 of 5 promises | Local writer alone, with no replicated record |
| quorum5 | 3 of 5 promises | 3 of 5 acceptances |
| quorum8 | 5 of 8 promises | 5 of 8 acceptances |
| quorum64 | 33 of 64 promises | 33 of 64 acceptances |

The full rules use a fixed voter set. Voters are the first 5, 8 or 64 logical IDs, including the incumbent. A candidate can be outside that set. The incumbent starts in term 64. A new candidate chooses a higher ballot number whose remainder modulo 64 is its ID. A voter promises to refuse older terms and includes its most recently accepted term and value in the reply. A successful candidate must carry forward the value from the highest accepted term in its replies if present, even if the old writer never announced it. It can otherwise select the first locally observed request. The writer confirms only after distinct acknowledgments reach a majority. The first majority to accept already chooses the slot value, even if the writer never collects enough replies to announce it. The observer tracks both events. Reconfirmation of the same value is allowed. A different chosen or granted value counts as conflict. Timeouts and majority election alone grant local edits only in the deliberately weak controls.

This is a one-slot experiment based on the prepare and acceptance phases described in Leslie Lamport, [Paxos Made Simple](https://lamport.azurewebsites.net/pubs/paxos-simple.pdf), 2001, sections 2.2–2.5. The heartbeat policy, load, fault shapes and election timers are study choices. The model assumes trusted peers, stable voter state, unique terms, serialized local actions and honest replies. Receivers trust a leader's announcement. No storage delay, packet authentication or independent certificate validation is implemented. A full log, reconfiguration, compaction, clocks on real devices and multiple concurrent administrative domains remain open.

## Faults and counterexamples

Peer 9 submits A 120–179 ms after fault onset, depending on seed. B is submitted locally at peer 0. For competing partition requests, the two arrive at the same simulated instant. Cut membership applies to every traffic class and uses the transmission start time. The simulation keeps the device's live traffic running during an authority-service stop. Thus a stop tests control-service failure on a loaded network. An isolation test covers a whole device's links in both directions while the writer process keeps running.

| Scenario | Treatment | Seeds per model |
| --- | --- | ---: |
| intact | No outage, one edit | 10 |
| stop | Peer 0's authority service stops for the rest of the run | 30 |
| isolated | 63 peers vs. incumbent, competing edits | 30 |
| even | Four whole cells vs. four, competing edits | 10 |
| A33 | Side A has 33 people but only 2 of 5 and 3 of 8 voters | 10 |
| A31 | Side A has 31 people with 3 of 5 and 5 of 8 voters | 10 |
| hidden | B arrives locally at 1.05 s. Its decision announcement is suppressed until 0 stops. A then competes. | 30 |
| brief | Drop only heartbeat deliveries for 390 ms starting at 1.5 s. The writer stays up. | 30 |
| two_stops | Both 0 and the first successor stop at 1.5 s | 10 |
| loss | Stop peer 0 and apply a modeled 5% per-recipient erasure to authority messages from 1.5 s | 10 |
| restart | Stop 0, then restart its authority service at 4 s with its prior term and accepted pair. It rejoins as a follower except in the fixed control. | 10 |

The pilot uses seed 6101. Every comparison excludes it. The 960 main trials use seeds 6102–6131 in the four longer rows and 6102–6111 otherwise. All rows include fixed and the three fully replicated rules. Stop, isolated, even and hidden also include the two weak takeover controls. No result treats repeated uses of the same 30 schedules as independent observations. See design.txt, design.sha256 and run.py for the plan preserved before launching the primary matrix.

The 120 sensitivity trials reuse the stop and brief schedules with a 350 or 950 ms timeout and five voters. The 140 exploratory trials use the same five voters with a 650 ms base timeout and a preliminary poll. This follow-up was designed after observing a minority's campaigns. A voter replies only when it is overdue for a heartbeat, is neither active nor campaigning, and the proposed term is higher. The poll changes no promised term. A candidate needs three replies including its eligible self within 240 ms. It polls again after 250 ms. A reachable earlier candidate defers lower-priority probes for 320 ms. Only then does an ordinary prepare change terms. These trials cover the same first ten seeds except intact, plus the remaining 20 stop and brief schedules. The extension includes both preliminary polling and priority deferral. The measured effect belongs to their combination.

## Interpreting the measurements

- Election and replacement grant times start at 1.5 s. The first writer's grant, first majority choice and A input are absolute milliseconds. The timing for A to learn an answer begins at the request. When B wins, A learns its own rejection. A claim and the right to make a durable grant are different. The primary reserved slot is a separate logical resource. The simulator does not synchronize a real marker database.
- A trial can have multiple successions. Overlap means a new leader took office while another still considered itself active. Convergence requires the same value at every live service, compatibility with the first grant and no observed conflict. Leader agreement checks the final leader ID independently. The 4 s checkpoint precedes reconnection. A missing measurement is −1 in raw timings and blank for a summary with no eligible observations.
- Urgent scores use input to receiver publication plus 30 ms display allowance and 1 ms uncertainty. Stable obligations are all input–recipient pairs on the same side across a run. Cross obligations are opposite-side pairs over the whole run, even before and after the cut. The reference age metric samples four points per interval of a replaced session state. It omits open holds. Neither measure uses physical displays.
- The exact placement calculation fixes the incumbent on B with one seat. It counts the ways to place the remaining seats among the other 63 peers, equivalently to select a uniformly random side A of the given size. The separate whole-cell calculation enumerates all sets of intact cells excluding the writer’s cell. These counts describe availability of a majority under specified splits. They do not predict real mobility.
- The quorum-intersection table counts ordered pairs of majorities by overlap. This checks a necessary static property of the fixed voter set. Protocol behavior under restart or a changed voter set needs separate verification.

See [fields.md](fields.md) for columns and [checks.txt](checks.txt) for the validation summary. The included example traces are from the excluded pilot. Each EVENT record contains the simulated time in milliseconds, event name, logical peer, term and value. In a chosen event, the peer is the voter completing the majority. The first term denotes the incumbent. The following RESULT row aggregates the run.
