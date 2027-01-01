# Evidence and field guide

All CSV files use one header row. Nonnegative timings are in simulated milliseconds. A raw timing of −1 means the event did not occur or did not apply. A peer ID of −1 means absent or ambiguous. Values 0, 1, 2 mean no choice, request A and request B respectively. Each schedule is identified by seed. A peer number is logical unless named physical.

| File | Meaning |
| --- | --- |
| pilot.csv and traces/ | 66 engineering trials for debugging, excluded from comparisons. |
| primary.csv | 960 runs under the main 650 ms timeout. |
| sensitivity.csv | 120 five-voter trials with a different timeout. |
| prevote/followup.csv | 140 five-voter trials adding a preliminary poll and priority deferral. |
| summary.csv | Groups by study, scenario, policy and timer. Timing medians and nearest-rank 95th percentiles use only observations where the event occurred. Counts include every trial. |
| paired.csv | Treatment minus same-seed reference. Main trials use the fixed writer as reference. Follow-ups and timeout variants use the plain five-voter policy at 650 ms. A blank timing difference means a matched pair of occurrences was unavailable. |
| placement.csv | Exact eligibility counts for fixed voter sets under two hypothetical split distributions. |
| intersection.csv | All possible fixed-set quorum overlap counts. The two quorums are ordered and can be identical. |

## Per-run fields

| Fields | Meaning |
| --- | --- |
| scenario, policy, seed, case_id, arm_id, timeout_ms | Treatment label, schedule and simulator switches. See run.py for the explicit matrix. |
| input_id | Fingerprint of background event onsets, origin and recipient IDs. It checks the same offered workload. Packet timing may change when each policy uses the radio. |
| A_size, voters_A | Number of people and voters on side A. In a run without a link cut these are nominal totals. Fixed and timeout-only policies have no voters. |
| writer_physical, ask_ms | Physical identity of initial writer and absolute time of A’s request. |
| alive, attempts, elections | Live authority services at cutoff, campaigns begun and transitions to active writer after initialization. Polls alone do not count as campaigns. |
| start_ms, election_ms | Fault to first campaign or first replacement. In intact trials 1.5 s remains the comparison landmark. |
| first_replacement, final_leader, active, agree_leader | First successor ID, unique active leader ID at cutoff, count of self-declared active leaders and number of live services identifying the unique final writer. These views do not expire solely from silence. |
| preemptions, dual_claim, old_stepdown | Count of active writers or candidates displaced on observing a higher term. Boolean flags for two simultaneous claims at election and the original writer stepping aside on a higher term. A stopped process is not a stepdown. |
| leaders_at_4000, learned_at_4000, elected_before_4000 | Number active, number with a decision and flag for at least one replacement before the 4 s checkpoint. An incumbent commitment is not an election. |
| first_grant_ms, first_writer, first_value | Absolute time, logical writer and request ID of first locally confirmed grant. |
| first_chosen, first_chosen_ms | Request ID and absolute time of first majority acceptance. With unilateral grants, the grant is also the choice. |
| replacement_grant_ms | Time since 1.5 s when a successor first confirmed a grant. A recovered old value counts here. An already informed successor can simply announce the result without a new grant. |
| incumbent_granted, grant_at_fault, learned_at_fault, recovered | Whether writer 0 ever granted, value of the first grant already confirmed before 1.5 s, and number of learners before 1.5 s. Recovery means a replacement reconfirmed that same previously granted value. |
| A_learn_ms, A_by_4000, A_value, old_value | Delay from A’s request to learning the outcome, boolean for learning it before 4 s, and values held by the applicant and original writer at cutoff. A stopped service can retain its previous value in the observer state. |
| conflict | A different value was chosen, granted or delivered as an incompatible decision. Reconfirmations of the same value in a later term are counted once for this check. |
| learned, disagree, converged, all_live_ms | Live services with a value, live services differing from the first grant, the all-live agreement flag with no conflicts and time since 1.5 s to that agreement. A previously observed conflict remains a failure. This measures one slot, not a synchronized world model. |
| old_return_ms | Time since 4 s until the restarted writer learned the grant, only for restart cases. |
| stale_messages, lost_admin | Count of lower-term heartbeats, prepares and accept requests refused, and additional administration delivery drops from heartbeat suppression or the 5% loss stress. The latter excludes ordinary cross-cut drops. |
| admission_waits | Blocked per-sender administrative queue service opportunities. |
| admin_bits, peak_admin_bits, peak_peer_bits | Session-wide sum of authority bits over 7 s, largest one-sender authority charge over a rolling second, and largest all-traffic one-sender charge over a rolling second. |
| req, hb, prepare, promise, accept, ack, nack, probe, support | Emissions per message type. Local messages cost no radio traffic. The pre-vote extension adds the last two fields. |
| ledger_violations, decode_errors | Reference spending violations and decode failures on the encoded background traffic. Administrative packets carry metadata and assumed sizes. |
| stable, stable_miss, stable_max_ms | Urgent obligations, deadline failures and maximum available score for pairs remaining on the same side. A stopped authority service can still publish live state. |
| stable_window, stable_window_miss | Same-side subset whose input falls in [1.5, 4) s. |
| cross, cross_miss, all_owed, on_time | Opposite-side obligations and misses, total obligations and on-time count across all paths. Every input has one obligation for each intended recipient. |
| repairs, session_frames, session_age_p95_ms | Reference repair frame count, session update frames and the per-run 95th percentile of reference session state age samples. |

## Summary conventions

Each count named elected, multiple_elections, leader_agreement, new_grants, A_learned, prior_granted, A_won, B_won, prior_chosen, chosen_by_4000 or incumbent_retained counts runs with the event. The winner columns refer to the first grant and should always be read alongside conflict. The other boolean fields are summed across runs. A grant before 4 s in a hidden-decision trial refers to the original grant. Read recovered for the result of that specific challenge. A value for all_live_ms excludes conflicts and failures. The case label brief covers the heartbeat-only outage. Its election count measures unnecessary replacement of a working writer.
