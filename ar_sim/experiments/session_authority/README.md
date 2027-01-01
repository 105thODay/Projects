# Session authority in a 64-peer AR network

Engineering pilot · 31 December 2026

[Pilot report](Session_Authority_Pilot.pdf) · [Summary](summary.csv) · [Primary runs](runs.csv) · [Recovery runs](recovery/runs.csv) · [Paired effects](paired_minus_control.csv)

**A single writer was the least expensive option for an intact session.** Isolating that member delayed the request from the 63-peer group until reconnection. Both voting models continued to authorize a request in that case. When a 32–32 split produced competing requests, each voting model stalled in all 30 trials. The exploratory second round resolved those ties only when every voter supplied its first-round choice.

| Policy | Median time to grant | Median time until all 64 knew | Median administrative bits |
| --- | ---: | ---: | ---: |
| One writer | 13.2 ms | 28.3 ms | 25,216 |
| 5 of 8 representatives | 29.6 ms | 44.1 ms | 30,400 |
| 33 of 64 peers | 27.7 ms | 44.3 ms | 72,640 |

These medians cover 30 paired trials with one request and an intact network. Bits include all administrative emissions over seven seconds. The single-writer prototype assumes that administrative changes can wait when the writer is unreachable. All three designs allow direct peer publication without cell relays.

## What ran

The simulator applies a simulated link cut to all classes of traffic. New administrative messages enter the same Rev. 9 rolling budget, encoder schedule, radio queue, multicast delivery and receive event loop as ordinary messages. The existing simulator encodes live traffic with its lean CoT codec. The study assigns fixed sizes to administrative packets and carries their meaning as simulator metadata. This tests traffic competition and an abstract grant protocol. The experiment used no Rust calls, cryptographic checks, real radios, cloud hops or headset displays.

The contested resource is the right to allocate the last slot in a retained set. The simulation starts the slot empty with the other 49 already reserved. It represents the 50th slot by one immutable winning request identifier. Routine events on the simulator's live path are background traffic independent of this resource. The experiment does not place 49 actual objects in a Rust store, integrate the ordinary marker stream into that count or compare complete retained-object digests. A losing requester infers rejection when it learns the other candidate won. It receives no immediate denial on timeout.

## Reproduce the results

From the repository root, use Python 3.10 or later with assertions enabled to check all 1,080 archived runs and regenerate the summary and paired tables. The analysis requires only the Python standard library.

~~~sh
cd ar_sim/experiments/session_authority
python3 analyze.py
~~~

For a fresh simulation, use Linux, Bash and a C++17 compiler named g++. The original run used g++ 14.2.0. The build checks the 25 reference inputs listed in [source.sha256](source.sha256) against [Rev. 9 at e7ac423](https://github.com/105thODay/Projects/tree/e7ac42328af09167de1a407f76168378d7395918/ar_sim) and patches only a dedicated build copy. The parent branch at 62b9cb5 has identical inputs.

Run these commands from the experiment directory above. Each full run replaces that directory’s results and example logs. Use a clean checkout to compare against the saved observations.

~~~sh
export AR="$(cd ../.. && pwd)"
python3 build.py "$AR"
WORKERS=8 python3 run.py
(
  cd recovery
  python3 extend.py
  python3 build.py "$AR"
  WORKERS=6 python3 run.py
)
python3 analyze.py
~~~

The build verifies the base files after normalizing CRLF, copies them into a separate build directory and inserts the experiment at specific source locations. It also runs the reference analytic and codec self-checks. For a short check use python3 run.py --smoke in either build directory's parent. This writes smoke.csv for seed 5001 and does not overwrite runs.csv. The full main grid repeats all 32 first-seed combinations. The 120 follow-ups reuse the same 30 seeds as the main grid.

The supplied PDF is a fixed edition. Rebuilding it is optional. Its tables and graph read the CSV files. Its interpretation is written for the original experiment. Run python3 report.py with ReportLab 4.4.10 installed and PILOT_FONTS pointing to a directory containing the IBM Plex Sans and Merriweather TTFs named in report.py. A changed protocol needs a new interpretation.

## Experiment design

The main matrix has 30 paired schedules (5001–5030), eight scenarios and four policies. One policy sends no administrative traffic. That gives 720 authority runs and 240 controls. The two recovery conditions add 120 runs for 1,080 total. The candidate designs had 840 active trials. The only independent schedule unit for descriptive comparisons is the seed. Repetitions across arms, controls and the writer-location sensitivity are intentionally paired. Some controls and the two voting arms in the writer-location sensitivity are identical apart from labels. The analysis verifies those equivalences. Counts are trial counts. They do not estimate the incidence of these faults in the field.

| Scenario | Group A | Group B | Request pattern |
| --- | --- | --- | --- |
| intact_single | Intact network | Same network | A only |
| isolated_writer | 63 peers, 7 representatives | Writer, also a representative | A only |
| four_four | 32 peers, 4 representatives | 32 peers, 4 representatives and writer | Both |
| five_three | 40 peers, 5 representatives | 24 peers, 3 representatives and writer | Both |
| split_writer_B | 31 peers, 5 representatives | 33 peers, 3 representatives and writer | Both |
| split_writer_A | 31 peers, 5 representatives and writer | 33 peers, 3 representatives | Both |
| intact_race | Intact network | Same network | Both |
| four_four_single | 32 peers, 4 representatives | 32 peers, 4 representatives and writer | A only |

All runs last 7 s. Live inputs start after a 1 s warm-up and stop at 6 s. Cuts suppress all transmissions across the boundary whose starts lie in [1.5, 3.5) s. The isolated writer still runs and retains state. The process remains alive during isolation. The seven-second cutoff leaves 3.5 s to recover. Trial k starts both applicable requests together at 1,750,000 + (13,849 k modulo 220,000) microseconds, k = seed − 5001. There is no knowledge of the healing instant in the administrative protocol. Only link availability and scoring use that instant.

A seeded permutation changes physical role assignments while preserving eight consecutive physical IDs per cell. Logical representatives are 0, 8, …, 56. The writer is 56 except in split_writer_A, where it is 0. Logical applicants are 1 and 57. Neither applicant is a designated representative or writer. The isolated role rotates across 30 physical IDs. The same member is isolated for each policy at a given seed. Side A of the 31–33 fault consists of IDs 0–29 and 32. Intact trials have nominal labels for tracking request identities. The 31–33 sensitivity changes the preassigned writer before the run. It does not transfer authority during a fault.

## Modeled communication

- One collision-free, single-hop medium serializes traffic at 20 Mbit/s even across partitions. There is no spatial reuse. Radio readiness uses uniform 0–14 ms draws indexed by seed, sender, operation, session flag and encoding completion tick. A changed sending time can change the delay. Per-sender ordering, 250 µs encode and decode services, 1 ms propagation and the shared queue remain active. No random loss is added beyond the cuts. Intact multicast arrivals are highly correlated.
- The 64 owners send directly. Offered rates are 15 Hz cell state, 3 Hz session state and 5 Hz control summaries. The reference alignment and repair mechanisms are enabled. All urgent events are session-wide, with three copies and 90 Hz send opportunities. The 100 ms score uses application publication time minus input time plus 30 ms display allowance and 1 ms uncertainty.
- The rolling 200,000-bit sender ceiling holds 86,184 bits for urgent traffic and 32,000 for repairs. Ordinary state and control, including the experiment, share the remaining 81,816 bits. Authority work goes after the node's own urgent copies and previously admitted control, before replaceable state. The admission queue coalesces identical pending messages. It retries at send opportunities and drops obsolete unsent messages after learning a decision.
- Assumed charged sizes are 128 bytes per request, 96 per vote and 144 per decision notice, inclusive of overhead. Each multicast counts once. Votes go directly to the relevant applicant. A voter counts its own proposal locally where applicable. A pending applicant retries at the next send opportunity at least 250 ms after its previous attempt. A publisher sends its notice at commitment or its next opportunity and refreshes at the same cadence through the end of the run. No measured administrative wire format, signature size or field radio framing is implied. Repeating a decision even on an intact channel strongly affects the cost. Acknowledged or piggybacked notices would change it.

## Authority and the follow-up

One writer grants the first request it sees. It cannot be replaced by a timeout. In the voting models, each voter records its first request for the single slot and can repeat only that choice. A proposer commits on receiving 5 of 8 or 33 of 64 distinct votes. These sets stay fixed across the outage. The simulator checks the publisher and counts both commits and conflicting learned results. The model assumes trustworthy nodes and intact memory. No protocol for epochs, multi-entry logs, changing membership, replay, stable storage or a crashed proposer is included.

The original rule cannot resolve an exact tie. A follow-up was designed after seeing that failure. It uses only the four_four race. A is the predetermined recovery coordinator and tie winner. After A learns of the other proposal it collects both sets of first-round votes. It must see every voter accounted for with an exact 4–4 or 32–32 split. It then asks the voters for a second, separate majority for A. The trusted retry carries modeled voter bitmaps. The voters accept the coordinator's assertion. There is no independent wire-level verification. The simulator checks the evidence, round separation and vote count. Neither side can have a first-round majority if the recorded first-round tie is complete and truthful.

The additional messages cost 96 bytes each for collection, evidence and second votes, and 160 for a retry. With mode 2, logical voter 56 withholds only its recovery evidence. It still participates in the first round and sends ordinary traffic. The negative test demonstrates dependence on every report. A system that must tolerate a missing voter needs a protocol for safe recovery by quorum, durable terms and committed history. These two recovery conditions are exploratory and reuse the same schedules. They do not qualify a production consensus protocol.

## Reading the files

- **runs.csv** contains 960 main trials. **recovery/runs.csv** contains 120 follow-ups. **summary.csv** has 36 groups with 30 rows each in the underlying data. **paired_minus_control.csv** gives the corresponding differences against the no-request control for each of the 840 active trials.
- **analyze.py** verifies coverage, pairing, the vote counts, emissions, budgets, reachability and outcome accounting. It also demonstrates an abstract two-replica negative control. Two distinct creates that each pass a local 49-of-50 check produce 51 retained IDs on union. Test this interleaving against [the Rust placement and receipt paths](https://github.com/105thODay/Projects/blob/62b9cb5bde3587e6dcfa383a63edb8dd31fec7ac/ar_sim_rs/crates/ar_net/src/session.rs). The example makes no claim about observed Rust behavior.
- **authority_decl.inc**, **authority_core.inc** and **authority_output.inc** implement the study. **build.py** inserts the code. **run.py** defines the workloads. **recovery/extend.py** generates the recovery variant from the main files. **source.sha256** identifies required reference files. **example_logs** directories retain all first-seed output, including configuration and the RESULT record. The stock header refers to the background traffic. The authority traffic uses the fixed costs above.
- **analytic.log**, **codec.log** and **checks.log** document verification. The stock codec microbenchmarks depend on the host. The paper's CPU, handoff, join, cell swap, origin revision, persistent restart, multihop and federation questions remain open.

## Field definitions

Times ending in _ms use milliseconds. An unavailable timing is −1 in individual rows and empty when no eligible values exist in the summary. The summary uses the ordinary median and nearest-rank 95th percentile over eligible observations. A timing for a decision is conditional on it occurring. Never substitute zero for an unfinished trial. The summary's admin_bits_per_grant divides all group control bits, including retry costs, by grants. In zero-grant groups it is blank.

| Field | Meaning |
| --- | --- |
| input_id | Rolling fingerprint of simulated input times and directed recipient identities. Checks that the demand is paired. Packet schedules may differ. |
| winner | 0 for no grant, 1 for A, 2 for B. The conflict indicator separately records conflicting decisions or learned grants. |
| at_ms, committed_by_3500, at_3500 | Absolute request time, whether commitment preceded 3.5 s, and peers who learned the decision before 3.5 s. The intact trials use the same checkpoint. |
| decision_ms, A_response_ms, B_response_ms | Request to authority commitment, then separately request to each applicant learning the result. The voting proposer can know its own decision immediately. |
| component_ms, converged_ms, heal_ms | Request to the last learner in the component at decision, request to the last of 64, and reconnection to the last of 64. None represents a complete marker payload or full map synchronization. |
| locks_A, locks_B, reports_A, reports_B, acks | Final first-round choices, recovery evidence received by A, and second-round votes received by A. The last three apply only in recovery trials. |
| accepted, rejected, pending, deferred | Applicant outcomes at 7 s. Deferred is a separate count of applicants without a response at 3.5 s and overlaps the final categories. |
| admin_bits, peak_admin_bits, peak_peer_bits | Total study-specific sender bits across all participants for the run, largest per-peer administrative charge in a rolling second, and largest all-class per-peer charge in a rolling second. |
| admission_waits, cancelled | Blocked send opportunities and queued messages removed after learning a grant. Neither counts unique failed user requests. |
| stable, cross, post | Urgent input–recipient obligations over the whole run for same-side paths and opposite-side paths, then an overlapping group starting at or after 3.5 s. All intact paths are stable. A stable_window input starts during the two-second fault interval or its intact equivalent. |
| *_miss, cross_unapplied | Failure of the complete 100 ms score, and cross-side obligations with no application by 7 s. Later repairs cannot turn a miss into a deadline success. |
| session_age_p95_ms | The Rev. 9 session age samples use four points per interval for a replaced session state. This excludes open-ended holds and is not a uniformly time-weighted score. The paired effect is the median of per-seed differences in the p95s. |
| avatar_near_p95_m, avatar_far_p95_m | Horizontal extrapolation error at accepted state arrival using Rev. 9 near/far classification. No actual display sampling or optical timing took place. |

The experiment addresses one contested administrative decision at fixed membership. The outcome cannot establish correctness for every session operation.
