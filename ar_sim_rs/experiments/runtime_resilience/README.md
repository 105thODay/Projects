# Spatial runtime resilience

The study uses the functional runtime at 20924cd. Each row is one observation. No hardware, display or radio delay was modeled in the socket runs. The host was shared and other tasks, including compilation, overlapped some runs. Use the distributions as diagnostics. The comparison cannot establish a causal penalty for succession.

## Reproduce from ar_sim_rs

Use Linux with multicast loopback, local files supporting file locks and directory sync, a recent stable Rust compiler and Python 3.10 or later. Run these workloads serially. The five-crate test command also requires the original golden codec corpus. The source package's smaller workspace supports the runtime tests.

~~~sh
python3 -B experiments/runtime_resilience/verify.py
cargo test --locked --release -p ar_runtime -p ar_net
cargo test --locked --release -p ar_runtime --lib resilience -- --test-threads=1 --nocapture
bash experiments/runtime_resilience/run.sh experiments/runtime_resilience/repeat.txt
cargo run --locked --release -p ar_runtime --example memory > memory-repeat.csv
cargo test --locked --release -p ar_runtime -p ar_net -p ar_device -p cot_codec -p cot_draft -- --include-ignored
~~~

The shell driver refuses to overwrite the requested output. The archived checker verifies the specific observed results. The separate check.py accepts a new load matrix and reports deadlines. Rust tests check replay, snapshot, sequence and queue invariants. The examples use temporary per-peer voting stores and a fresh multicast port.

## What was measured

The initial four functional checks in initial-coverage.txt predate the restart repair. The earlier host scheduling benchmark in the sibling host_runtime directory uses a different endpoint. The new workload lives in crates/ar_runtime/examples/recovery_load.rs. It runs one worker per peer with an agreed voting roster and receive limit four, using real loopback sockets and persistent local stores. A single driver drains all workers and offers a new synthetic pose approximately every 15 ms. It offers one input per second per non-founder, staggered over each second. Only non-founder source and destination pairs count in both conditions. No intentional datagram loss is applied.

Four seconds after confirming a point, stop the original writer locally or leave it intact. Record the first pass observing agreement on a writer and term outside synchronization, then request deletion from the last peer. A successor must have a higher term. The tombstone time runs from intervention to the first pass observing the deletion everywhere. In the intact arm the clock starts at the equivalent four-second boundary. The task polls approximately every 2 ms and allows two seconds to drain. It measures actual submission to first application drain using one monotonic clock. Scheduling stalls before submission are excluded. Timing includes the driver itself. Counts cover all surviving pairs, including actions well before or after the interruption.

| Workers | Seconds | Writer | Runs | Late / owed | Median P99 ms | Median agreement ms | Median deletion ms |
|---|---:|---|---:|---:|---:|---:|---:|
| 8 | 12 | intact | 3 | 0 / 1,512 | 16.171 | 0 | 52 |
| 8 | 12 | stopped | 3 | 2 / 1,512 | 41.090 | 562 | 608 |
| 64 | 12 | intact | 3 | 515 / 140,616 | 30.604 | 0 | 191 |
| 64 | 12 | stopped | 3 | 581 / 140,616 | 37.009 | 524 | 970 |
| 64 | 120 | stopped | 1 | 3,593 / 468,720 | 49.610 | 682 | 1,538 |

The load.txt matrix includes 752,976 obligations. None were missing or duplicated. Of those, 4,691 exceeded 59 ms. The maximum rolling charge was 103,120 bits. The records showed no conflicting writer and term for the same revision and no observed reappearance of the tracked point after deletion. The errors field sums ledger violations, send and decode errors and observed queue drops. The skipped field sums missed worker deadlines. Times are truncated to the indicated unit. Each percentile uses nearest rank. The harness keeps a set of receipt keys and a latency vector, so RSS includes increasing instrumentation memory.

## Deterministic fault checks

The twelve records in simulation.txt come from the resilience module. The six two-peer channel schedules use seeds 101, 202 and 303, sender rate errors of either sign at 100 ppm, 10% pseudo-random loss in both directions, delays of 1–4 opportunities, additional delayed copies and forced loss of all original copies of every tenth action. All 600 actions arrived once. All 60 repairs missed 59 ms. Each isolated-writer case ran a six-second bidirectional cut in virtual time. Both sizes recovered the deleted point as a tombstone 366 ms after healing. No gameplay traffic accompanied the cut.

Three sender restarts shifted UTC by minus 60, zero and plus 60 seconds. The first two new inputs arrived in reverse order with old copies interleaved. A separate assertion test drops the first resumed input and checks one repair. The original volatile six-frame regression and a live restart on eight peers are in the release suite. Only the shared-object profile has persisted sender epochs. Receiver-side durable deduplication remains open.

The single 30-minute simulation withheld application drainage for 60 s while the protocol continued. The first drain included the opportunity at exactly 60 s. The 256-entry mailbox dropped 45 of 301 initial events and resumed delivery. Across the trial it delivered 8,955 of 9,000 inputs. Resend and receive histories reached 1,024 entries. The VIO tests use synthetic capture times and check expiry, invalid samples, loss and resubmission.

## Memory control

The separate memory.csv series uses a fixed 64-peer roster, a batch limit of four and 210 seconds at six attempted inputs per second per peer, then three seconds to drain. The driver keeps counters and a bounded set of pending receipts. It samples process RSS and maximum protocol occupancies once per second without saving every latency or ID. Local ledger refusals do not create remote obligations. Compare received counts with accepted times 63 only as an aggregate. This control cannot detect offsetting duplicates and losses. It tests a different traffic rate and profile from the voting matrix. It includes allocator retention and all worker threads. A plateau over this interval cannot certify indefinite operation.

In this run both histories reached their 1,024-entry cap by second 171. Process RSS rose from 23,244 KiB to 183,040 KiB at that sample, then to 184,156 KiB at second 212. Of 80,640 submissions, the local protocol accepted 80,499 and refused 141 with LedgerFull. The driver observed 5,071,437 deliveries, matching the aggregate expected count. The peak ledger was 198,656 bits. This is close to the 200,000-bit limit. A new trial should separate per-second input admission from byte-budget deferrals and track resident memory for longer on a single target device.
