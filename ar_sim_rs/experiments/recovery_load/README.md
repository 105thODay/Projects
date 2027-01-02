# Can urgent events meet their deadline while the session recovers?

> **Archived record, 2 January 2027.** This pilot measured the device loop on
> main at `9c4d6073`, before the transport moved into `ar_net`. Its harness
> (`tools/recovery_load.py`, the `recovery-load` feature and its hooks) lived
> on the retired branch `experiment/recovery-under-load` at `d051377` and was
> not merged, so the commands under Reproduction no longer run here. The
> findings stand as evidence: synchronous storage delays cost urgent
> deadlines, and simultaneous fan-out saturated one loopback host. The next
> test named at the end still applies.

**On this Linux loopback host, eight peers recovered from a staged writer loss with
all 632 deliveries on time. At 64 peers, 28,903 of 89,560 deliveries missed the
59 ms deadline.** Even with no failures, the 64-peer burst workload missed
49.24% of deadlines. The host struggled with simultaneous fan-out before we
introduced any voting failures.

This pilot uses the session and device code on main at `9c4d6073` with the
instrumentation in this change. The separate `ar-sim-rust-port` implementation
moves the transport into `ar_net::transport::Transport`. These measurements
apply only to the earlier device loop. The experiment is off by default.

## Timing and workload

The clock starts at the scheduled instant an urgent input becomes available.
It stops when a receiving application's main loop dequeues that event for the
first time, including time blocked on synchronous storage. Each input owes one
publication to every other process alive at onset. Missing publications count
as misses. The 59 ms threshold leaves 10 ms for input preparation, 30 ms for
display and 1 ms for timing uncertainty in a proposed 100 ms end-to-end budget.
Those allowances are assumptions. No headset, radio link or display was measured.

- One process per peer, one or eight cells of eight peers. UDP multicast over
  IPv4 loopback, 90 Hz send opportunities, 15 Hz cell and 3 Hz session pose
  targets, 3 Hz summaries. Each urgent event has three scheduled copies.
- Each run uses a fresh durable session with five initial voters (indices
  0 through 4), a majority of three and founder 0. The controller kills only
  its own child processes. No killed peer comes back. Urgent history is volatile.
  The trial requires a fresh store and keeps ordinary generated inputs disabled.
- The nominal run lasts 7.5 s. Each peer schedules 12 inputs while alive. Four
  bursts coincide at 2.20, 3.66, 4.25 and 5.86 s. The other eight use per-peer
  offsets of 0–99 ms. Two survivors request the single available marker at
  3.65 s and a third requests deletion at 5.85 s, subject to readiness.
- The follow-up spread controls keep the same sender, sequence and receiver
  obligations. They permute 64 distinct offsets over 300 ms per burst, shortened
  to 170 ms near the early cut and 200 ms at the end. This changes when inputs
  become available. **Holding a ready input for 300 ms would itself fail the
  deadline.** These controls diagnose sensitivity to simultaneous work.
- Signals follow one of four schedules. Intact has no cuts. Late kills 3 and 4
  at 1.50 s and 0 at 3.50 s. Early moves the last cut to 1.90 s. Together
  kills all three at 1.50 s. Fixed uses late timing and suppresses new seat
  proposals while retaining the same presence traffic and voter rules.
- Erase2 discards the first two admitted copies per urgent event at each
  receiver after decoding, so the work up to decoding still occurs. File30
  and dir30 sleep for 30 ms before each respective file or directory sync
  after trial configuration. Both combines file30 with erase2. Real sync calls
  remain enabled. These are synthetic stressors.

## Results

Each entry pools two runs (seeds 4101 and 4102). The last two columns count
runs in which all surviving peers recorded exactly one matching creation and
tombstone, agreed on the final snapshot, were marker-ready and had no pending
request. A dash indicates a condition outside the matrix.

| Condition | 8 peers, misses / owed | 64 peers, misses / owed | 8 closed | 64 closed |
|---|---:|---:|---:|---:|
| `intact` | 0 / 1,344 (0.00%) | 47,653 / 96,768 (49.24%) | 2 | 2 |
| `spread_intact` | — | 1,864 / 96,768 (1.93%) | — | 2 |
| `intact_erase2` | 44 / 1,344 (3.27%) | 59,889 / 96,768 (61.89%) | 2 | 2 |
| `intact_file30` | 0 / 1,344 (0.00%) | 37,865 / 96,768 (39.13%) | 2 | 2 |
| `late` | 0 / 632 (0.00%) | 28,903 / 89,560 (32.27%) | 2 | 2 |
| `spread_late` | — | 2,466 / 89,560 (2.75%) | — | 2 |
| `fixed` | 0 / 632 (0.00%) | 26,551 / 89,560 (29.65%) | 0 | 0 |
| `early` | 0 / 572 (0.00%) | 22,307 / 88,828 (25.11%) | 0 | 0 |
| `together` | 7 / 552 (1.27%) | 18,822 / 88,584 (21.25%) | 0 | 0 |
| `erase2` | 4 / 632 (0.63%) | 58,098 / 89,560 (64.87%) | 2 | 2 |
| `file30` | 23 / 632 (3.64%) | 38,646 / 89,560 (43.15%) | 2 | 0 |
| `dir30` | 44 / 632 (6.96%) | 32,921 / 89,560 (36.76%) | 2 | 0 |
| `both` | 56 / 632 (8.86%) | 61,115 / 89,560 (68.24%) | 2 | 1 |

### Authority, availability and consistency

- In the ordinary late runs, every survivor learned both initial seat changes
  before founder loss. Peer 1 became the writer after 604–667 ms at eight peers
  and 962–1,008 ms at 64 peers. With spread inputs at 64 peers this took
  546–643 ms. Times start at the controller's kill signal and end at the
  successor's own logged leadership change.
- All 12 fixed, early and simultaneous failure runs finished without an active
  writer or a marker commit. None had installed a replacement before losing
  the third voter. Urgent events still reached their recipients. The application
  must distinguish ability to exchange events from ability to change shared state.
- At 64 peers both dir30 runs recorded an election but ended with **no active
  writer**. Both file30 runs ended with a live marker and an outstanding
  request. In the combined run with seed 4101, one writer held revision 6
  with a marker while 60 survivors held revision 5 without it. All 61 agreed
  on the writer and voter mask. The cutoff leaves eventual convergence unknown.
- Across all runs, 47 of 48 finished with matching snapshot fields, 34 had
  one active writer and 31 closed the marker lifecycle. No log contained two
  different observed decisions for the same revision across the tracked
  operations. This finite check covers elections, seat changes, grants and
  tombstones. It cannot establish protocol safety for arbitrary failures.

### Where time went

All 1,200,352 owed recipient publications were observed once. Of the 28,903
late publications in the 64-peer late condition, 3,445 had a late first send,
16,979 had a timely first send but a late usable socket arrival, and 8,261
had a timely arrival but a late application dequeue. Another 218 involved
truncated receiver logs at a killed peer. Socket arrival includes host
scheduling and any wait for a later copy. These buckets locate the first
observed deadline crossing and cannot isolate a single cause.

At eight peers file30 introduced 23 misses, including 13 after timely arrival.
At 64 peers the intact spread comparison reduced misses from 49.24% to 1.93%.
The corresponding late-failure comparison went from 32.27% to 2.75%. Neither
spread condition met every deadline. With two runs per condition, shared
processes and correlated recipients, these fractions are descriptive.

Peak observed rolling charges were 119,440 bits total and 81,816 bits for
state plus control. The per-peer limit is 200,000 bits per rolling second,
with reserves of 86,184 urgent and 32,000 repair bits. Charges include 56 bytes
per frame. The scorer reconstructs peaks from send logs and checks them
against every survivor's ledger. Killed senders supply partial logs. Passing
this accounting check says little about receiver capacity or radio airtime.
At 64 peers the per-run p99 gap between fresh pose arrivals ranged from
420 to 1,047 ms across continuously surviving pairs. This mixes cell and
session streams and excludes unobserved tails. It measures neither displayed
pose age nor prediction error.

## Reproduction

From the Rust workspace on Linux with multicast loopback and Rust 1.101.0
(the measured toolchain), run the following commands. Use a **new directory**
for each capture. Allow about 1 GB for the full matrix.

```sh
cargo build --locked --release -p ar_device --features recovery-load
python3 -B tools/test_recovery_load.py
python3 -B tools/recovery_load.py /tmp/recovery-eight
python3 -B tools/recovery_load.py /tmp/recovery-full --full
python3 -B tools/recovery_load.py /tmp/recovery-full --full --analyze-only
```

[results.jsonl](results.jsonl) contains one scored record per trial. Each
capture keeps raw CSV logs, durable stores and metadata locally. The archive
contains summaries only. Reproduction generates new clocks, sessions and
ports. It should reproduce the inputs and counts, with timing dependent on
host load. The original run used a shared Linux host, per-tick trace flushing
and no CPU isolation. Some preliminary analysis overlapped collection. The
spread controls ran separately after the primary matrix. No causal effect
size can be inferred from these comparisons.

The controller shuffles primary conditions within each seed and size.
One 64-peer fixed attempt at seed 4101 issued a signal 51.177 ms late,
exceeding the 50 ms guard. That attempt was abandoned and repeated. A
preliminary spread configuration failed the final 500 ms drain check before
measurement. The final schedule passes that guard. All 48 completed runs
are included. The maximum end-of-run wall versus monotonic clock discrepancy
on surviving processes was 64 microseconds. It does not bound initial clock
sampling error or scheduling stalls. An in-flight loop can finish beyond
the nominal cutoff.

### Reading the records

- `urgent` covers the entire run. `post_fault` uses onsets after the founder
  signal. Percentiles use nearest rank over observed deliveries only. Compare
  `late` plus `missing` with `owed`. `miss_stages` partitions those misses.
- `writers` contains active zero-based roster indices. `final_views` counts
  snapshots grouped by revision, writer term, leader UID, voter mask, retained
  digest and epoch. A remembered UID alone does not establish an active writer.
  `grants` counts distinct committed keys and `deleted` checks full closure.
- `visible_live_ms` and `visible_deleted_ms` are the latest first observations
  across all survivors at the application loop, measured from scheduled start.
  A null indicates insufficient observations. `fault_to_writer_ms` requires
  an active successor at shutdown. `heartbeat_to_writer_ms` uses its last
  accepted founder heartbeat before the transition.
- `poses` lists cell and session sends by survivors. `reporting_cpu_cores`
  sums survivor CPU shares. `transport_errors` counts reported decode errors,
  send failures and ledger violations on those processes.

**Next test.** Replay the same onset traces against the new transport on
multiple hosts. Timestamp socket read, transport indication and application
dequeue separately. Keep real inputs immediate, vary background pose phasing,
and measure whether deadline misses fall without increasing pose gaps.
Extend observation after the last input to separate slow replication from a
persistent loss of write availability.
