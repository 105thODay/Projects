# From a party lobby to a durable cell match

> **Rerun on main at `4266d72`, 2 January 2027.** The archived
> [measurements](results.jsonl) and [role traces](roles.jsonl) now come from
> that library, and the checker asserts its rules. The text below reports the
> first capture at `ffb9dcf6`; where the two differ, this note governs.
>
> | Finding below | At `4266d72` |
> |---|---|
> | The lobby accepted gameplay input | Refused; no peer receives it. The checker requires this. |
> | A closed or sponsored candidate held six records before its seat | It holds none. An unseated candidate follows the vote with an empty map. |
> | A short history reached a newcomer by replay | Every newcomer's map arrives as a snapshot once it is seated. |
> | Lobby startup times | Unchanged in all 22 startup runs; 64 peers still take 9.022 s in the clean case. |
> | Writer loss | Election and agreement times unchanged. The next point after the loss took 211 ms at 8 (was 411) and 1,111 ms at 64 (was 789). |
> | Join at 64 capacity | Sponsored 4,189 ms (was 2,267); large map 1,189 ms (was 733); large map with a lost part 1,189 ms (was 1,244). |
> | Join at 8 capacity | Large map 478 ms (was 1,244); open 278 ms (was 244). |
> | Lost snapshot part at 64 | Charged snapshot traffic 24,960 bits with or without the loss (was 16,448 and 32,912). |
> | Overlapping writer flags, 62 starters | Five ticks (was one). No conflicting decision observed. |
>
> Each case is one deterministic schedule, so a changed time is a lead and no
> measure of any one rule's cost.

**A full lobby can report ready while its start record waits seconds for bandwidth.**
In a 64-peer simultaneous join, all peers were ready in the lobby at 4.222 s.
The host called `start_match` at 5.233 s, the first start record went out at
9.011 s, and all peers had the match roster and marker access at 9.022 s.
With one approval every eight opportunities and the same observation window,
the last milestone came at **7.867 s** and every peer had heard all 63 others.
This is a useful baseline for a live test.

These are deterministic protocol simulations of `ar-sim-rust-port` at
`ffb9dcf6`, using the existing Rust transport and the default shared-object
mode. Each of 24 scenarios runs at capacities 8 and 64. The two lobby-only
probes deliberately stop before match start. Every other run starts in a
lobby and reaches a match. The runtime code is unchanged.

## Startup

All times below are simulated seconds from the first requests until all
starting members are ready in the match. The last column gives the range of
distinct other senders heard in admitted summaries per device at the host's
start call in the 64-peer run.

| Scenario | Host behavior | 8 peers | 64 peers | Heard out of 63 |
|---|---|---:|---:|---:|
| clean | Admit all requests, observe for 1 s | 1.244 | 9.022 | 62–63 |
| immediate | Admit all, start at next opportunity | 0.244 | 9.022 | 48–61 |
| paced | Up to 8 new requests each second | 1.244 | 8.244 | 63–63 |
| batch4 | One approval per 4 ticks | 1.411 | 19.267 | 62–63 |
| batch6 | One per 6 ticks | 1.644 | 14.700 | 62–63 |
| batch6_now | One per 6, start immediately | 0.644 | 14.756 | 37–62 |
| batch8 | One per 8 ticks | 1.711 | 7.867 | 63–63 |
| batch8_now | One per 8, start immediately | 0.711 | 7.344 | 41–62 |
| batch9_now | One per 9, start immediately | 0.722 | 6.744 | 42–62 |
| miss_start | Last peer misses first 3 start records | 3.267 | 9.267 | 62–63 |
| hearing | Only peer 5 hears summaries from 1 and 2 | 1.244 | 9.022 | 60–62 |

The host approves requests in arrival order. Each admission creates another
roster record. The transport schedules three urgent copies, and copies that
cannot fit wait for another opportunity. The 64-peer clean run recorded
76,166 deferred record attempts, including retries of the same copies.
Removing the one-second observation period moved the wait into the send queue.
Spacing the requests themselves produced zero record deferrals. Spacing
approvals with all candidates already present gave a nonmonotonic result.
The offered traffic also changes when waiting candidates retry. These runs
do not isolate the contribution of each message type.

The fastest schedule left incomplete hearing information. At eight peers the
immediate run had **zero** summary observations at the start call. The
200 ms readiness fallback fired for all seven applicants. In the asymmetric
hearing test, device 5 became the writer at both sizes. All starting members
agreed on the reordered roster. The host supplied reports through
`on_hearing` from observed summaries. This call adds no reporting frames
to the ledger, so the experiment does not establish an over-air reporting cost.

### Two admission checks worth revisiting

1. **Lobby gameplay input.** The host called `Transport::send_input` after
   `begin` and before `finish`, while still in the lobby. It succeeded and
   all 7 or 63 other peers recorded the event as applied. `Session::may_place`
   refused marker placement. The session documents a pre-match input lock.
   Decide whether the host or the library enforces it, then add a regression
   test at that boundary. The simulation uses a separate trial for this probe.
2. **Closed and sponsored admission.** The closed candidate never got a seat
   or an application-visible marker map in 15 s. It did install six records
   internally, including two tombstones. A sponsored candidate also held
   six records before getting a seat. Keep the distinction between application
   readiness and local retention explicit. The model assumes trusted peers.

## Writer loss with urgent inputs

The session first commits two points and tombstones one. The writer then
stops. Each survivor sends one input at the cut and again 500 ms later.
The matched loss case discards copies zero and one for every receiving peer.

| Observed milestone | 8 starters | 64 starters |
|---|---:|---:|
| First local successor flag after stopping writer | 544 ms | 667 ms |
| All survivors agree on successor and original map | 556 ms | 678 ms |
| Additional time from new point request to shared visibility | 411 ms | 789 ms |
| Owed recipient events per run | 84 | 7,812 |
| Maximum time to first applied copy, clean / two dropped | 11 / 33 ms | 11 / 33 ms |

Device 1 succeeded device 0 at both sizes. Each final voter mask had five
seats and excluded seat 0. The first local successor flag was transient.
In the 64-peer trace, device 1 reported the role at tick 1059, no device
reported it at 1087, and device 1 reported it again at 1113. The same gap
lasted four ticks at eight peers. An application that needs confirmed write
availability should check for a committed change.

In the **62-starter** run with space for a newcomer and a fresh identity,
two peers reported writer status for one tick during startup, before the
newcomer joined. At tick 698, device 0 still reported term 64 while device 1
reported term 129. At 699 only device 1 did. The audit saw no different
decisions for the same revision in transmitted commits or snapshot headers.
A finite observation of those frames cannot prove consensus safety.

## Joining a running match

The following cases start with one vacant seat. The join clock starts at
the newcomer's first request. The endpoint is the first application-visible
marker map. Every successful first join returned the expected map and the
new peer then committed another point visible to all peers.

| History or policy | 8 capacity | 64 capacity |
|---|---:|---:|
| Two creates, one delete, replay | 844 ms | 811 ms |
| Three creates, one delete, near snapshot threshold | 233 ms | 1,211 ms |
| Open, six creates and two deletes | 244 ms | 1,244 ms |
| Sponsored at 2 s, same edits | 2,122 ms | 2,267 ms |
| Closed, same edits | No seat | No seat |
| 32 creates and six deletes | 1,244 ms | 733 ms |
| Same, first snapshot item frame lost | 1,244 ms | 1,244 ms |
| Same, active authority headroom raised to 36,000 bits | 267 ms | 2,244 ms |

The snapshot threshold uses the revision gap at observation. Admission
itself can advance the revision. Near the threshold, the 8-capacity join
installed a snapshot. At 64 capacity, the candidate sent a fetch but no
snapshot header was transmitted and the candidate caught up without an
installation. A fetch alone does not establish successful snapshot use.

In the 64-capacity large-map pair, losing one item frame raised charged
snapshot traffic from 16,448 to 32,912 bits. The newcomer eventually saw
all 26 live points and six tombstones. At eight, even the clean case used
two snapshot headers. Increasing authority headroom triggered a configuration
warning at the original pose rates and yielded opposite timing changes at
the two sizes. The headroom experiment changes the entire run, including
the traffic phase at the join. It provides no basis for raising the default.

### Newcomer restart

After a successful newcomer write, the harness closes that device's store,
tries `resume_cell`, then follows the refusal by using a fresh UID and store
one second later. The old index remains occupied because no leave was sent.

| Initial roster | Old → new index | Return to correct map from new request |
|---|---|---:|
| 6 of 8 | 6 → 7 | 267 ms |
| 7 of 8 | 7 → none | No seat in 15 s |
| 62 of 64 | 62 → 63 | 2,244 ms |
| 63 of 64 | 63 → none | No seat in 15 s |

The 8-capacity run hits configured capacity. The 64-capacity run also
exhausts the protocol's lifetime index space. Neither case tests explicit
departure before restart.

## Model and limits

- One public `Transport` and `Session` per active device, actual encoded frames
  and temporary durable stores. The founder calls `Session::lobby`. Candidates
  call `request_join`, then the founder calls `admit_join` on each indication.
  The party leader starts `Profile::Cell` using a capacity of 8 or 64.
- A virtual 90 Hz clock moves each transmitted frame to eligible receivers
  in send order at the next tick. The harness routes cell traffic by current
  seat modulo the number of cells. It supplies a fixed avatar, 15 Hz local
  and 3 Hz session pose targets, 3 Hz summaries and three urgent copies.
  Candidates receive session multicast. There is no random loss or jitter.
- Per peer, the rolling second allows 200,000 bits including a 56-byte charge
  per frame. Reserves are 86,184 urgent and 32,000 repair bits. Active and
  standby authority margins are 12,000 and 2,500 bits except in `reserve`.
  Peak observed charge reached 200,000 bits. There were no reported ledger
  violations, decode errors or storage failures.
- `start_ms` measures from call to all starting members leaving the lobby
  with marker access. `total_start_ms` includes admissions, observation time
  and scheduling. A timeout produces null. All timings are tick-quantized.
  Each case has one deterministic schedule. Identical reruns check repeatability.
- `owed` counts other active recipients per accepted urgent input. The first
  applied `Trace::Received` stops the timer. `late` uses 59 ms. There were
  60,830 recipient observations including 70 from the pre-match probes, with
  none missing or late. Processing, filesystem latency, rendering, radio
  contention and clock error consume no simulated time. These timings cannot
  validate a 100 ms visible-response target or replace process-based measurements.
- `views` groups final active devices by remembered writer, term, voter mask,
  revision and digest, including candidates. `markers_ready` separately counts
  participants with confirmed access. `installs` records device, absolute tick,
  revision and item count. `roles` records changes in local writer flags as
  pairs of device and term at the end of each tick. A missing writer is an
  empty list. `observed_revisions` includes only transmitted decisions.
- Host-side hearing reports, the 200 ms fallback and the one-second observation
  period are experiment choices. Results are sensitive to the phase of the
  send ledger. Test randomized join timing, delayed summaries and distributed
  devices before adopting a fixed approval cadence.

## Reproduce

Run from the Rust workspace on Linux with Python 3.10+ and the locked Rust
dependencies. The recorded build used Rust 1.101.0. The example uses disposable
local stores and no network sockets.

```sh
cargo build --locked --release -p ar_net --example lobby_recovery
out=$(mktemp -d)
AR_LOBBY_AUDIT=1 target/release/examples/lobby_recovery >"$out/results.jsonl" 2>"$out/roles.jsonl"
python3 experiments/lobby_recovery/check.py "$out"
diff -u experiments/lobby_recovery/results.jsonl "$out/results.jsonl"
diff -u experiments/lobby_recovery/roles.jsonl "$out/roles.jsonl"
```

For a quick subset, pass selectors such as `8:miss_start 64:writer_loss`
to the binary. The checker expects a full matrix. Run it without arguments
to check the archived [measurements](results.jsonl) and [role traces](roles.jsonl).
It reports the observed input behavior and role overlaps separately so a
change in those findings can be reviewed without treating them as requirements.
