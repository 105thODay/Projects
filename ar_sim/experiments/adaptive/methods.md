# How to reproduce the experiment

This is a standalone C++17 study of the Rev 9 simulator in [ar_sim](../..). The source under test came from e7ac423. The branch was created from b17d6dd after two intervening Rust and Android changes. Neither changed the C++ reference. The study adds no dependency to the reference build or to the Rust harness.

## Commands

Run these from `ar_sim/experiments/adaptive` on Linux with Bash, GNU patch, xargs, g++, Python 3.11+ and the two packages in `requirements.txt`. The reference run used Linux x86-64, g++ 14.2.0 with contraction disabled, Python 3.12.16, NumPy 2.3.5 and Matplotlib 3.10.8. Use a fresh environment and several GB of scratch space. Full reproduction uses hundreds of CPU-intensive simulations. Change JOBS to match the host.

```bash
python3 -m venv /tmp/ar-study-env
source /tmp/ar-study-env/bin/activate
python3 -m pip install -r requirements.txt
work=$(mktemp -d)
JOBS=4 bash reproduce.sh "$work/full"
```

For a quick build, smoke checks and a single matched set of inputs, use the following commands. Full reproduction also runs these checks.

```bash
work=$(mktemp -d)
bash build.sh "$work"
g++ -std=c++17 -O2 -ffp-contract=off -Wall -Wextra -I../.. checks.cpp -o "$work/checks"
"$work/checks"
python3 test.py "$work/trial"
python3 - "$work" <<'PY'
from pathlib import Path
import sys
from run import launch
for arm in ('B0', 'B1', 'C', 'D'):
    launch(Path(sys.argv[1]), ('primary', 1001, arm, 5))
PY
```

To reanalyze the published observations without compiling or resimulating, copy the input tables to a new directory. The fit and plotting code never reads from the network.

```bash
out=$(mktemp -d)
cp results/{runs.csv,windows.csv.gz,senders.csv.gz} "$out"
python3 analyze.py "$out"
python3 charts.py "$out"
for name in intervals.csv guards.csv cost.csv interpolated.csv summary.csv maneuvers.csv; do
    cmp "results/$name" "$out/$name"
done
cmp <(gzip -dc results/mismatches.csv.gz) <(gzip -dc "$out/mismatches.csv.gz")
```

The independent stock regression uses the repository's original study driver in a scratch directory.

```bash
ref=$(cd ../.. && pwd)
reg=$(mktemp -d)
cp "$ref"/*.{cpp,hpp} "$ref/build.sh" "$reg/"
(cd "$reg" && bash build.sh && ./ar_sim analytic && ./ar_sim codec &&
    python3 "$ref/tools/proposed64_manet.py" ./ar_sim &&
    cmp proposed64_manet.md "$ref/proposed64_manet.md")
```

## Model boundary

The experiment overlays [a patch](simulator.patch) on a disposable copy of the C++ sources. It exercises the existing encoding, revision, pending-state, rolling admission, MANET contention, three-copy urgent delivery and common repair paths. It shares a frame across multicast publish events to reduce queue copying. The sender evaluates candidate wire bytes locally. The CPU time for evaluating policies and encoding candidates is unmodeled. A cached state encoding is reused across the cell and session tier. The positional scorer reads the decoded horizontal position and velocity. The reference alignment loop retains the simulated scalar yaw from the sender, without a quaternion round-trip.

All 64 senders multicast to a fixed roster. Each has seven cell mates and 56 outside-cell viewers. The 15 Hz cell stream retains its priority over the session stream. The session tier reaches all participants directly. The all-class limit is 200,000 bits per sender per rolling second, including reserves of 86,184 urgent bits and 32,000 repair bits. The 5 Hz control stream carries summaries. All inputs are session-wide. The reference's in-cell calibration messages and real repair requests compete for resources. No cell move, leader relay, WAN path, cloud service or hardware radio was simulated. The WAN federation and anchor consensus protocols are outside this test.

Each run has 75 seconds of traffic. Only urgent inputs stop during the last ten seconds. They begin after five seconds and follow the reference 1 Hz mean renewal process with 154 ms minimum spacing except in the synchronized erasure case. The MANET model serializes one-hop emissions on a single 20 Mbit/s channel. Per-frame radio latency is uniform from 0 to 14 ms before ordering, contention and propagation. All radio and sensor numbers are simulation assumptions. No device performance is inferred.

## Exogenous inputs

* The same seed and scenario generate identical paths, initial alignment, sensor noise fields, input schedules, opportunities and display phases. Time-indexed loss keys use the directed link and actual transmit tick. The radio latency draw uses sender, operation, session flag and encoding completion tick. A shift in transmission time can change the realized loss. Link spells are indexed by transition time, so taking a different route through the event queue does not advance another link's noise. The independent input stream and the fixed-rate alignment drift draws retain the reference sequencing.
* Each synthetic 40-second cycle has two mirrored halves. It starts with a walking reversal, stops at 5 s, restarts into a sprint at 7 s, cuts at 10 s, reverses at 12 s, stops at 15 s and resumes walking at 16.5 s. Walking and sprint speeds are 1.4 and 4 m/s. Linear velocity ramps limit horizontal acceleration to 6 m/s². Rotation and phase vary by sender. This is a maneuver-rich script, not a population estimate of wearer behavior.
* Horizontal position includes reference alignment error and 0.02 m per-axis Gaussian noise. Velocity is an 80 ms trailing displacement estimate with 0.08 m/s per-axis noise. The derivative is taken from the scripted track as a delayed sensor surrogate. The policy only receives its noisy output. Pose yaw adds 0.005 rad noise. The navigation cases raise position and velocity noise to 0.35 m and 0.65 m/s for one second per twelve seconds per sender. A local quality flag informs C. The common positioning function retains its own correlated far errors and relative near errors.
* Each display extrapolates with the difference of two simulated clock biases. Each clock has an initial offset within ±400 μs and a rate error within ±6 ppm. Clocks affect the projection interval. True simulator time controls the ledger, scheduling and reference alignment eligibility. The measurement is not a clock synchronization test.
* The original script aligns heading to the direction of motion, retaining the preceding velocity while stopped. A reversal can produce a nearly instantaneous half turn. A separate post-hoc condition uses smooth turns of 0.8–1.33 s and continuous scan motion at the same positions, velocities, input times and noise draws. It changes the scan waveform slightly to make the 40 s seam continuous. It is a sensitivity analysis using the same seeds.

## Policies

The first valid sample requests a charged publication for every arm. A phase offset per sender staggers the first complete block. Requests in partial blocks at the run boundaries are counted as they occur. A request sets a pending flag. An unsent report can be replaced with a newer revision and a later request can coalesce with an earlier one. Admission happens at the normal 90 Hz opportunity. A and B0 share a single packet history.

| Arm | Request rule | Display rule |
|---|---|---|
| A | B0 | Hold the latest accepted position |
| B0 | Independent 3 Hz timer after valid startup | Constant velocity |
| B1 | Sample 3 of each five-sample block | Constant velocity |
| C | Earliest of slots 2 and 3 with positive gain above cutoff, else slot 4 | Constant velocity |
| D | Same choices as C with a discrepancy cutoff | Constant velocity |

The sweep uses four- and six-sample blocks centered at slots 2 and 3 respectively, with the same one-slot flexibility. All candidate scores use the measured encoded cost, including 28 bytes each for UDP/IPv4 and modeled authentication. A multicast emission is charged once at transmit start. C uses a short history of actual transmitted reports. It does not read receiver state, future motion, future draws or per-receiver acknowledgments. The delay and loss priors remain frozen in stress conditions.

For D, project the last transmitted quantized track and the candidate to three midpoint times across 333 ms following the calibrated mean delay. Average their squared horizontal displacement and divide by candidate kilobits. For C, do the following.

1. Use a constant-velocity local estimate corrected by the current observation. Increase the prior variance with recent squared velocity innovations. Use the indicated position and velocity observation variances to downweight poor fixes. The posterior mean represents motion in the local navigation frame. The same absolute navigation error is present in both alternatives.
2. Project to each midpoint for delays 6 ms either side of the mean. Weight the last three transmitted tracks as possible receiver histories with a 3% independent miss prior. Put remaining mass on the oldest available track. Add small clock variance terms proportional to squared speed.
3. Subtract candidate squared error from the weighted prior squared error relative to the same local estimate. The common future covariance cancels. Multiply by 0.97 for delivery, average and divide by kilobits. This is a heuristic expected reduction. It has no per-link covariance calibration or individualized viewer weighting.

The [protocol](protocol.md) defines calibration and adoption thresholds. The first five pilots set the slot-2 cutoffs and mean delay. The remaining five check score ranking using forward truth after the decision. Those offline scores never enter the scheduler. The broader multiple-update credit policy remains a separate question.

## Conditions

| Key | Changes from primary |
|---|---|
| primary | 3% independent link loss, active alignment |
| mechanism | No loss and perfect fixed alignment, with the same noisy observations |
| burst | 3% mean loss in exponentially distributed bad spells averaging 22 ms |
| loss10 | 10% independent loss |
| outage | 100 ms shared blackout every 10 s, first at 7 s, no other loss |
| crowd | Synchronized motion, normal inputs, no random loss |
| erased | Synchronized motion and inputs every second, two urgent copies erased |
| nav | Clusters across cells, degraded fixes, no random loss, position frame revision |
| navburst | Navigation case with the burst channel |
| smooth | Primary with the post-hoc heading sensitivity model |

In navigation cases a known frame translation of (25, −10) m at simulation time 35 s is applied to the encoded state pose and inverted on decode by epoch. The internal frame remains fixed. The geodetic fields still refer to the original physical position. Only state messages participate in this test. Distribution, authority, orientation changes and acceptance of a new session origin are not evaluated.

## Scoring

At the start of every viewer's 90 Hz frame, take the newest accepted revision and viewer alignment. Add 30 ms less one display period for modeled rendering and scanout. Compare with truth at the resulting photon time, including the last interval when no later revision arrives. The integrated error includes the viewer transform, publisher position error and motion. The motion-only diagnostic replaces the reported starting position with its true position and keeps the reported velocity and projection interval. Neither error is a subtraction of percentiles. Angular jumps measure the change between the two most recent accepted tracks projected to the same instant, in horizontal bearing. All cross-cell estimates are scored regardless of display visibility.

Each run has 19,353,600 ordered cross-cell frames. The reported P95 is the nearest-rank percentile within a run, rounded to millimeters. Summary tables average the run percentiles equally. Each paired interval resamples 30 independent seeds, retaining all within-run correlations. Secondary intervals are descriptive without multiplicity correction. Missing tracks count against tolerance and are excluded from position quantiles. No result is dropped for a spending miss. The full 500 ms maneuver windows contain 45 frames. Sustained recovery is the first of ten consecutive in-tolerance frame starts spanning 100 ms, including windows already in tolerance.

Urgent outcomes use the reference publication endpoint with its 30 ms display allowance and 1 ms uncertainty. A 100 ms deadline miss remains a failure even if a later repair succeeds. These deadlines apply to discrete inputs. Position age is the extrapolation horizon of a different stream.

## Reading the results

Use `scenario,seed,arm,block` as the run key. In the raw tables the pilot uses `primary` with seeds 101–110. The main analysis always uses 1001–1030. Only the summary relabels those first ten seeds as `pilot`. Block length 5 means nominal 3 Hz for B1, C and D. B0 has the independent timer and uses 5 as a table key. The sentinel −1 means unavailable. Full event and decision logs are regenerated in the scratch directory for the pilots and navigation seed 1001. A simulator tick is 1/9 µs.

| Table | Contents |
|---|---|
| [runs.csv](results/runs.csv) | One row per unique run. Includes frame counts, errors, age, urgent outcomes, alignment eligibility, channel load, state and repair counters, plus two deterministic trace fingerprints. |
| [senders.csv.gz](results/senders.csv.gz) | One row per run and sender. Session state bits, transmissions, largest charged packet in bits, all-class rolling peak and total bits, request counts including startup, and the three timing choices excluding startup. |
| [windows.csv.gz](results/windows.csv.gz) | Maneuver outcomes per run. Group `all` counts each complete window once. `kind` splits them into stop, restart, cut and reversal (1–4). `phase` is the one-based slot of the first sample on or after onset. |
| [summary.csv](results/summary.csv) | Means across runs except counts of matches, sender misses, urgent failures, obligations, lost events, missing frames, violations, wire errors, shed fixtures, repair requests, repairs and unrecovered windows, which are sums. Failure percentage pools obligations. Fields beginning with `max_abs_` are extremes. |
| [intervals.csv](results/intervals.csv) | Signed differences in the order printed, their 95% paired percentile bootstrap bounds, and the number of strictly positive differences. Lower error, age and duration are better. Higher eligibility is better. |
| [maneuvers.csv](results/maneuvers.csv) | Primary five-slot run means by maneuver and phase, including the total number of complete windows. |
| [cost.csv](results/cost.csv) and [mismatches.csv.gz](results/mismatches.csv.gz) | Aggregate and individual comparisons to B1 at the same nominal rate. The latter lists every sender outside tolerance, with signed excess or shortfall in bits. |
| [interpolated.csv](results/interpolated.csv) | C and D at each seed's aggregate B1 3 Hz bit cost. These are linear estimates between observations. |
| [guards.csv](results/guards.csv) | Differences use C minus B1 here. The `other_limits_ok` column excludes the separately tested transmission cost and efficacy requirements. |
| [ranking.csv](results/ranking.csv) and [quality.csv](results/quality.csv) | Pilot rank check and first-slot-choice behavior under unreliable observations. |
| [yaw_audit.csv](results/yaw_audit.csv) | Selected diagnostic replays with and without wrapping the near-peer yaw residual. Records the worst viewer on each replay. Viewer identity can change. |

### Counter definitions

* `frames` counts cross-cell estimates with a track. `worst_m` is the maximum of the 64 viewer P95s. `hold_m` is A on B0 packets only. `jump_deg` is the P95 bearing change on frames with a replacement track and a predecessor. `outside_frac` is the full cross-cell fraction above 0.50 m motion-only error or missing. `stale_ms` is the longest consecutive missing or over-500-ms-old span for any such pair. The age percentiles include the simulated clock offsets.
* In the windows, `outside_ms` averages time beyond motion tolerance per 500 ms window. `recovery_ms` averages time to the beginning of a sustained return among windows that recover. `unrecovered` counts the rest. In the run table `unrecovered` is the reference count of unapplied events around outages, a separate measure.
* `near` counts current cross-cell observations within 5 m at 15 Hz. `eligible` requires a report no more than 500 ms old and proximity at its sample time. `anchor_gap_ms` is the longest completed wall-clock interval from a failed check to the next eligible check of that pair. It includes intervening time outside 5 m and omits gaps still open at the end. Use `eligible_pct` for the decision.
* `kbps` is session-state bits divided by 64 senders, 75 s and 1,000. `peak100` counts session emissions across the whole network in the busiest rolling 100 ms, including startup. `rolling` is the largest per-sender total over any rolling second in bits. `air_pct` covers all classes. `accepted` counts state revisions accepted across viewers. `delivered` counts successful recipient deliveries at the channel, before any revision rejection. These are work counts, with no estimate of processor utilization.
* In the run table `requests` counts repair requests, `repairs` counts repair frames, `shed` counts overwritten pending fixtures and `control` counts emitted summary fixtures. With background repair disabled, only control fixtures can be overwritten. `delay_s` is mean request-to-photon delay for accepted cross-cell updates. It excludes waiting for the next request. `trace` fingerprints transmit and acceptance events, while `input_trace` fingerprints the input schedule.

### Verification notes

The stock 72-run output reproduced [the reference table](../../proposed64_manet.md) byte for byte (SHA-256 `6b6d74f9f847b1649ce310bad755280a26e861ac9a10813b7a51ad6769235068`). This is a regression check of the unmodified harness, separate from the new motion and observation model.

The calibration check compares complete pilot B1 seed 101 outputs, including per-decision and per-event logs, byte for byte. Five selected original-heading replays with added telemetry are checked against the original metric, window and sender tables. During analysis a rounding issue split a small number of maneuver windows on seed 1015. The counter now identifies windows by rounded onset time. All ten primary and rate-sweep configurations on that seed were rerun and checked for byte-identical run metrics. Collection checks every complete window group for 45 frames per window in aggregate, along with sender totals and paired input invariants. Only the corrected counts are published.
