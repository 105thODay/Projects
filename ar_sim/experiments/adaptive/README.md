# Adaptive position publication in a 64-player AR session

**Recommendation · Keep fixed 3 Hz session publication and predict at the receiver.** Choosing a better moment to send a report reduced motion error during maneuvers. The experiment did not establish the required improvement in the position that a remote wearer sees, and the policies missed the per-sender bandwidth match.

[Decision protocol](protocol.md) · [Reproduction and data dictionary](methods.md) · [Run summaries](results/summary.csv) · [Paired intervals](results/intervals.csv) · [Decision checks](results/guards.csv)

## What the experiment tested

Each of eight cells held eight players. Each player sent local state at 15 Hz. For the session stream, the fixed schedule (B1) requested the third of every five new samples. The uncertainty rule (C) could choose one sample earlier or later according to expected error reduction per transmitted kilobit. The discrepancy rule (D) could make the same choice using only the disagreement between tracks. All three used the same constant-velocity receiver.

The primary test had 3% independent loss, active cooperative alignment, noisy position and velocity, and 30 paired seeds. At each 90 Hz display frame, the scorer compared the displayed track with the peer's true position at modeled light output. Each run covered 3,584 ordered cross-cell pairs for 60 active seconds. We averaged the 30 within-run 95th percentiles (P95) and resampled whole seed pairs for the intervals. Each run contributes one observation to the primary comparison.

| Primary condition | Integrated P95 | Motion-only P95 | Motion P95 in first 500 ms | Age P95 | Session kbit/s per sender |
|---|---:|---:|---:|---:|---:|
| A · Hold B0 packets | 3.300 m | — | — | 411 ms | 9.692 |
| B0 · Independent timer with prediction | 3.109 m | 0.371 m | 0.395 m | 411 ms | 9.692 |
| B1 · Sample-aligned fixed timer | 3.208 m | 0.332 m | 0.370 m | 381 ms | 9.677 |
| C · Uncertainty | 3.536 m | 0.304 m | 0.258 m | 449 ms | 9.656 |
| D · Discrepancy | 3.315 m | 0.312 m | 0.282 m | 455 ms | 9.661 |

**Receiver prediction helped on the same packets.** Replacing hold with projection on B0 transmissions reduced integrated P95 in all 30 seeds. The mean reduction was 0.191 m (95% interval 0.178 to 0.203 m). The B0 versus B1 interval includes zero. These data do not settle which fixed timer to use.

**Adaptive timing did not clear the decision threshold.** Integrated P95 fell in 11 of 30 pairs. The mean B1 minus C reduction was **−0.328 m** (95% interval −0.743 to +0.021 m). The interval includes zero and falls short of the required lower bound above +0.10 m. The paired median was −0.078 m. C also missed the requirement for an advantage over D (D minus C −0.221 m, interval −0.460 to −0.044 m). The size and sign of the mean difference depend strongly on the simulated heading.

![Per-seed integrated error reduction and uncertainty for original and continuous heading](results/paired.svg)

## Where the motion estimate improved

The motion-only diagnostic starts the track at its true sampled position and retains its reported velocity and age. It isolates extrapolation error. A wearer also sees the effects of both participants' navigation errors and the viewer's heading.

* **First 500 ms after a maneuver.** C reduced motion-only P95 by 0.112 m on average (0.108 to 0.117 m). It helped in all 30 pairs. Mean time beyond 0.50 m fell from 4.96 to 3.04 ms per window. However, 69 C windows and 12 B1 windows ended without a sustained return to tolerance. Integrated P95 in those windows went from 3.191 to 3.521 m.
* **Timing of the maneuver.** The largest motion gain was 0.208 m when the first sample after onset was slot 2. At slot 5 the sender had already spent its request and C was 0.032 m worse. On the primary runs, C chose the early, middle and late slots 31.2%, 4.8% and 64.0% of the time.
* **All frames.** Motion-only P95 improved by 0.028 m (0.027 to 0.030 m), but the fraction beyond 0.50 m rose from 1.339% to 1.461%. P95 age increased by 68 ms. A better 95th percentile can coexist with more large misses.
* **Fixed alignment and no loss.** All three diagnostic seeds met both spending checks for C. B1, C and D averaged 0.290, 0.245 and 0.253 m integrated P95. This isolates a small timing benefit under much easier conditions.

![P95 motion error by maneuver type and timing within the five source samples](results/maneuvers.svg)

## How close was the bandwidth match?

C spent 0.214% less on session state overall. Every primary seed met the 1% aggregate tolerance. **Zero of 30 seeds met the full sender-by-sender rule.** Of 1,920 sender pairs, 189 spent too much and 332 spent too little. The largest absolute deviation was 6.04%. Actual transmissions differed even with one request per block. Queuing can combine requests and the encoded packet lengths vary. Startup, warm-up and drain were all charged.

The [sender records](results/senders.csv.gz) retain all comparisons. The [exceptions](results/mismatches.csv.gz) include both directions. No traffic was padded and no seed was removed. A second comparison interpolated each seed's measured 2.5, 3 and 3.75 Hz results at its B1 3 Hz aggregate cost. The resulting B1 minus C reduction was −0.323 m (95% interval −0.728 to +0.019 m). This checks the aggregate comparison only. The equal-per-sender question remains open.

![Observed charged traffic and P95 errors for the three request rates](results/sweep.svg)

## What happened inside the alignment loop?

The original synthetic motion tied heading to velocity. A reversal could flip heading by nearly 180° between a 960 Hz relative fix and the report it was paired with. The alignment loop projects translation between the timestamps and compares yaw directly. A large yaw error can displace a distant peer by many meters even when the velocity predictor works.

In [a replay of seed 1030](results/yaw_audit.csv) with C, viewer 51's first logged large residual was 3.146 rad. The relative fix preceded the state sample by just 523 µs. That viewer's P95 was 63.504 m. Wrapping the yaw residual at ±π still left 63.422 m. The pilot paired standard deviation of 0.134 m gave a projected 0.048 m half-width. The much larger spread in the primary sample makes that pilot projection unreliable.

**Exploratory sensitivity.** With continuous heading through turns, mean integrated P95 was 2.978 m for B1 and 2.956 m for C. The estimated reduction shifted to +0.023 m (−0.021 to +0.066 m), still short of the 0.10 m target. The motion-only maneuver reduction remained 0.114 m. On seed 1007, the worst viewer’s P95 with C fell from 59.706 to 4.486 m. The same 30 seeds, paths and cutoffs were reused. This sensitivity cannot replace the original comparison or serve as independent validation. Both heading models are synthetic.

## Checks on the rest of the system

* In the primary comparison, B1 and C missed 179 and 185 of 7,305,417 urgent recipient deadlines, respectively. All were ultimately applied. Both had zero misses across 725,760 obligations with synchronized inputs and two erased copies. At the same 3% mean loss in 22 ms bursts, the three diagnostic seeds produced 8,337 and 8,335 failures in 734,706 obligations. Loss clustering matters for a 100 ms urgent deadline.
* Across all 522 runs the largest all-traffic rolling second was 155,048 bits per sender against a 200,000-bit ceiling. No wire or rolling ledger check failed. B1 and C both used 27.13% modeled airtime in the primary condition. They averaged 23,994 and 23,995 control summaries per run and emitted 186 and 194 repair frames across the 30 seeds.
* The primary in-cell P95 rose by 0.361 m, exceeding the 0.05 m limit. The same limit failed under synchronized erasures and both navigation stress conditions. Mean cross-cell anchor eligibility within 5 m fell from 89.66% to 89.36%, inside the 1 percentage point allowance. Neither policy lost a position estimate during the scored frames.
* [On navigation seed 1001](results/quality.csv), C requested early on 318 of 960 poor fixes versus 906 for D. On ordinary fixes the corresponding rates were 32.6% and 34.3%. The [pilot ranking check](results/ranking.csv) found high offline gains in the top quintile for both scores and little separation at the bottom. These diagnostics show how C reacts to noisy observations. They do not establish an improvement in displayed position.

## Scope and next test

The 522 runs comprise 30 pilots, 120 primary runs, 72 stress runs, 180 additional rate points and 120 exploratory heading runs. A uses B0's packet history. The original 72-run regression, deterministic repeats and telemetry replays are separate. [Methods](methods.md) explains how to reproduce the study or reanalyze the compact results without rerunning the simulator.

This is a one-hop C++ simulation with fixed membership, a modeled 20 Mbit/s channel and synthetic navigation. It provides no hardware measurement or evidence about leader relays, cloud federation or geographic anchor consensus. Its position age is measured at modeled light output, so it is not directly comparable to the [original 358 ms session statistic](../../proposed64_manet.md).

The next experiment should pair time-aligned heading observations with recorded or independently validated turns, enforce an emitted-bit budget for each sender and use new seeds. A separate burst-credit policy could then test whether a sender should be allowed a second correction shortly after a maneuver.
