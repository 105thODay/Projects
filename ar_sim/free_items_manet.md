# 64 participants with the no-ledger-cost changes (MANET channel model, 20 Mbit/s)

Three 30 s seeds per row, 10 s drain. Position age is P95 inside the cell / across cells.

| test | configuration | obligations | late | worst input to effect | position age, cell / session | worst rolling second; channel |
|---|---|---|---|---|---|---|
| normal, two erasures | baseline | 20762 | on time | 90 ms | 78 ms / 501 ms | 132 kbit; 24 % busy |
| normal, two erasures | A: one group of 64 | 186921 | on time | 90 ms | 78 ms / none | 120 kbit; 23 % busy |
| normal, two erasures | A2: one group of 64, repair once to all | 186921 | on time | 90 ms | 78 ms / none | 120 kbit; 23 % busy |
| normal, two erasures | B: 8 cells, session 5 Hz, summaries 5 Hz | 186858 | on time | 90 ms | 106 ms / 264 ms | 140 kbit; 27 % busy |
| normal, two erasures | B2: 8 cells, session 5 Hz, summaries 3 Hz | 186858 | on time | 90 ms | 84 ms / 242 ms | 137 kbit; 26 % busy |
| normal, two erasures | B3: 8 cells, session 3 Hz, summaries 5 Hz | 186858 | on time | 89 ms | 81 ms / 358 ms | 137 kbit; 26 % busy |
| each cell fires together, two erasures | baseline | 20160 | on time | 90 ms | 79 ms / 501 ms | 101 kbit; 24 % busy |
| each cell fires together, two erasures | A: one group of 64 | 181440 | on time | 96 ms | 78 ms / none | 97 kbit; 23 % busy |
| each cell fires together, two erasures | A2: one group of 64, repair once to all | 181440 | on time | 96 ms | 78 ms / none | 97 kbit; 23 % busy |
| each cell fires together, two erasures | B: 8 cells, session 5 Hz, summaries 5 Hz | 181440 | on time | 90 ms | 107 ms / 264 ms | 102 kbit; 27 % busy |
| each cell fires together, two erasures | B2: 8 cells, session 5 Hz, summaries 3 Hz | 181440 | on time | 90 ms | 83 ms / 242 ms | 101 kbit; 26 % busy |
| each cell fires together, two erasures | B3: 8 cells, session 3 Hz, summaries 5 Hz | 181440 | on time | 90 ms | 82 ms / 359 ms | 102 kbit; 26 % busy |
| each cell fires strings, two erasures | baseline | 24808 | on time | 90 ms | 79 ms / 501 ms | 165 kbit; 24 % busy |
| each cell fires strings, two erasures | A: one group of 64 | 233856 | on time | 98 ms | 78 ms / none | 164 kbit; 23 % busy |
| each cell fires strings, two erasures | A2: one group of 64, repair once to all | 233856 | on time | 98 ms | 78 ms / none | 164 kbit; 23 % busy |
| each cell fires strings, two erasures | B: 8 cells, session 5 Hz, summaries 5 Hz | 223272 | on time | 90 ms | 107 ms / 265 ms | 166 kbit; 28 % busy |
| each cell fires strings, two erasures | B2: 8 cells, session 5 Hz, summaries 3 Hz | 223272 | on time | 90 ms | 85 ms / 242 ms | 166 kbit; 27 % busy |
| each cell fires strings, two erasures | B3: 8 cells, session 3 Hz, summaries 5 Hz | 223272 | on time | 90 ms | 82 ms / 360 ms | 166 kbit; 26 % busy |
| all 64 fire at one instant, two erasures | baseline | 20160 | on time | 98 ms | 79 ms / 503 ms | 101 kbit; 24 % busy |
| all 64 fire at one instant, two erasures | A: one group of 64 | 181440 | on time | 98 ms | 78 ms / none | 97 kbit; 23 % busy |
| all 64 fire at one instant, two erasures | A2: one group of 64, repair once to all | 181440 | on time | 98 ms | 78 ms / none | 97 kbit; 23 % busy |
| all 64 fire at one instant, two erasures | B: 8 cells, session 5 Hz, summaries 5 Hz | 181440 | on time | 97 ms | 106 ms / 263 ms | 102 kbit; 27 % busy |
| all 64 fire at one instant, two erasures | B2: 8 cells, session 5 Hz, summaries 3 Hz | 181440 | 63 (0.03 %) | 101 ms | 84 ms / 241 ms | 102 kbit; 26 % busy |
| all 64 fire at one instant, two erasures | B3: 8 cells, session 3 Hz, summaries 5 Hz | 181440 | on time | 99 ms | 82 ms / 358 ms | 102 kbit; 26 % busy |
| 3 % loss | baseline | 20762 | 2 (0.01 %) | 493 ms | 79 ms / 505 ms | 130 kbit; 24 % busy |
| 3 % loss | A: one group of 64 | 186921 | 7 (0.00 %) | 658 ms | 79 ms / none | 127 kbit; 23 % busy |
| 3 % loss | A2: one group of 64, repair once to all | 186921 | 4 (0.00 %) | 476 ms | 79 ms / none | 127 kbit; 23 % busy |
| 3 % loss | B: 8 cells, session 5 Hz, summaries 5 Hz | 186858 | 5 (0.00 %) | 517 ms | 108 ms / 276 ms | 137 kbit; 27 % busy |
| 3 % loss | B2: 8 cells, session 5 Hz, summaries 3 Hz | 186858 | 5 (0.00 %) | 792 ms | 86 ms / 245 ms | 141 kbit; 26 % busy |
| 3 % loss | B3: 8 cells, session 3 Hz, summaries 5 Hz | 186858 | 3 (0.00 %) | 427 ms | 84 ms / 362 ms | 139 kbit; 26 % busy |
| 100 ms blackouts | baseline | 20762 | 210 (1.01 %) | 835 ms | 79 ms / 502 ms | 158 kbit; 24 % busy |
| 100 ms blackouts | A: one group of 64 | 186921 | 1953 (1.04 %) | 5.60 s | 82 ms / none | 162 kbit; 24 % busy |
| 100 ms blackouts | A2: one group of 64, repair once to all | 186921 | 2016 (1.08 %) | 539 ms | 78 ms / none | 126 kbit; 23 % busy |
| 100 ms blackouts | B: 8 cells, session 5 Hz, summaries 5 Hz | 186858 | 1953 (1.05 %) | 571 ms | 108 ms / 276 ms | 141 kbit; 27 % busy |
| 100 ms blackouts | B2: 8 cells, session 5 Hz, summaries 3 Hz | 186858 | 1890 (1.01 %) | 814 ms | 86 ms / 244 ms | 141 kbit; 26 % busy |
| 100 ms blackouts | B3: 8 cells, session 3 Hz, summaries 5 Hz | 186858 | 1890 (1.01 %) | 577 ms | 84 ms / 359 ms | 135 kbit; 26 % busy |
