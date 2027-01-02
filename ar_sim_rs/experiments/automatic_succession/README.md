# Automatic succession for the Rust session writer

This prototype gives a trusted session a way to elect a replacement after the writer stops responding. It also runs when the writer calls **leave_session**. Existing callers of **Session::new** keep the original founder-only protocol. The change is opt-in and all peers in one session must agree on the mode.

## Start a session

Use **Session::with_succession(config, utc_base_us, initial, now_ns)** with the same ordered list of 5–64 unique UIDs on every peer. Set the founder flag only for the first UID. The session starts empty of markers, with the initial members already admitted and ready. Choose a new session ID for each run. The first five indices have fixed voting seats. Distribute them across cells when feasible. The rest can also become writers. Session membership, voter eligibility and multicast forwarding are separate concerns.

The device binary accepts the initial list as **succession=**. From the Rust workspace, the following example starts the founder. Start the other four processes with the corresponding UID and log ID, **role=member**, and the same list and session. The automated test below handles this for eight and 64 processes.

~~~sh
cargo build --locked --release -p ar_device
target/release/ar_device net role=leader uid=00000001 log_id=0 session=ae001001 \
  succession=00000001,00000002,00000003,00000004,00000005 capacity=8 \
  iface=127.0.0.1 loop=1 duration_s=20 out=/tmp/ar-succession
~~~

Later participants supply the same initial list and call **request_join**. The normal join, snapshot and readiness paths still apply to them. Roster indices are stable and never recycled. The first 64 unique identities exhaust the index space even if fewer are present. The session layer does not assign cells automatically. In the eight-cell exercise the harness sets the cell from the initial index modulo eight.

## How the writer changes

1. The current writer sends a heartbeat every 200 ms. Only a newer serial from that writer in the current term and revision resets the silence timer.
2. After 650 ms of local silence, the first eligible successor polls the voters. Each subsequent rank adds 120 ms. The original founder ranks last if another writer fails. Peers must be ready with marker catch-up complete before seeking office. The poll needs three distinct supporters within 240 ms. A timeout grants no write access.
3. The proposer obtains three promises for a higher ballot. It adopts the highest previously accepted value reported in those promises, if any. A second three-voter majority must acknowledge acceptance of that value. Duplicate replies count once. A recovered edit consumes the current slot, so an election may need another slot.
4. A committed writer change raises **Indication::LeadershipChanged**. The writer term changes independently of the membership epoch and geographic frame. An explicit track withdrawal can lead to a separate departure revision. Silence alone keeps the missing member on the roster. A returning process that retained memory learns missing revisions in order and cannot reclaim leadership by sending a legacy record.

Session admissions, readmissions, departures and close use the same two-phase voting path. **Ok** queues the request. An index returned by **admit_join** remains provisional until **RosterChanged** confirms the UID. Wait for **SessionDissolved** to confirm close. Use **authority_pending()** to see whether this peer is still pursuing a revision. A timeout retries a writer request with a fresh ballot. A different recovered decision can supersede a request. Recheck the resulting record before retrying an unfulfilled change.

The session issues draft TAK v1 messages of type **t-x-ar-v**, log kind 15. The device sends them through the regular control ledger. Use the existing **tick**, **on_draft**, catch-up lane and indication calls. **leader()** and **is_leader()** report local knowledge. During a partition both sides may temporarily believe they know the writer. Only a side with three votes can commit the next session revision. Without that majority, established peers continue sending their own live data.

## Verification

Run from **ar_sim_rs** on Linux with Rust, Python 3 and local IPv4 multicast enabled.

~~~sh
cargo fmt --all --check
cargo clippy --locked --release -p ar_net -p ar_device -p cot_draft --all-targets -- -D warnings
cargo test --locked --release -p ar_net -p ar_device -p cot_draft
cargo build --locked --release -p ar_device
python3 tools/succession_smoke.py --full
sh android/tools/selftest.sh target/release/ar_device corpus_ref/glibc_corpus.zip
~~~

The 28 Rust tests include ten encoded-message integration tests. They cover delayed and duplicate traffic, loss of acknowledgments, a hidden accepted revision, election by a nonvoter, a split with an isolated writer, two successive failures, missed close, explicit leave and readmission, stale records, and malformed certificates. The separate codec test checks every authority action with 64 UIDs against the 1,200-byte envelope limit.

[Loopback results](loopback.jsonl) record one run per condition with the release binary. Each surviving process ran for five seconds. Stops ended selected processes at 1.5 seconds without sending a leave. The explicit leave case kept the departing process alive. Checks require all survivors to agree on writer and term, retain their indices, and send live state after three seconds.

| Peers | Fault | Surviving peers | Writer index | Peak bits per rolling second | Ledger deferrals |
| ---: | --- | ---: | ---: | ---: | ---: |
| 8 | None | 8 | 0 | 128,136 | 2 |
| 8 | Founder stops | 7 | 1 | 132,792 | 1 |
| 8 | Founder and first backup stop | 6 | 2 | 144,568 | 1 |
| 8 | Three voters stop including founder | 5 | None | 117,520 | 27 |
| 8 | Founder leaves explicitly | 7 | 1 | 132,672 | 7 |
| 64 | Founder stops, eight cells | 63 | 1 | 139,936 | 4 |

No recorded process exceeded the 200,000-bit rolling limit or reported send or decode failures. Deferrals count all frame classes. A deferred frame may be dropped or retried according to its class. These short runs do not establish a latency bound or a loss rate. The timing and deferral counts vary with host scheduling.

## Limits

- This is an in-memory protocol for trusted peers. The commit mask is the proposer's report of acknowledgments. There is no authentication or independent proof of the votes. All participants must use the same roster order, session identifier and limits.
- A partitioned peer can reconnect with its process state intact. A cold restart loses promises, acceptances and ballot counters. Never start a fresh instance under a previously used identity in a live session. Start a new session after state loss. For new sessions, [persistent voting and cold restart](../persistent_voters/) are available separately. Log compaction remains open.
- The five seats stay fixed. A separate [durable mode](../voter_replacement/) supports automatic voter replacement. Explicit transfer to a named successor remains open. Three unavailable voting seats can block administrative changes indefinitely.
- The replicated object is the session record. Marker creates, deletes and the retained-item cap still use the existing peer protocol. Concurrent claims on the last marker slot are outside this integration. No election rebases the world or restores objects missing from every reachable peer.
- These measurements use Linux loopback. Android hardware, radio links, WAN federation and continuous membership churn remain untested.
