# Changing the voters in a 64-peer AR session

Engineering pilot • 1 January 2027

[Four-page report](Voter_Replacement.pdf) · [Scenario summaries](summary.csv) · [Paired results](paired.csv) · [Field guide](fields.md) · [Checks](checks.txt)

## Decision under study

The previous experiment kept the five voters fixed while electing a new session writer. Here the writer still needs three promises and three acceptances to approve a durable change. The question is whether five voting seats can move between devices while preserving the last retained-marker reservation. A majority of users and a majority of assigned voters are different things. In the partition test the side of 61 has two votes and the other three users hold the remaining three.

Use a guarded change with a saved handoff as the next simulation baseline. Make the transition while the old majority can still answer. If its record cannot be recovered, leave edits pending. Continue live peer traffic where links remain available. Keep manual frame changes separate from elections. These are prototype recommendations. This experiment tests a single contested marker slot, with no coordinate transform, cloud service or real persistent storage.

## Measured results

| Case | Guarded transfer | Guarded with a backup |
| --- | ---: | ---: |
| Coordinator failure during transfer | 0 of 12 completed | 12 of 12 completed |
| Failure with an earlier unannounced grant | 0 of 12 completed | 12 of 12 completed with the original decision |
| Coordinator failure and backup path blocked | 0 of 6 completed | 0 of 6 completed |
| Alternates online 500 ms before the third loss | 12 of 12 completed | 12 of 12 completed |
| Alternates online 500 ms after the third loss | 0 of 12 completed | 0 of 12 completed |

All rows above use a 650 ms voter threshold. The last two rows use the exploratory extension for the backup. Across 138 paired schedules the backup resulted in 24 additional completions. During the 61-versus-3 split, direct replacement granted the same slot twice in 12 of 12 trials. The guarded variants preserved the smaller group's decision in all 12 paired trials. The community must decide whether vesting such authority in a small group fits its governance requirements.

The 500 ms voter threshold is a candidate for the next prototype with the original 200 ms batching delay and the separate 650 ms writer silence timer. With a backup, it resolved 24 of 24 rapid-loss trials versus 1 of 24 at 650 ms on new schedules. It also changed membership unnecessarily after 2 of 24 brief splits versus none at 650 ms. The matching intact runs made no changes. The comparison used only two fixed fault shapes. No timer is established as optimal.

## Evidence and reproduction

The experiments run inside a separate C++ build from the [Rev. 9 simulator source](https://github.com/105thODay/Projects/tree/e7ac42328af09167de1a407f76168378d7395918/ar_sim). Repository access is required to rebuild. No source checkout is needed to verify the supplied results and regenerate the tables. Run these commands from the extracted study folder using Python 3.10 or later with assertions enabled.

~~~sh
python3 analyze.py
python3 verify.py
~~~

For a fresh run use a working copy of the study. The following commands overwrite trial outputs in that copy. Use Linux, Bash, g++ with C++17 support and Python 3.10+. The original compiler was g++ 14.2. The build checks 25 base files against source.sha256 after normalizing line endings. The three .inc files contain the entire extension, including the earlier pre-vote design. No previous study archive is required.

~~~sh
export AR=/absolute/path/to/Projects/ar_sim
export WORKERS=8
python3 build.py "$AR"
python3 run.py pilot
python3 run.py main
python3 run.py timing
mkdir -p archived_trials
mv extension.csv sweep.csv validation.csv intact.csv archived_trials/
python3 extend.py
python3 sweep.py
python3 validation.py
python3 intact.py
python3 analyze.py
python3 verify.py
~~~

Use `python3 resume.py main timing` to continue from a complete CSV prefix if a run stops. The first 180 main rows were preserved on resumption of the archived study. The extension, sweep, validation and intact scripts accept complete existing prefixes. Set aside those four CSVs to rerun them. Report generation is optional and requires ReportLab and the local font paths in report.py. The report text and regression expectations refer to this edition of the data.

## Sample design

The main and timing plans are in design.txt and run.py, with digests in design.sha256. A development pass of 39 cases exposed the interrupted-transfer failure. A second pilot of 52 cases exercised the final version. Both use seed 7200 and are excluded from all comparisons. Only the final pilot is needed to reproduce the reported results. Its 52 compact traces are in traces/. The 39 earlier traces, inputs and variant are in exploratory/ for provenance.

| Sample | Trials | Definition |
| --- | ---: | --- |
| main.csv | 444 | Twelve paired schedules for seven stresses and six for the other nine scenarios. Fixed, direct and guarded rules are tested except that no_copy has guarded and backup only. Backup also runs on staggered, interrupted and saved_grant. |
| timing.csv | 48 | Guarded transfer at 350 ms and 950 ms on the brief split and race, 12 schedules each. |
| extension.csv | 102 | After reviewing early outcomes, run backup on the remaining 96 guarded main schedules and add six 650 ms brief-split trials. See extension.txt and extension.sha256. |
| sweep.csv | 120 | Exploratory 400 through 600 ms thresholds in 50 ms increments for both timing cases on the original 12 schedules. See sweep.txt. |
| validation.csv | 96 | New schedules 7213 through 7236. Compare backup at 500 and 650 ms on both timing cases. See validation.txt. |
| intact.csv | 48 | Explanatory check after validation with the same 24 workloads and no split. See intact.txt. |
| pilot.csv | 52 | Final development pilot only. |
| exploratory/pilot.csv | 39 | Earlier development build, superseded by the final pilot. |

The first 714 comparison trials reuse 12 workloads, seeds 7201 through 7212. The 96 validation runs reuse 24 separate workloads. The same 24 workloads supply 48 intact controls. These 858 trials exclude both pilots. The six-schedule diagnostics use 7201 through 7206. Scenario comparisons use the same input workload and original physical writer per seed. Delays are indexed by the send event, so outputs can change queue timing. These are descriptive stress tests. Counts across repeated workloads do not estimate a field failure rate. Matched summaries in summary.csv combine the main, timing, extension and sweep runs by policy, case and timer. Never add matched rows to the underlying samples. Validation and intact controls have their own rows.

## Protocol

Each logical ID selects a particular device for one run. The physical mapping rotates with the seed. The original voters are peers 0 through 4 in five different cells. Each potential replacement, peer 8 through 12, is in the same cell as its corresponding voter. This preserves cell diversity when individuals leave. It cannot replace an entire unreachable cell. Peer 0 is the initial writer. Peer 1 coordinates the one permitted roster change. In the backup variant peer 2 can complete that specific change. A peer can serve in more than one role. The eight cells do not require cell leaders.

- **Existing election.** Heartbeats are due every 200 ms. Peer 1 may pre-vote after 650 ms without a heartbeat. Subsequent ranks wait another 120 ms each. An earlier candidate can defer later probes by 320 ms. Three eligible supporters within 240 ms permit a formal vote. The higher term must obtain three promises, with any highest accepted value carried forward. Three acceptances choose the slot. Three acknowledgments allow the writer to confirm it. Reports distinguish the two events.
- **Suspicion.** Each original voter advertises presence every 200 ms. Starting after 1 s, peer 1 can form a single proposed list once the oldest other voter's last report is at least the threshold plus 200 ms old. It replaces every other voter whose last report is at least the threshold old. The threshold is 650 ms except in the timing sweep. The extra 200 ms batches related suspicions. The election threshold always stays at 650 ms. A timer does not convey a vote.
- **Fixed.** These peers keep the original voter list and can still elect a replacement writer. They send the same original presence messages for a matched control.
- **Direct.** Peer 1 obtains at least three readiness responses from the incoming roster, including every replacement. It then activates that roster with an empty acceptance history. This deliberately weak comparison skips old consent and state transfer. Local knowledge of a previously learned decision is retained. Its failures cannot be attributed to either omission alone.
- **Guarded.** After the same readiness check, each responding original voter irrevocably refuses future proposals under the old list and returns its last accepted term and value. Peer 1 collects at least three such responses, chooses the value with the highest accepted term if one exists, and sends the resulting snapshot to the proposed list. At least three incoming voters, including every replacement, must acknowledge storing that snapshot. Peer 1 then activates the list. The new configuration starts at a distinct term range, installs the transferred value if present and starts a fresh election. Resending the activation is idempotent. Missing old or new responses can block progress.
- **Backup.** In the guarded install phase peer 1 also sends peer 2 the approved mask, carried value and identities of the original voters that stopped accepting edits. Peer 2 checks that the mask of signers contains three original voters. It trusts the report. After 650 ms without a presence report from peer 1, peer 2 can resume that exact transfer, collecting fresh incoming storage replies. It cannot approve an alternate voter list. There is no confirmation to peer 1 that this copy arrived. Loss of every handoff copy is an intentional negative test.

One trusted proposer can issue only one change. The model holds an immutable approval in memory and assumes honest participants. It does not handle competing proposals, a second rotation, loss of stored data on restart, or a coordinator that fails before it can send the backup a complete record. The new voter set stops sending the dedicated presence messages after activation, and the activator repeats the bulletin every 200 ms for the remainder of the run. Byte totals therefore describe one short trial. Do not extrapolate them as steady-state overhead.

## Scenarios

Each trial lasts seven seconds. Peer 17 submits request A for the final free slot. Peer 0 can submit competing request B for that same slot. The first fault is at 1.5 s. A arrives 120–179 ms after the secondary fault or, when there is none, after 3 s. For hidden_two and hidden_three the reference time is 1.8 s. Timings below are absolute. An authority stop disables the service only. The 64 devices continue to offer background traffic.

| Scenario | Event schedule |
| --- | --- |
| intact | No stop or link cut. |
| staggered | Voters 3 and 4 stop at 1.5 s. Writer 0 stops at 3 s. |
| two_out | Only 3 and 4 stop. |
| three_out | Voters 0, 3 and 4 stop simultaneously. |
| split | All traffic between {0, 3, 4} and the other 61 is cut from 1.5 to 4 s. B and A are requested at the same nominal time. |
| hidden_three | B granted before the fault. All three initial witnesses 0, 3 and 4 stop. |
| hidden_two | B granted before the fault. Only 0 and 3 stop, leaving witness 4. |
| interrupted | 3 and 4 stop. Drop transmitted INSTALL messages until coordinator 1 stops at 2.5 s. |
| late_join | Staggered loss with alternates 11 and 12 joining the authority service at 3.5 s. |
| loss | Staggered loss with 5% synthetic per-recipient erasure on authority traffic after 1.5 s. |
| brief | The same split as above lasts 390 ms. There is no request B. |
| race | Staggered loss with the writer stopping at 2.21 s, only 710 ms after the first stops. |
| absent | Only 3 and 4 stop. Alternates 11 and 12 never join. |
| early_join | Same as late_join, except the alternates join at 2.5 s. |
| saved_grant | Interrupted transfer with an earlier grant B. Writer 0 survives, but its announcements of B remain suppressed. |
| no_copy | Interrupted transfer with all copies of the approved handoff to peer 2 dropped. |

In each hidden-decision test B is submitted at 1.05 s. Acceptance traffic to voters 1 and 2 is suppressed before the fault. The writer cannot announce B before the fault. Thus only the writer has learned the outcome, while three voters have accepted it. The tests deliberately distinguish who knows the value from who can recover it.

## Network and costs

The separate Rev. 9 build uses 64 peers, eight cells, one serialized collision-free 20 Mbit/s channel, sender opportunities at 90 Hz, 15 Hz cell state, 3 Hz session state, 5 Hz summaries and the lean CoT background codec. Urgent inputs are session-wide with three copies. The per-sender rolling cap is 200,000 bits including 86,184 reserved for urgent events and 32,000 for repairs. The input interval is [1, 6) s. The model retains the channel queue across partitions. These are synthetic links and modeled display allowances. No mesh radios, Rust API, GNSS, headset, cloud path or disk were tested.

The authority messages compete for sender budget, encoding time and the channel. Their payloads are simulator metadata with assumed complete frame sizes. The cost in bytes is 112 for request, 96 heartbeat, 112 prepare, 112 promise, 128 accept, 96 acknowledgment, 88 refusal, 96 pre-vote probe, 88 support, 80 presence, 112 invitation, 96 readiness, 112 close request, 112 closed reply, 128 install, 96 stored reply, 128 activation and 144 backup handoff. Calls to the same device cost no transmitted bytes. Captured counts measure transmissions. The experiment does not serialize the administrative protocol or verify independent evidence for each vote.

## Research context and remaining tests

The design draws on [Lamport, Malkhi and Zhou, Reconfiguring a State Machine](https://lamport.azurewebsites.net/pubs/reconfiguration-tutorial.pdf) and [Ongaro and Ousterhout, In Search of an Understandable Consensus Algorithm, §6](https://raft.github.io/raft.pdf). This study uses a pause for one reserved slot. It does not implement the full logs or reconfiguration protocols in those papers. Its results cannot establish correctness for general replicated state machines.

The next tests should cover acknowledged transfer to multiple backups, loss of the sole proposer before approval, overlapping membership changes, a full retained-object log, genuine device joins and departures, real radio loss and the authority to change the geographic anchor. Preserve the last confirmed frame while there is no quorum. Measure user-visible edit availability separately from the 100 ms urgent path.

