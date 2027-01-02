# Spatial networking runtime

A Rust peer owns one UDP multicast socket, one transport and one worker. Use it in a trusted IPv4 group. The core needs no camera, Android service or game engine. Run on Linux first. Android has a source path for the socket operations. It has not been cross-compiled or measured here.

## Run

From the Rust workspace with a recent stable Rust toolchain (1.97 or later), run the tests and four synthetic checks. The loopback interface must support multicast. Each invocation chooses a process-specific port.

~~~sh
cargo test --locked --release -p ar_runtime -p ar_net
cargo run --locked --release -p ar_runtime --example loopback -- 8 lobby 1
cargo run --locked --release -p ar_runtime --example loopback -- 8 fixed 1
cargo run --locked --release -p ar_runtime --example loopback -- 64 fixed 1
cargo run --locked --release -p ar_runtime --example loopback -- 64 fixed 16
~~~

The example waits for every directed pose pair, submits one distinct input from each peer and checks origin, sequence, coverage, duplicates and error counters. It checks a short functional window on one host. Skipped ticks and rolling charges vary across runs. Nothing here certifies a network deadline.

## Choose one session profile

| Membership | Bootstrap | Use |
|---|---|---|
| Lobby | Unique UIDs, one founder, single group | 2–8 players. Candidates automatically request admission. The leader handles JoinRequest with Admit, watches pacing and hearing, then calls Start. The match closes new admission. |
| Fixed | Agreed player count and distinct zero-based indices | 2–64 players. Set cell on each peer to its group address for two-tier delivery. No authority or markers. |
| Voting | Identical ordered roster of 5–64 distinct UIDs and one private store per peer | Shared points and automatic succession. First listed peer starts as writer. Three of five votes decide a revision. Cell number is the seat modulo the number of cells, rounded up from players divided by eight. |

The modes are separate startup choices. This interface does not convert an eight-person lobby into a durable cell match. Use the same session seed, port and session group for peers in a match. Never reuse the group and port for unrelated traffic. Voting reserves the following multicast addresses in the same /24 for cells. Start with Config::loopback, then choose a real unicast interface address and multicast addresses for a physical LAN. Loopback uses TTL 0, other interfaces TTL 1. Routed links require a separately validated forwarding policy. No discovery, authentication, radio control or gateway is provided.

## Integrate a renderer

1. Start Runtime on a control thread. Keep one handle per peer and a reusable Frame for the renderer. Check running() and collect worker errors with shutdown(). Store initialization, resume and shutdown may block.
2. Convert each estimator output to the agreed mission frame, in meters, with quaternion WXYZ and velocity in m/s. Supply latitude and longitude in degrees, ellipsoid height and circular and linear errors in meters. Convert orthometric heights first. Call publish(captured, avatar) using a Rust Instant on the same device and after startup. Map device sensor timestamps to that clock before submission. No offset estimation, prediction, geoid model or world registration is supplied.
3. Call tracking_lost() on a lost fix. Never synthesize a new timestamp for an old pose. The worker samples the latest slot at the publication rates. Default local expiry is 250 ms. The two-second wire lifetime starts at capture. Stopping publication does not withdraw previously sent observations. Expire remote tracks in the application too.
4. Check Status.capabilities before issuing commands. Poll the returned Receipt with try_recv. A full queue rejects the call. An accepted command may still be awaiting transmission or a vote. Track durable marker indications and the confirmed map. Preserve IDs and seating epochs. Never extrapolate across a change of identity or frame.
5. Call drain(&mut frame) every display frame. It replaces previous deliveries, indications and diagnostics. Retain the last usable pose between drains. Remove it on TrackEnded. Frame.lobby_map holds live geographic fixes and WXYZ orientations. Event packets omit local XYZ, including InputDelivery.pose[0..3]. Use the geographic fix for their position. Frame.markers holds durable records including tombstones. Hide absent maps and reject points whose frame is unknown. Only draw from a confirmed snapshot. Treat a stopped worker as unavailable even if the last status looked healthy.
6. Submit Leave or Close where permitted and allow the protocol time to send before shutdown. Dropping a handle stops local I/O immediately and can discard queued work. A restarted voting peer must reopen its own directory with Store::Resume. Never automatically replace an unreadable or missing store. A volatile lobby has no persistent recovery.

The worker uses a 90 Hz monotonic deadline, skips missed opportunities and processes at most 16 application commands per opportunity. It accepts 64 queued commands. Latest poses coalesce per member. Separate event, indication and diagnostic queues hold 256 each, evict oldest entries and count losses in output_drops. Watch protocol drop counters separately. Status snapshots use short mutex sections. This is neither lock-free nor allocation-free. Durable file synchronization can stall the worker.

GNU/Linux supports a receive vector of up to 16. The default reads one packet. Android uses bounded nonblocking reads and requires the application to provide network access and multicast reception on its selected interface. Other systems use a single timed receive. Sends are individual. The ledger assigns 200,000 bits per rolling second, including 56 bytes of modeled overhead per datagram. It reserves 86,184 urgent bits and shares 32,000 bits for repair. It does not measure RF airtime.

Voting reserves enough state sequence numbers for 7,776,000 send opportunities per open and stops before reuse. Resume holds the store lock for a one-second quiet interval before joining multicast. Unused sequence numbers are burned on restart. Repeated opens can exhaust the protocol sequence range. Treat this as a prototype session limit.

## Hardware qualification

Use a separate generator for seven remote peers before replaying 63. Compare replay alone, estimator only, renderer only and both together. Log actual capture, socket arrival, drain and optical presentation per input while varying receive limits 1, 4 and 16. Exercise tracking loss, pause, thermal load, reconnect and writer loss. The current counters do not provide kernel arrival or optical timestamps. Those require additional instrumentation. The standalone host benchmark measures a different consumer and send policy.

## Input identity after restart

Run the same revision on every peer. Use a fresh session when upgrading. In a shared-object voting session the already persisted boot counter selects a block of one million sequence numbers. Offset zero is the empty summary. Offsets 1 through 999,999 are usable. Boot zero starts at 1, the first resume starts at 1,000,001. The marker namespace starts at 500,000,000. Boot 500 is refused. The avatar reservation usually runs out first. On range exhaustion, send_input refuses new inputs. Create a new session before exhausting either space.

After seeing a new event or summary, a continuously running receiver retires older blocks. It can repair holes inside the new block without requesting the skipped numbers. The tradeoff is that late old inputs are discarded, including an old input never received. Use owner, sequence, session and seating together as the event key. The receive history is in memory. An application requiring exactly-once effects across receiver restarts needs a durable record of applied operations. A fresh receiver has no such protection against a replay arriving before synchronization.

Fixed and single-group peers have no persistent boot counter. For compatibility they infer a restart from reuse of a sequence with a strictly later onset, and retain the old onset boundary. Clock rollback or previously unseen old inputs make that heuristic ambiguous. Restart a volatile group under a new session identity if continuity matters.

When the estimator reports tracking loss the worker stops reusing the last pose. Captures dated before the loss are rejected on resubmission. The renderer remains responsible for fading tracks, discarding pre-loss display state and validating the transform after relocalization.
