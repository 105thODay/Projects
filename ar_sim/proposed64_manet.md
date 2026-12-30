# The proposed 64-participant configuration, run as one (MANET channel model, 20 Mbit/s)

6 seeds of 30 s per row, 10 s drain. Participant 0 changes cell on hearing at 15 s. Switch time is min / median / max.

| session-wide share | test | late | never shown | worst input to effect | mover's inputs late | inputs switch after | position age P95, cell / session | worst rolling second; channel |
|---|---|---|---|---|---|---|---|---|
| 100 % | normal, two erasures | on time | 0 | 90 ms | 0 of 3196 | 0.25 / 0.38 / 0.80 s | 82 / 358 ms | 138 kbit; 26 % busy |
| 100 % | each cell fires strings, two erasures | on time | 0 | 90 ms | 0 of 0 | 0.25 / 0.38 / 2.11 s | 82 / 359 ms | 166 kbit; 26 % busy |
| 100 % | all 64 fire at one instant, two erasures | on time | 0 | 99 ms | 0 of 3024 | 0.28 / 0.39 / 1.17 s | 82 / 359 ms | 104 kbit; 26 % busy |
| 100 % | 3 % loss | 12 of 376551 (0.00 %) | 0 | 1.08 s | 0 of 3196 | 0.32 / 0.38 / 1.13 s | 85 / 361 ms | 139 kbit; 26 % busy |
| 100 % | 10 % loss | 397 of 376551 (0.11 %) | 0 | 2.06 s | 5 of 3196 | 0.26 / 0.43 / 0.58 s | 98 / 445 ms | 138 kbit; 26 % busy |
| 100 % | 100 ms blackouts | 3843 of 376551 (1.02 %) | 0 | 624 ms | 29 of 3196 | 0.25 / 0.34 / 0.60 s | 84 / 360 ms | 136 kbit; 26 % busy |
| 50 % | normal, two erasures | on time | 0 | 90 ms | 0 of 1732 | 0.25 / 0.36 / 0.52 s | 82 / 358 ms | 141 kbit; 26 % busy |
| 50 % | each cell fires strings, two erasures | on time | 0 | 90 ms | 0 of 0 | 0.25 / 0.53 / 3.37 s | 82 / 359 ms | 166 kbit; 26 % busy |
| 50 % | all 64 fire at one instant, two erasures | on time | 0 | 99 ms | 0 of 1706 | 0.27 / 0.39 / 1.32 s | 83 / 359 ms | 130 kbit; 26 % busy |
| 50 % | 3 % loss | 3 of 209202 (0.00 %) | 0 | 910 ms | 0 of 1733 | 0.39 / 0.46 / 1.20 s | 87 / 362 ms | 148 kbit; 26 % busy |
| 50 % | 10 % loss | 203 of 209211 (0.10 %) | 0 | 1.70 s | 2 of 1742 | 0.42 / 0.78 / 2.33 s | 100 / 448 ms | 150 kbit; 26 % busy |
| 50 % | 100 ms blackouts | 1832 of 209201 (0.88 %) | 0 | 570 ms | 16 of 1732 | 0.26 / 0.34 / 1.21 s | 84 / 359 ms | 156 kbit; 26 % busy |
