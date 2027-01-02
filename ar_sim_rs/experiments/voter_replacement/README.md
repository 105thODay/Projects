# Automatic voter replacement

**A working majority can restore redundancy before a further loss.** A session that has already lost three of its five voting seats cannot authorize replacement from the remaining two. This is a deliberate availability limit. The other participants can continue sending poses using the last confirmed roster.

## Protocol

The original five seats occupy roster indices 0 through 4. Each bit in the 64-bit seat mask denotes a permanent participant index. The writer proposes one seat change per session revision. Candidates must be original members still admitted in the missing voter's cell. Cell assignment is index modulo cell count. The lowest eligible index is tried first. A complete cell outage leaves its seat unfilled. A returning peer can learn every missed revision without reclaiming its previous vote.

1. **Detect a missing voter.** Voters announce presence every 200 ms, other peers every second. A current membership summary also counts as contact. After the first second, the writer considers a voter absent after 500 ms of silence plus 200 ms of grace. A committed departure can be considered immediately. An alternate must have been heard in the last 1.2 s. A new election probe or replacement requires recent contact with three current voters. These timers can postpone a request and cannot supply a vote.
2. **Prepare the next revision.** Three current voters persist promises. A prior accepted value with the highest ballot takes precedence. For example, a hidden admission must be finished before any new seat change can occupy a later slot.
3. **Stage the replacement.** For a fresh swap, the incoming member checks the preceding revision and the exact proposed decision, stores it on disk and replies. A staged record cannot vote. An unanswered install expires after 650 ms. The writer skips that candidate for two seconds and can try another. On recovery, prior acceptance of the swap by an old voter attests that installation already occurred, even if the alternate is now offline.
4. **Commit under the old configuration.** Three distinct old voters must persist acceptances. The certificate also records the installed alternate. Its mask must cover majorities of both sets, include the incoming index and contain no unrelated or departed voters. Each learner saves the decision before using the new seats. The writer must get fresh promises from the updated majority before resuming edits. A seat change preserves the writer term, membership epoch, participant indices and spatial frame.
5. **Recover or wait.** A replacement occupies the same ordered history as elections, admissions, departures and closure. A successor recovers that history through the ordinary prepare procedure. A lagging peer learns missing revisions in order. No peer votes on a later slot without locally committing its predecessor. With fewer than three votes, edits wait. An isolated incumbent may still believe it is writer.

The earlier single-change simulation used a dedicated coordinator, a backup and a separate transfer. The Rust experiment uses the replicated session history as the recovery record and the current writer as proposer. It retains the trusted-peer model. The certificate is a report of acknowledgments, without independent signatures. A seat change provides no new permission to move the geographic anchor.

## Reproduction

From the Rust workspace on Linux, run the following commands.

```sh
cargo test --locked --release -p ar_net -p ar_device -p cot_draft
cargo build --locked --release -p ar_device
python3 tools/voter_replacement.py --full
```

For a new [durable session](../persistent_voters/), give **every** peer `replace_voters=1`, `cells=1` through `cells=8`, and the matching `cell=` index. Use `Session::rotating_succession` from Rust and pass received summaries to `on_summary_at`. The device handles this automatically. Use a fresh session ID and separate storage per participant. Preserve the initial list, cell count and mode when resuming. The new draft type `t-x-ar-v2` and snapshot format `ARVOTE02` are separate from fixed voting. The Rust draft types gain fields and action variants. Do not mix protocols, convert a running session or reset a lost store.

## Results

The [multicast trials](../../tools/voter_replacement.py) use seven-second Linux loopback sessions with 15 Hz cell state, 3 Hz session state and 90 transmission opportunities per second. In staggered runs, indices 3 and 4 stop at 1.5 s and founder 0 stops at 3.5 s. Simultaneous runs stop all three at 1.5 s. Restart runs stop 3 and 4 at 1.5 s, kill the rest at 3.5 s and resume everyone from disk. The cell outage removes all eight peers whose index modulo eight is four.

| Peers | Scenario | Writer | Voting indices | Revision | Peak bits in 1 s | Poses sent |
|---:|---|---:|---|---:|---:|---:|
| 8 | Staggered (fixed) | None | 0, 1, 2, 3, 4 | 1 | 81,768 | 609 |
| 8 | Staggered | 1 | 1, 2, 5, 6, 7 | 5 | 78,624 | 516 |
| 8 | Simultaneous | None | 0, 1, 2, 3, 4 | 1 | 77,904 | 588 |
| 8 | Restart all | 0 | 0, 1, 2, 5, 6 | 3 | 76,480 | 319 |
| 8 | Intact | 0 | 0, 1, 2, 3, 4 | 1 | 77,904 | 890 |
| 64 | Staggered (fixed) | None | 0, 1, 2, 3, 4 | 1 | 81,816 | 7,566 |
| 64 | Staggered | 1 | 1, 2, 8, 11, 12 | 5 | 81,776 | 7,421 |
| 64 | Simultaneous | None | 0, 1, 2, 3, 4 | 1 | 77,904 | 7,628 |
| 64 | Restart all | 0 | 0, 1, 2, 11, 12 | 3 | 76,480 | 2,806 |
| 64 | Cell 4 offline | 0 | 0, 1, 2, 3, 4 | 1 | 77,904 | 6,938 |

Each row is one run. [Machine-readable results](results.jsonl) include completed process counts, final term and seat list, state transmissions, deferrals and the peak one-second ledger charge. Only processes that printed final summaries contribute traffic counts. Restart counts cover the restarted processes. The last change times are the maximum elapsed times from the surviving processes' own clocks for each seat change in the staggered case. They are not synchronized timestamps or fault-to-recovery latencies. A missing writer is an expected outcome in the fixed and simultaneous loss cases. Every survivor had to send a pose during the final part of its run.

### Communication cost

The device preserves the 200,000-bit rolling cap, including 86,184 bits reserved for urgent traffic and 32,000 for repair. Active voters, writers and peers with pending rounds leave 12,000 bits available within the state/control allowance for authority traffic. Standbys leave 2,500. These margins apply to admission and only transmitted bits are charged. Fixed mode uses neither margin nor presence reports. The comparison measures the combined policy cost. Deferred poses are superseded by newer samples.

In the 64-peer staggered run, 61 survivors sent 7,421 pose packets with replacement and 7,566 with fixed seats, a decrease of 1.9%. In the 8-peer staggered run, 5 survivors sent 516 pose packets with replacement and 609 with fixed seats, a decrease of 15.3%. Voters make up a larger fraction of the smaller session. Packet counts alone cannot establish delivery rates, motion accuracy or perceived latency. No completing process reported a ledger violation, decode failure or send failure.

Development runs exposed unnecessary replacement when presence was deferred, repeated probes from a minority that displaced pose traffic, and a newly promoted voter waiting too long on its former standby timer. The current version uses summaries as additional evidence, checks for a reachable majority before polling, and starts the promoted voter's faster cadence immediately. A long partition can still trigger a needless change.

## What the tests establish

[Encoded-message tests](../../crates/ar_net/tests/succession.rs) use 10 ms delivery waves, duplicates and reversed delivery order. They cover the 61/3 split with two votes on the larger side, lost installation replies, coordinator loss during installation and after unannounced acceptance, a cold restart after two replacements, delayed old packets, retired voters, a brief cut and a whole-cell outage. [Storage tests](../../crates/ar_net/src/session/succession/storage/tests.rs) inject errors at five staging boundaries and reject mismatched stores, invalid masks, cross-cell changes and premature voting.

These trials establish behavior on selected schedules. They do not establish a general safety proof, detection error rate, field latency or power-cut resilience. Only live poses and session authority are enabled. Marker grants, frame edits, real radios, a 33-of-64 comparison and rollback protection remain open. A new device cannot take over a lost identity. Keep the old identity offline and let a surviving majority select another admitted participant.
