# AR networking experiments

The C++ studies use disposable builds of the Rev. 9 simulator. The Rust device and library implement the opt-in succession protocol separately. A result for one does not establish performance of the other.

| Study | Observations | Design decision |
| --- | ---: | --- |
| [Publication timing](adaptive/) | 522 runs | Retain the fixed 3 Hz reference with receiver prediction. The adaptive policy missed the accuracy and per-sender cost criteria. |
| [Session authority](session_authority/) | 1,080 runs | Separate administration from direct live publication by every peer. |
| [Automatic succession](automatic_succession/) | 1,220 runs | Poll first, then require a majority for each administrative decision. |
| [Voter replacement](voter_replacement/) | 858 runs | Test a backup for an approved configuration change. Replacement remains simulation-only. |
| [Rust session writer](../../ar_sim_rs/experiments/automatic_succession/) | Six Linux loopback scenarios | Opt in with a shared roster of 5–64. Three of the first five voters must agree. Preserve live publication when decisions stall. |

The 64-process loopback test stops the founder in an eight-cell session. It checks agreement on a successor, stable indices, continued publication and the rolling bit budget. It does not exercise radio links, voter replacement, persistent restart or quorum-ordered marker edits. The default Rust constructor retains founder-only operation.

## Local checks

Run from the repository root on Linux. The study directories document prerequisites and full reproduction procedures. The short checks below compile the adaptive overlay, test paired inputs, check the two follow-on authority archives and replay 18 selected trials. Use a temporary build directory to keep generated files outside the repository.

~~~sh
set -eu
build=$(mktemp -d)
bash ar_sim/experiments/adaptive/build.sh "$build"
python3 ar_sim/experiments/adaptive/test.py "$build/trial"
python3 ar_sim/experiments/check_authority.py --build
cd ar_sim_rs
cargo test --locked --release -p ar_net -p ar_device -p cot_draft
cargo build --locked --release -p ar_device
python3 tools/succession_smoke.py --full
~~~

For the original authority pilot, run its [analysis](session_authority/README.md) in a disposable checkout because it rewrites the summary files. Real-time loopback totals vary by run. Compare the protocol outcomes and bounds, not exact deferral counts.

## Integration replay

The [initial run](../../ar_sim_rs/experiments/automatic_succession/loopback.jsonl) and [integration replay](../../ar_sim_rs/experiments/automatic_succession/loopback_repeat.jsonl) used the same Rust source and six scenarios. All writer outcomes and survivor counts matched. After the founder stopped in the 64-process scenario, all 63 surviving processes agreed on index 1. The maximum sender charge was 139,936 bits in a rolling second on the first pass and 136,800 on the second. Each pass recorded four deferrals in that scenario. This check establishes repeatability on one host. It supplies no failover latency bound.
