# Persistent shared points during voter replacement

Can two players claim the last marker slot while a voter changes, and can a stale peer bring a deleted marker back? This experiment uses the [rotating electorate](../voter_replacement/) and one ordered history per session. Cells nominate replacement voters. A cell has no separate marker budget or writer.

## Application contract

Use `Session::shared_objects` on every original participant with the same session ID, ordered UIDs, capacity, cell count and marker cap (1–50). Give each participant its own durable directory. Use `Startup::Create` once and `Startup::Resume` on subsequent boots. The draft type `t-x-ar-v3` and snapshot `ARVOTE03` are distinct from the preceding modes. Older stores cannot be upgraded in place. Never initialize an existing voter with an empty directory.

- Call `request_marker(MarkerPoint)` for an immutable point with a frame ID, signed millimeter coordinates and a style code. The returned owner index and sequence are provisional. The owner persists the ID and request together before sending. Each peer can have one outstanding operation. Inspect `pending_marker()` for retries.
- Read `shared_snapshot()` after `MarkersReady` and refresh on `MarkerChanged`. Hide the layer whenever the snapshot is absent. A create succeeds when the ID appears. If the last slot goes to another peer, the pending request clears and the losing peer records a refusal. The API gives no ordering preference to simultaneous requests.
- Any admitted participant may call `request_tombstone(id)` for a live point. A deletion permanently occupies the original slot. A session with 49 live points and one tombstone has exhausted a cap of 50. Neither a delayed create nor a second delete can reuse that slot.
- Stop the instance on `storage_error()`. Diagnostic counters and the CRC over the local map may include recovered records while the display is withheld.

## Ordering and recovery

1. The writer processes one decision per revision. A marker operation preserves the writer term, membership epoch, roster and seats. Each voter validates the operation against its preceding history, including the actor, identity, live status and remaining capacity. A replacement has priority over queued marker requests. Owners retry unconfirmed edits every 300 ms once synchronized.
2. Three of five current voters must accept a marker decision. An old acceptance can force a successor to finish the earlier decision. Each learner persists the revision before updating the application. On restart it reconstructs the map by replaying edits, then reconciles its own outstanding request. The same identifier survives a crash between saving a request and sending it.
3. A restarting writer must revalidate through a fresh majority. Other peers persist a boot counter and request confirmation using that counter and their roster index. The writer echoes up to 32 tokens on a scheduled heartbeat. Matching term, revision, writer, token and increasing heartbeat serial unlock the snapshot. Peers missing revisions recover in order. A peer can still hold stale information during a partition. A writer echo provides no quorum read guarantee.

## Reproduction

Run from the Rust workspace on Linux with Python assertions enabled.

```sh
cargo test --locked --release -p ar_net -p ar_device -p cot_draft
cargo build --locked --release -p ar_device
python3 tools/object_recovery.py --full
```

The [device harness](../../tools/object_recovery.py) sets `replace_voters=1 shared_objects=1 marker_cap=1 input_hz=0`. The original random event, marker and delete rates stay zero. The two one-shot controls are `marker_at_s` and `delete_at_s`. Each trial uses an eight-second creation phase, followed by seven seconds with every process reopened from disk. The selected outages use SIGKILL. Other peers finish their first phase normally. Each device runs in its own process on one Linux host using UDP multicast over loopback.

**Deletion.** Kill voter 4 at 1.5 s. Schedule both claims at 2.05 s on their respective process clocks. Kill voter 3 at 4 s after it learned the winning point. The last peer requests deletion at 5.5 s. On restart the harness checks that peer 3 learns the tombstone without replaying a new create. Voter 4 must recover the intervening history. Both replacements and both edits leave the membership epoch at 1.

**Minority.** Kill voters 2, 3 and 4 together at 1.5 s. The same two claimants must end the phase with their requests pending. Restoring everyone from disk must yield one live point and one refusal with no new user request.

**Controlled delivery.** The [session tests](../../crates/ar_net/tests/succession.rs) place the contenders precisely during installation in a 64-peer session with 49 occupied slots. They compare full records, race two deletes, replay stale frames and restart all participants. Other tests interrupt the writer after acceptance of a create or delete and before commit. The [storage tests](../../crates/ar_net/src/session/succession/storage/tests.rs) inject failures at write, file sync, rename, directory sync and reply boundaries. Reopening after rename observes the new file on the same running host. These tests do not simulate power loss.

## Results

The [first batched run](results.jsonl) and [repeat](repeat.jsonl) agreed on all eight end states. Peaks are the largest per-device rolling one-second charges across both runs. Deferrals are totals across the reporting processes in both runs. The harness excludes killed processes from these traffic statistics.

| Peers | Case | Phase | Reporting peers per run | Revision | Pending | Live | Deleted | Peak bits | Pose deferrals | Authority deferrals |
|---:|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 8 | delete | create | 6 | 5 | 0 | 0 | 1 | 81,264 | 308 | 2 |
| 8 | delete | resume | 8 | 5 | 0 | 0 | 1 | 78,720 | 244 | 0 |
| 8 | minority | create | 5 | 1 | 2 | 0 | 0 | 78,568 | 219 | 0 |
| 8 | minority | resume | 8 | 2 | 0 | 1 | 0 | 78,560 | 227 | 0 |
| 64 | delete | create | 62 | 5 | 0 | 0 | 1 | 81,664 | 599 | 15 |
| 64 | delete | resume | 64 | 5 | 0 | 0 | 1 | 81,584 | 317 | 5 |
| 64 | minority | create | 61 | 1 | 2 | 0 | 0 | 79,128 | 227 | 0 |
| 64 | minority | resume | 64 | 2 | 0 | 1 | 0 | 80,696 | 277 | 1 |

Every reporting process stayed within the 200,000-bit rolling limit and recorded zero send and decode failures. The ledger deferred traffic, including some authority frames. No inference about remote delivery or display latency follows from a successful local send. In the 64-peer deletion trials, indices 11 and 12 replaced 3 and 4. The two claims came from 61 and 62. Both attempts at the experiment selected 61. Winner fairness was outside the test.

An earlier 64-peer restart with a separate confirmation frame for each requester retained the tombstone but unexpectedly elected writer 2, reaching revision 6. Batching confirmations on existing heartbeats preserved writer 0 and revision 5 in both subsequent runs. The observed change warrants a larger load study before attributing the election to a particular timing effect.

## Boundaries and next tests

These are trusted-peer prototype results. A tombstone prevents recreation under the same ID. It does not erase historical coordinates from disk. The 16 MiB authority snapshot is rewritten synchronously and has no compaction. Measure storage pauses and sustained publication load before extending this design to frequent edits. Exercise simultaneous cold boots under actual radio contention, delayed packets, partitions and device power interruption. Dynamic enrollment from empty storage, frame transformations, general application events, meshes and cross-session federation remain outside this experiment.
