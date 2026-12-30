# One participant out of range, reached through another's radio (MANET channel model, 20 Mbit/s)

Three 60 s seeds per row. Far pairs cross the relay hop; the other pairs do not.

## 8 participants, one cell; radio latency 0 to 14 ms

| test | far pairs late | far pairs worst | other pairs | state age P95, far pairs | state age P95, all |
|---|---|---|---|---|---|
| clean | 0 of 1933 (0.0 %) | 80.4 ms | none late | 87 ms | 81 ms |
| one erasure | 0 of 1933 (0.0 %) | 91.8 ms | none late | 87 ms | 81 ms |
| two erasures | 23 of 1933 (1.2 %) | 102.1 ms | none late | 87 ms | 81 ms |
| 3 % loss | 2 of 1933 (0.1 %) | 664.4 ms | none late | 90 ms | 82 ms |

## 8 participants, one cell; radio latency exponential, mean 7 ms

| test | far pairs late | far pairs worst | other pairs | state age P95, far pairs | state age P95, all |
|---|---|---|---|---|---|
| clean | 14 of 1933 (0.7 %) | 113.8 ms | 6 of 7202 late | 94 ms | 85 ms |
| one erasure | 123 of 1933 (6.4 %) | 125.5 ms | 31 of 7202 late | 93 ms | 85 ms |
| two erasures | 374 of 1933 (19.3 %) | 134.5 ms | 261 of 7202 late | 93 ms | 85 ms |
| 3 % loss | 25 of 1933 (1.3 %) | 486.9 ms | 10 of 7202 late | 100 ms | 88 ms |

## 64 participants, 8 cells, session tier 2 Hz; radio latency 0 to 14 ms

| test | far pairs late | far pairs worst | other pairs | state age P95, far pairs | state age P95, all |
|---|---|---|---|---|---|
| clean | 0 of 1996 (0.0 %) | 79.3 ms | none late | 88 ms | 78 ms |
| one erasure | 0 of 1996 (0.0 %) | 91.0 ms | none late | 88 ms | 79 ms |
| two erasures | 22 of 1996 (1.1 %) | 102.4 ms | none late | 88 ms | 79 ms |
| 3 % loss | 2 of 1996 (0.1 %) | 607.8 ms | 4 of 70888 late | 92 ms | 80 ms |

## 64 participants, 8 cells, session tier 2 Hz; radio latency exponential, mean 7 ms

| test | far pairs late | far pairs worst | other pairs | state age P95, far pairs | state age P95, all |
|---|---|---|---|---|---|
| clean | 41 of 1996 (2.1 %) | 117.0 ms | 49 of 70888 late | 96 ms | 81 ms |
| one erasure | 138 of 1996 (6.9 %) | 137.7 ms | 297 of 70888 late | 95 ms | 81 ms |
| two erasures | 451 of 1996 (22.6 %) | 147.8 ms | 1619 of 70888 late | 96 ms | 80 ms |
| 3 % loss | 25 of 1996 (1.3 %) | 671.9 ms | 76 of 70888 late | 102 ms | 83 ms |
