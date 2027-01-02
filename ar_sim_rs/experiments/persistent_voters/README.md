# Persistent votes and cold restart

Can a session retain one committed history if voters lose all process memory, including during an election? The experiment exercises [automatic succession](../automatic_succession/) with five fixed voter seats and a majority of three. Peers outside the five can still propose a change of writer. All peers persist their own ballot numbers and learned history. There is no central recovery service.

## What survives

Each participant holds a lock on a separate local directory. A versioned snapshot binds the session ID, local UID, ordered initial roster, capacity and marker limit. It contains the committed revisions with ballot and voter masks, the next revision's promise and highest accepted ballot/value, the local ballot high-water mark, an explicit leave flag and reserved heartbeat and live-state sequence ranges. Replay checks every transition starting from revision 1. Membership changes advance the epoch. A change of writer alone preserves member indices and epoch.

The voter persists a new promise or acceptance before replying, including when voting for itself. A proposer first reserves its ballot. A learner persists a decision before reporting it or broadcasting a commit. Duplicate votes do not require another write. The write path creates a staging file, syncs it, atomically replaces the snapshot in the same directory and syncs the directory before returning. A reported error fences authority for that instance. Restart reads only the published file and syncs the directory again. An interrupted operation can have taken effect even when its caller saw no reply.

On resume, each active peer asks for missing revisions. The last known writer starts with writer privileges disabled. It prepares the next revision with a new ballot. Three distinct promises with no prior acceptance let it resume without a new election. If any promise carries an accepted value, it proposes the value with the highest accepted ballot, learns the decision and checks again if it still holds the role. A closed record stays closed. A peer that left stays out until readmitted. A peer learning its own election from replay must also revalidate. Timers and reply counts start fresh.

The result is local knowledge of committed decisions. A live partitioned writer can still believe it holds the role. Every new decision requires three votes. A client must wait for confirmation before treating a request as committed.

## Run

From the Rust workspace on Linux, use a local filesystem supporting file locks, atomic same-directory replacement and file and directory sync.

```sh
cargo test --locked --release -p ar_net -p ar_device -p cot_draft
cargo build --locked --release -p ar_device
python3 tools/voter_restart.py --full
```

The script uses private temporary directories and removes them on exit. To run a persistent peer independently, supply the [device session arguments](../automatic_succession/) and add these arguments on first boot, with a unique directory for each UID. Its parent must exist.

```text
voter_dir=/var/lib/ar/session-42/peer-1 voter_start=create input_hz=0 marker_hz=0 delete_hz=0
```

Use **voter_start=resume** for every subsequent boot with that same directory and configuration. Preserve the original founder flag even after a succession. Use a fresh log output path for each boot. The device holds the lock for one second before opening the socket on resume to let the previous rolling budget expire. This time counts toward the run duration. It reserves two state sequence numbers per transmit opportunity plus four for withdrawal and rounding. The writer reserves heartbeat serials in blocks of 1,024. Gaps after a crash are expected.

Library callers use `Session::durable_succession(config, utc_base_us, initial, now_ns, dir, Startup::Create)` or `Startup::Resume`. Check `storage_error()` after driving the session and stop on error. The caller handles its own traffic budget and state sequence reservation. The device harness implements both. Existing volatile constructors remain available.

**Never recreate a missing voter under the same identity in a running session.** Missing, locked, truncated, mismatched or corrupt state prevents resume. Keep that participant offline. If fewer than three voters remain, administrative changes stop until enough original stores return. If those stores are lost permanently, provision a new session with a fresh ID. Copying a store to a second device or restoring an older valid backup can violate safety.

## Evidence

The [storage tests](../../crates/ar_net/src/session/succession/storage/tests.rs) inject errors at five boundaries for each of Prepare and Accept. They also check duplicate messages, failed commit publication, identity and configuration mismatches, a hidden close, stale elections, departure, closure and serial reuse. An injected error after rename sees the replacement on the running host. Power interruption at that boundary is a separate test.

The [quorum intersection test](../../crates/ar_net/tests/succession.rs) delivers an edit removing index 7 to voters 0, 1 and 2 and discards the acceptance replies. Voter 1 restarts from disk. Only voters 1, 3 and 4 participate next. The test requires the original edit at revision 2, the election at revision 3, and the same membership after a second restart. This exercises the case where only one returning voter can carry the chosen edit into the next majority.

The [multicast harness](../../tools/voter_restart.py) sends SIGKILL to real Linux processes, starts new processes against the same directories and checks their final roles, writer term, revision, epoch, ordered roster, local indices and state sequence ranges. Sessions use 15 Hz cell state, 3 Hz session state and 90 transmit opportunities per second. Each row in [results.jsonl](results.jsonl) is one run. Indices start at zero.

| Peers | Fault and recovery | Final writer | Term | Revision | Peak bits in 1 s | Largest snapshot (B) |
|---:|---|---:|---:|---:|---:|---:|
| 8 | Restart all | 0 | 64 | 1 | 79,496 | 84 |
| 8 | Restart only voters 0 and 1 | None | 64 | 1 | 81,752 | 83 |
| 8 | Restart two successive writers | 2 | 194 | 3 | 81,320 | 167 |
| 64 | Restart founder after election | 1 | 129 | 2 | 81,520 | 457 |
| 64 | Restart all | 0 | 64 | 1 | 79,496 | 251 |
| 64 | Restart all after election | 1 | 129 | 2 | 79,536 | 460 |

All six runs preserved epoch 1. In the last run the founder stopped first, the remaining peers elected index 1, and then all remaining processes stopped. On restart the founder caught up to revision 2 and index 1 resumed as writer. With just two voters, live poses resumed while writer authority stayed unavailable. No completing process reported a ledger violation, send failure or decode failure.

The peak is the largest rolling one-second charge among processes that completed, including the harness's configured overhead. Snapshot size counts the published file only. Write counts and transport counters exclude killed processes, which do not print final summaries. Final agreement does not measure transient role overlap, packet loss or recovery latency.

## Scope and next checks

- This opt-in Unix prototype assumes trusted peers, one private store per original member and durable local storage. CRC32 detects accidental damage. It cannot authenticate participants, detect rollback to a valid old snapshot or stop concurrent clones on other devices. This mode keeps seats fixed. New sessions may opt into [automatic voter replacement](../voter_replacement/). Live migration is unsupported.
- Live poses can resume from the last locally known membership while synchronization is pending. The device disables application events, marker creation and deletion. There is no restoration of retained objects, application events or spatial anchors. Do not mix this mode with a marker-bearing session.
- Each change synchronously rewrites the history on the session thread. The 16 MiB limit stops further writes. Measure write latency, flash wear and pose jitter on the target, then evaluate compaction that preserves enough history for returning peers.
- These runs use single-host multicast loopback. Test power cuts across the actual storage stack, then delayed and asymmetric radio links, before drawing field reliability conclusions.
