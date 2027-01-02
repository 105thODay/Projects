# Host networking runtime characterization

This standalone experiment exercises the real Rust `ar_net::transport::Transport` and its lean codec over Linux UDP multicast. It is deliberately outside the parent Cargo workspace. It requires 64-bit Linux with multicast on loopback, nanosecond socket timestamps, Rust 1.97 or later and Python 3.10 or later. Run a single copy at a time from this directory.

## Reproduce

```sh
python3 check.py
cargo test --release --locked
cargo clippy --release --locked -- -D warnings
python3 run.py repeat.jsonl
python3 check.py repeat.jsonl
```

The checker uses only the standard library and can run without Rust. The harness is a path-dependent crate. Place it at `ar_sim_rs/experiments/host_runtime` in the project tree. The benchmark was built with Cargo and Rust 1.101.0, with the networking sources at revision `9dac1867`. The added crate has its own lockfile. With cached dependencies, set `CARGO_NET_OFFLINE=true`.

Run one case after building with `cargo build --release --locked`.

```sh
target/release/host_runtime R1 64 101 4 spread focus
```

The arguments select arm, population, seed, scored seconds, phase and scope. The archived matrix rotates arm order in three blocks, with one second of warm-up, three seconds of full-session or four seconds of focus traffic, then 400 ms for drainage. Each case runs in a fresh process. The runner refuses to overwrite existing results. A failed row stops the study. The expected volume in the checker applies to the archived durations only.

## Treatments

| Arm | Socket and application schedule |
|---|---|
| R0 | A receive thread copies each datagram to a channel. The protocol owner consumes the channel before each 90 Hz opportunity. |
| Immediate | One owner reads one packet when ready and calls `heard` and `take_deliveries` immediately. It sends one packet at a time. |
| R1 | One owner drains up to 16 available datagrams into reusable buffers per readiness notification. It publishes after each batch and uses `sendmmsg` for packets due together. It never waits for a full batch. |

All arms use `ppoll` on one descriptor with a remaining timeout to an absolute monotonic deadline, or a separate receiver in R0. All collect `SO_TIMESTAMPNS` through `recvmmsg` with vector length one or 16. The baseline reproduces the scheduling pattern of `ar_device`. Instrumentation replaces its original `recv_from`, and the benchmark omits per-frame log files. R0 also changes thread ownership and copying relative to Immediate. Immediate versus R1 isolates the combined batch policy for sending and receiving. The buffers are reused but the process still allocates, including inside the codec and metrics vectors. Linux FFI is confined to `src/io.rs`.

## Traffic and controls

Each live member joins a common session and one eight-member cell using `127.0.0.1`, IP multicast TTL zero, loopback on and `IP_MULTICAST_ALL` off. Fixed indices remove lobby startup and authority recovery from the measurement. The session seed also selects the input tick in each second and rotates the phase order. Spread places all peers across one 11.11 ms period. Sync aligns send opportunities while retaining staggered input ticks.

Each sender generates 15 Hz cell poses, 3 Hz session poses, 3 Hz summaries and one input per scored second with three urgent copies. The 3 Hz summary rate matches the tested Rust harness default. There is no artificial loss, background renderer or power measurement. Calibration first becomes due at 5 s, outside the archived send windows. Each peer uses the same 200,000-bit rolling allowance with 86,184 bits reserved for urgent traffic, a 32,000-bit repair share and 56 bytes charged per datagram above payload.

Full mode runs an independent socket and transport per member. Focus mode runs one live participant, index zero. A producer first encodes the other members' traffic with real transports, filters to the receiver's two groups and replays it locally at the intended deadlines. Replay sends are serialized and can run late. The producer does not receive or adapt. This is a receiver isolation test. Target release times match across arms, actual arrival times can differ.

The harness advances the publication schedule and ledger at nominal ticks even after a late wake. This keeps offered load comparable, but delayed tasks may catch up in bursts. A separate rolling counter charges live frames at the return from the last send of each opportunity. It estimates submission clustering. It cannot prove compliance at actual radio emission time. Receiver instrumentation uses monotonic processing tags to associate delivered items with independently measured socket timestamps.

## Reading the JSON lines

Each row is one run. Latency arrays contain nearest-rank P50, P95, P99 and maximum in nanoseconds. Within one run samples pool across live peers. The checker presents the median of the three run percentiles and the observed range. It pools counts for the share over 1 ms and receive calls per 100 datagrams. Three short runs do not establish a bound or a statistically reliable ranking of tail latencies.

| Field | Endpoint or interpretation |
|---|---|
| `kernel_ns` | Kernel receive stamp to immediately after the receive call. Includes socket queuing and thread wake-up. |
| `queue_ns` | Return from receive to entering this packet's protocol processing, including any channel wait or earlier batch members. |
| `protocol_ns` | Time around the `heard` call, including timestamp bookkeeping. |
| `ready_ns` | Kernel receive stamp to application drain for delivered inputs and newly surfaced poses. Pose coalescing changes the population. |
| `urgent_ns` | Primary outcome. Receive stamp of the accepted copy to return from `take_deliveries`, once per remote input. Excludes sender, radio and rendering. |
| `tick_ns`, `submit_ns` | Scheduled tick to entry into send processing, and to return of the last socket send on nonempty ticks. |
| `replay_lag_ns` | Intended release to replay send return, including warm-up, in focus cases only. |
| `over_1ms`, `late_ticks` | Urgent deliveries above 1 ms and ticks at least one 90 Hz period late. |
| `rx_calls`, `tx_calls` | Receive or transmit calls by live peers, excluding readiness waits, replay producer sends and other system calls. |
| `cpu_us`, `wall_us`, `nvcsw`, `nivcsw` | Whole-process CPU, elapsed time and voluntary and involuntary context switches from just before warm-up through drain and worker joins. Includes replay activity in focus mode. |
| `peak_bits`, `submitted_peak` | Maximum live-peer ledger charge and maximum by observed send completion, each in a rolling second. |
| `errors` | Sum of decode failures, ledger violations and dropped deliveries, trace records and diagnostics. |

The kernel timestamp uses realtime. Its age at readout is projected onto the monotonic run clock with adjacent clock reads. A clock adjustment or preemption between reads can affect an individual observation. Do not add marginal percentiles. Each receipt count includes multicast self-copies. The transport excludes them from application events. The harness checks origin and sequence for every expected remote input, including late arrivals in the drain interval. The one-second warm-up generates no inputs. Datagram and mixed update latency samples are gated by receive time. Protocol counters include warm-up and drain.

The packet accounting check uses 8 recipients per cell datagram and N per session datagram, including self. A 64-member, three-second full case expects 64 × 63 × 3 = 12,096 distinct urgent deliveries. A four-second focus case expects 63 × 4 = 252. Only per-run summaries are retained. Packet-level percentile reconstruction requires a fresh instrumented run.

## Findings from this host

The study ran on Linux 6.18.64, x86-64, nine available logical CPUs, Intel Xeon Platinum 8573C. The host exposed loopback only. The kernel rejected an eight-entry io_uring setup with EPERM. R2 and a native AF_XDP driver test remain unmeasured. The benchmark did not measure energy, heap allocation counts or display response.

Both immediate variants reduced median urgent latency in all 15 matched comparisons with R0. Single-packet immediate delivery improved P99 in 14 of 15 comparisons with R0. Batching improved that percentile in 6 of 15 comparisons with the immediate single-packet arm. In the three full 64-peer runs per arm, R1 needed 221,896 receive calls versus 497,664 for the other arms, and 13,142 send calls versus 17,856. These counts omit readiness waits. R1 recorded 485 of 51,840 ticks at least one period late. Immediate recorded 658 and R0 recorded 2,311.

No 64-peer run met the 1 ms urgent P99 goal. Under spread replay, the three R1 P99s ranged from 1.004 to 64.497 ms. That variability matters even though the median of the P99s was 1.806 ms. Across full 64-peer runs the R1 median of P99s was 10.302 ms for urgent events and 24.683 ms for the mixed population of poses and inputs. These values describe different sets of observations.

Use immediate delivery for the next prototype and keep the batch size configurable. Repeat longer trials with a separate load generator, one physical CM5 receiver, and renderer load. Compare one, four and sixteen packets per read. Retain the same event schedule and record wake-up error, actual socket transmit timestamps, queue drops and energy. Include synchronized bursts and concurrent writer replacement before using the results for a product deadline.

## Archived results

| Mode | Peers | Phase | Arm | P50 ms | P99 ms | P99 range ms | >1 ms | RX calls / 100 packets | CPU s |
|---|---:|---|---|---:|---:|---:|---:|---:|---:|
| full | 8 | spread | R0 | 5.530 | 11.403 | 11.220–49.282 | 98.6% | 100.0 | 0.607 |
| full | 8 | spread | Immediate | 0.166 | 2.172 | 1.543–4.475 | 4.0% | 100.0 | 0.621 |
| full | 8 | spread | R1 | 0.157 | 23.950 | 0.930–28.053 | 3.0% | 83.9 | 0.946 |
| full | 32 | spread | R0 | 5.839 | 13.396 | 12.492–16.079 | 94.0% | 100.0 | 2.638 |
| full | 32 | spread | Immediate | 0.308 | 7.348 | 3.089–25.187 | 12.6% | 100.0 | 3.000 |
| full | 32 | spread | R1 | 0.316 | 16.215 | 7.823–39.854 | 16.6% | 62.6 | 3.897 |
| full | 64 | spread | R0 | 6.195 | 54.177 | 32.906–100.190 | 95.1% | 100.0 | 7.206 |
| full | 64 | spread | Immediate | 0.514 | 12.875 | 8.524–31.445 | 20.5% | 100.0 | 6.678 |
| full | 64 | spread | R1 | 0.489 | 10.302 | 8.368–41.411 | 18.9% | 44.6 | 6.235 |
| focus | 64 | spread | R0 | 5.819 | 11.245 | 11.200–11.509 | 93.3% | 100.0 | 0.261 |
| focus | 64 | spread | Immediate | 0.077 | 2.190 | 1.317–6.070 | 3.8% | 100.0 | 0.242 |
| focus | 64 | spread | R1 | 0.085 | 1.806 | 1.004–64.497 | 1.9% | 59.8 | 0.277 |
| focus | 64 | sync | R0 | 10.461 | 19.489 | 14.807–22.493 | 59.0% | 100.0 | 0.213 |
| focus | 64 | sync | Immediate | 0.082 | 3.047 | 2.988–3.923 | 4.0% | 100.0 | 0.190 |
| focus | 64 | sync | R1 | 0.104 | 19.290 | 1.936–21.711 | 7.1% | 15.5 | 0.144 |

45 runs, 141,696 urgent deliveries, 2,048,112 datagram receipts. Peak ledger 80,544 bits. Peak by send completion 101,264 bits.
