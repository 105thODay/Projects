# Session-wide inputs at 64 participants in 8 cells (MANET channel model, 20 Mbit/s)

Three 60 s seeds per row, with a 10 s drain so slow repairs finish. "Other cells" counts the obligations to participants outside the owner's cell.

| test | session-wide share | repair | obligations | late | never shown | other cells late | requests / repair frames | slowest input to effect | worst rolling second; channel |
|---|---|---|---|---|---|---|---|---|---|
| two erasures | 0 % | to each asker | 61012 | 0 (0.000 %) | 0 | none owed | 0 / 0 | 0.09 s | 136 kbit; 24 % busy |
| two erasures | 10 % | to each asker | 109508 | 0 (0.000 %) | 0 | 0 of 48496 (0.000 %) | 0 / 0 | 0.09 s | 136 kbit; 24 % busy |
| two erasures | 10 % | once to all | 109508 | 0 (0.000 %) | 0 | 0 of 48496 (0.000 %) | 0 / 0 | 0.09 s | 136 kbit; 24 % busy |
| two erasures | 100 % | to each asker | 549108 | 0 (0.000 %) | 0 | 0 of 488096 (0.000 %) | 0 / 0 | 0.09 s | 140 kbit; 24 % busy |
| two erasures | 100 % | once to all | 549108 | 0 (0.000 %) | 0 | 0 of 488096 (0.000 %) | 0 / 0 | 0.09 s | 140 kbit; 24 % busy |
| 3 % loss | 0 % | to each asker | 61012 | 3 (0.005 %) | 0 | none owed | 3 / 3 | 0.76 s | 132 kbit; 25 % busy |
| 3 % loss | 10 % | to each asker | 109508 | 4 (0.004 %) | 0 | 3 of 48496 (0.006 %) | 4 / 4 | 0.74 s | 142 kbit; 25 % busy |
| 3 % loss | 10 % | once to all | 109508 | 4 (0.004 %) | 0 | 2 of 48496 (0.004 %) | 4 / 4 | 0.62 s | 131 kbit; 25 % busy |
| 3 % loss | 100 % | to each asker | 549108 | 13 (0.002 %) | 0 | 11 of 488096 (0.002 %) | 13 / 13 | 0.77 s | 139 kbit; 25 % busy |
| 3 % loss | 100 % | once to all | 549108 | 17 (0.003 %) | 0 | 17 of 488096 (0.003 %) | 18 / 17 | 1.01 s | 142 kbit; 25 % busy |
| 10 % loss | 0 % | to each asker | 61012 | 56 (0.092 %) | 0 | none owed | 69 / 62 | 1.70 s | 138 kbit; 25 % busy |
| 10 % loss | 10 % | to each asker | 109508 | 108 (0.099 %) | 0 | 42 of 48496 (0.087 %) | 135 / 120 | 1.44 s | 131 kbit; 25 % busy |
| 10 % loss | 10 % | once to all | 109508 | 107 (0.098 %) | 0 | 48 of 48496 (0.099 %) | 136 / 120 | 2.01 s | 136 kbit; 25 % busy |
| 10 % loss | 100 % | to each asker | 549108 | 585 (0.107 %) | 0 | 521 of 488096 (0.107 %) | 736 / 657 | 2.13 s | 140 kbit; 25 % busy |
| 10 % loss | 100 % | once to all | 549108 | 544 (0.099 %) | 0 | 497 of 488096 (0.102 %) | 668 / 590 | 2.30 s | 135 kbit; 25 % busy |
| 100 ms blackouts | 0 % | to each asker | 61012 | 483 (0.792 %) | 0 | none owed | 483 / 483 | 0.83 s | 158 kbit; 25 % busy |
| 100 ms blackouts | 10 % | to each asker | 109508 | 756 (0.690 %) | 0 | 280 of 48496 (0.577 %) | 2757 / 805 | 5.83 s | 173 kbit; 25 % busy |
| 100 ms blackouts | 10 % | once to all | 109508 | 763 (0.697 %) | 0 | 280 of 48496 (0.577 %) | 763 / 453 | 0.83 s | 158 kbit; 25 % busy |
| 100 ms blackouts | 100 % | to each asker | 549108 | 4347 (0.792 %) | 0 | 3864 of 488096 (0.792 %) | 36246 / 4693 | 7.71 s | 174 kbit; 26 % busy |
| 100 ms blackouts | 100 % | once to all | 549108 | 4410 (0.803 %) | 0 | 3920 of 488096 (0.803 %) | 4410 / 70 | 0.81 s | 139 kbit; 25 % busy |
