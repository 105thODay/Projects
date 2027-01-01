# Evidence guide

The study records a row per seven-second trial. All times are modeled. A missing raw time is −1 and a missing summary statistic is blank. ID −1 means no such peer or no unique final writer. IDs are logical unless labelled physical. A marker value of 0 means unknown, 1 means request A and 2 means request B.

## Result tables

- **summary.csv** contains counts for each sample, case, policy and voter timer. The matched rows recombine the main, timing, extension and sweep samples by condition. They duplicate those inputs. Use validation and intact separately. Each outcome is either completed, conflicting or unresolved. A completed trial has no conflict and every live authority service has learned the original grant at the end. A conflict remains a failure even if the peers later agree on a leader. An unresolved trial has no observed conflict but lacks consistent completion by seven seconds.
- **paired.csv** is the treatment minus the named reference for the same seed and case. Backup is compared with guarded transfer and both can also be compared with fixed when available. Timing comparisons refer to the same policy at 650 ms. Some rows therefore contribute to more than one comparison. Timing differences require observations on both sides. A reduction in raw response time alone can hide an inconsistent grant.
- **majorities.csv** enumerates every ordered pair of old and new majorities of three for two five-person committees. The number of replaced seats ranges from zero to five. The script cross-checks the disjoint count by a separate combinatorial calculation. Counts describe possibilities, without probabilities.
- **checks.txt** is the concatenated standard output of analyze.py and verify.py. **replay.log** records an exact 12-row comparison using a separate fresh build. Run python3 replay.py after building to repeat it.
- **traces/** contains the 52 final development trials on seed 7200. Each EVENT line has absolute milliseconds, event, logical peer, term or roster mask, and value or count. A chosen event names the third accepting voter. The RESULT line is the aggregated numeric row. The earlier exploratory folder is separate. It uses its own frozen sources and fewer fields. Its A timing can be negative when the requester learned an answer before the scheduled request.

## Raw columns

| Columns | Meaning |
| --- | --- |
| scenario, policy, seed, case_id, arm_id | Scenario name, treatment, workload, integer case and policy from run.py. |
| timeout_ms, guard_ms | Writer silence interval and voter suspicion threshold. The latter also has a 200 ms batching delay based on the oldest report. |
| input_id, writer_physical, ask_ms | Fingerprint of background obligations, physical identity of peer 0, nominal absolute time of A. |
| A_size, voters_A | Count of people and original votes on the side of A. If no cut, these are 64 and 5. |
| alive, active, agree_leader, final_leader | Services still running, claimed writers, services naming the sole active writer, and that writer's ID at the end. A writer may have insufficient votes. |
| attempts, elections, start_ms, election_ms, first_replacement | Formal campaign and election counts, timing of first campaign and election from 1.5 s, identity of first successor across both configurations. |
| preemptions, dual_claim, old_stepdown, stale_messages | Campaigns or writers displaced by a higher term, simultaneous claim observed on election, original writer displaced by higher term, and older term messages rejected. Installing a list resets writer state separately. |
| leaders_at_4000, learned_at_4000, elected_before_4000, first_grant_by_4000 | Active writers and live services with knowledge at the 4 s checkpoint, first replacement before then, and the first grant value at the checkpoint. For the 390 ms case the cut ends at 1.89 s. |
| first_grant_ms, first_writer, first_value | Absolute time, writer and value of the first local grant after collecting acknowledgments. |
| first_chosen, first_chosen_ms | Earliest value accepted by a voter majority and its absolute acceptance time. |
| replacement_grant_ms, incumbent_granted | Time from 1.5 s to a grant by any writer other than peer 0, and whether peer 0 ever granted. |
| grant_at_fault, learned_at_fault, recovered | Value granted by 1.5 s, count of services then knowing the answer, and whether a successor confirmed that value. A successor can also announce an already learned decision without another grant. |
| A_learn_ms, A_by_4000, A_value, old_value | Time from request A to its peer learning a result, whether it knew by 4 s and final values at peers 17 and 0. Zero delay if known before the request. A value of B means A loses. |
| conflict, grants_conflict, learned, disagree, converged, all_live_ms | Any incompatible choice, grant or learned decision, distinct incompatible grants alone, live peers informed, count differing from first grant, completion flag, and last live learner time relative to 1.5 s if completed. |
| old_return_ms | Unused legacy restart field, always −1. |
| mask, driver_phase | Proposed voter list as a bit mask with bit j representing peer j. Peer 1’s final phase is 0 idle, 1 readiness, 2 old closure, 3 installation or 4 activation. Peer 2 may activate while peer 1 remains at phase 3. |
| begin_ms, ready_ms, sealed_ms, stored_ms, activated_ms | Time from 1.5 s to the first list proposal, readiness, collection of the original closure records, collection of new storage confirmations, and first local activation. An in-flight response can arrive after a service has stopped. |
| after_poll_ms | Delay from proposal to first activation. Despite the field name, this excludes the initial suspicion interval. |
| readies, seals, copies, locked | Distinct ready replies to peer 1, old records collected by peer 1, storage confirmations seen by the activator or original proposer if none, and old voters that locked, including stopped services. |
| seed_value, changed, voters_live | Carried value, live services on the new list at cutoff, and live voting seats in the activator’s configuration, excluding closed old seats. The last count ignores network reachability. |
| activator, checkpoint_ms, resume_ms | First peer to activate, time when the backup receives the handoff, and backup resumption time. These times are relative to 1.5 s. For coordinator failure at 2.5 s subtract 1,000 ms from observed times. |
| old_rejects, old_choice, new_choice, new_grant_ms, new_value | Count of messages rejected on voter-list mismatch, latest recorded choices by configuration, first new-list grant time from 1.5 s and its value. |
| grant_from_request_ms | First grant time minus A’s nominal request time if nonnegative. This may describe B. Use A_learn_ms for what A observed. |
| lost_admin, admission_waits | Added authority erasures and blocked service opportunities. Link-cut losses are separate from injected erasures. |
| admin_bits, peak_admin_bits, peak_peer_bits | Session authority traffic over seven seconds, highest one-sender authority transmission count in bits in a rolling second, and maximum all-traffic sender charge in a rolling second. |
| req through handoff | Emitted counts per message, excluding local calls. The byte assumptions are listed in README.md and analyze.py. |
| ledger_violations, decode_errors | Base simulator budget violations and wire decoding failures. The administrative metadata has no wire codec. |
| stable, stable_miss, stable_max_ms, stable_window, stable_window_miss | Same-side input and recipient pairs across the entire run, misses of the 100 ms modeled deadline and maximum observed latency. Window fields restrict input times to [1.5, 4) seconds, including after recovery for brief. |
| cross, cross_miss, all_owed, on_time, repairs | Opposite-side obligations and misses over the entire run, all obligations, successful deliveries and reference repair frames. |
| session_frames, session_age_p95_ms | Session update frame count and the reference 95th percentile over sampled session state ages. No physical display timing was measured. |

## Interpretation

The summaries count any nonnegative activation, checkpoint or resume time. New agreement means all live peers installed the new list. Leader agreement means all identify the unique active writer. Prior B kept counts completed cases where B was granted before the fault and peer 17 learned B. These are separate tests. Median and nearest-rank 95th percentile columns use available observations only. Read their corresponding counts before comparing them. With only a handful of schedules the upper percentile can be the largest sample. Risk and availability should be compared by scenario and paired workload.

