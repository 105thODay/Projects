# ICD section 10 on the MANET channel model

## ideal (as first run)

| test | urgent events on time | worst input to effect | avatar position age, P95 | worst rolling second | ledger violations |
|---|---|---|---|---|---|
| Two erasures on every urgent event | 9,135 of 9,135 | 76.2 ms | 70.8 ms | 142 kbit | 0 |
| 3 % independent loss | 9,135 of 9,135 | 75.4 ms | 71.0 ms | 141 kbit | 0 |
| 10 ms jitter plus two erasures | 9,135 of 9,135 | 86.1 ms | 76.3 ms | 141 kbit | 0 |
| Duplicates and reordering | 9,135 of 9,135 | 65.1 ms | 70.8 ms | 142 kbit | 0 |

| summaries, avatar state | steady play: blackout / partition | while a catch-up runs: blackout / partition | unrecovered | integrity breaches |
|---|---|---|---|---|
| 1 Hz, 15 Hz | 1.96 s / 1.98 s | 2.51 s / 3.85 s | 0 | 0 |
| 2 Hz, 15 Hz | 1.01 s / 1.01 s | 1.16 s / 2.95 s | 0 | 0 |
| 3 Hz, 15 Hz | 0.67 s / 0.67 s | 1.59 s / 2.65 s | 0 | 0 |
| 5 Hz, 15 Hz | 0.41 s / 0.41 s | 1.41 s / 3.34 s | 0 | 0 |
| 3 Hz, 10 Hz | 0.67 s / 0.67 s | 0.69 s / 1.66 s | 0 | 0 |
| 3 Hz, 18 Hz | 0.67 s / 0.70 s | 1.76 s / 3.40 s | 0 | 0 |
| 3 Hz, 20 Hz | 0.68 s / 0.69 s | 2.62 s / 4.03 s | 0 | 0 |

## MANET 20 Mbit/s, latency 0 to 14 ms

| test | urgent events on time | worst input to effect | avatar position age, P95 | worst rolling second | ledger violations |
|---|---|---|---|---|---|
| Two erasures on every urgent event | 9,135 of 9,135 | 89.9 ms | 79.0 ms | 140 kbit | 0 |
| 3 % independent loss | 9,135 of 9,135 | 87.3 ms | 80.5 ms | 142 kbit | 0 |
| 10 ms jitter plus two erasures | 9,135 of 9,135 | 99.3 ms | 84.4 ms | 142 kbit | 0 |
| Duplicates and reordering | 9,135 of 9,135 | 79.5 ms | 79.3 ms | 143 kbit | 0 |

| summaries, avatar state | steady play: blackout / partition | while a catch-up runs: blackout / partition | unrecovered | integrity breaches |
|---|---|---|---|---|
| 1 Hz, 15 Hz | 1.98 s / 2.01 s | 2.18 s / 3.90 s | 0 | 0 |
| 2 Hz, 15 Hz | 1.03 s / 1.04 s | 1.97 s / 3.00 s | 0 | 0 |
| 3 Hz, 15 Hz | 1.07 s / 0.69 s | 1.51 s / 2.71 s | 0 | 0 |
| 5 Hz, 15 Hz | 0.44 s / 0.43 s | 1.44 s / 3.03 s | 0 | 0 |
| 3 Hz, 10 Hz | 0.71 s / 0.70 s | 0.70 s / 1.72 s | 0 | 0 |
| 3 Hz, 18 Hz | 1.58 s / 0.71 s | 1.72 s / 3.71 s | 0 | 0 |
| 3 Hz, 20 Hz | 1.57 s / 0.71 s | 2.69 s / 3.94 s | 0 | 0 |

## MANET 20 Mbit/s, exponential latency

| test | urgent events on time | worst input to effect | avatar position age, P95 | worst rolling second | ledger violations |
|---|---|---|---|---|---|
| Two erasures on every urgent event | 8,967 of 9,135 | 117.9 ms | 80.1 ms | 139 kbit | 0 |
| 3 % independent loss | 9,121 of 9,135 | 112.5 ms | 82.0 ms | 142 kbit | 0 |
| 10 ms jitter plus two erasures | 8,712 of 9,135 | 126.8 ms | 85.5 ms | 146 kbit | 0 |
| Duplicates and reordering | 9,114 of 9,135 | 112.1 ms | 80.4 ms | 142 kbit | 0 |

| summaries, avatar state | steady play: blackout / partition | while a catch-up runs: blackout / partition | unrecovered | integrity breaches |
|---|---|---|---|---|
| 1 Hz, 15 Hz | 1.98 s / 2.01 s | 2.25 s / 3.91 s | 0 | 0 |
| 2 Hz, 15 Hz | 1.05 s / 1.01 s | 1.06 s / 2.99 s | 0 | 0 |
| 3 Hz, 15 Hz | 0.72 s / 0.71 s | 1.70 s / 2.69 s | 0 | 0 |
| 5 Hz, 15 Hz | 0.44 s / 0.45 s | 1.45 s / 3.29 s | 0 | 0 |
| 3 Hz, 10 Hz | 0.71 s / 0.69 s | 0.73 s / 2.68 s | 0 | 0 |
| 3 Hz, 18 Hz | 0.72 s / 0.72 s | 1.72 s / 2.70 s | 0 | 0 |
| 3 Hz, 20 Hz | 0.72 s / 0.73 s | 2.64 s / 3.33 s | 0 | 0 |
