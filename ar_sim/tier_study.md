# Session tier and a cell change: 8 cells of 8 on the black-box MANET channel

Each cell: late inputs (%) / worst input-to-effect (ms) / channel busy (%) / per-sender load (kbit/s) / session position age P95 (ms) / late of owed in the move window. **Bold** passes every seed.

## 20 Mbit/s, latency 0 to 14 ms; no injected loss

| workload | session 0 Hz | session 1 Hz | session 2 Hz | session 5 Hz |
|---|---|---|---|---|
| normal | **0.00 / 68 / 22 / 69 / -1 / 0 of 758** | **0.00 / 68 / 24 / 75 / 943 / 0 of 787** | **0.00 / 68 / 25 / 77 / 503 / 0 of 787** | **0.00 / 68 / 27 / 86 / 242 / 0 of 787** |
| together by cell | **0.00 / 68 / 22 / 69 / -1 / 0 of 750** | **0.00 / 68 / 24 / 74 / 943 / 0 of 750** | **0.00 / 68 / 25 / 77 / 502 / 0 of 750** | **0.00 / 68 / 27 / 85 / 242 / 0 of 750** |
| strings by cell | **0.00 / 68 / 23 / 71 / -1 / 0 of 1569** | **0.00 / 68 / 24 / 76 / 943 / 0 of 1571** | **0.00 / 68 / 25 / 79 / 502 / 0 of 1571** | **0.00 / 68 / 28 / 87 / 243 / 0 of 1571** |

## 20 Mbit/s, latency 0 to 14 ms; two erasures

| workload | session 0 Hz | session 1 Hz | session 2 Hz | session 5 Hz |
|---|---|---|---|---|
| normal | **0.00 / 90 / 22 / 69 / -1 / 0 of 758** | **0.00 / 90 / 24 / 75 / 943 / 0 of 787** | **0.00 / 90 / 25 / 77 / 503 / 0 of 787** | **0.00 / 90 / 27 / 86 / 242 / 0 of 787** |
| together by cell | **0.00 / 90 / 22 / 69 / -1 / 0 of 750** | **0.00 / 90 / 24 / 74 / 943 / 0 of 750** | **0.00 / 90 / 25 / 77 / 502 / 0 of 750** | **0.00 / 90 / 27 / 85 / 242 / 0 of 750** |
| strings by cell | **0.00 / 90 / 23 / 71 / -1 / 0 of 1569** | **0.00 / 90 / 24 / 76 / 943 / 0 of 1571** | **0.00 / 90 / 25 / 79 / 502 / 0 of 1571** | **0.00 / 90 / 28 / 87 / 243 / 0 of 1571** |

## 10 Mbit/s, latency 0 to 14 ms; no injected loss

| workload | session 0 Hz | session 1 Hz | session 2 Hz | session 5 Hz |
|---|---|---|---|---|
| normal | **0.00 / 68 / 45 / 69 / -1 / 0 of 758** | **0.00 / 69 / 48 / 75 / 943 / 0 of 787** | **0.00 / 69 / 50 / 77 / 503 / 0 of 787** | **0.00 / 68 / 55 / 86 / 242 / 0 of 787** |
| together by cell | **0.00 / 72 / 44 / 69 / -1 / 0 of 750** | **0.00 / 70 / 48 / 74 / 943 / 0 of 750** | **0.00 / 70 / 49 / 77 / 502 / 0 of 750** | **0.00 / 72 / 55 / 85 / 243 / 0 of 750** |
| strings by cell | **0.00 / 85 / 45 / 71 / -1 / 0 of 1569** | **0.00 / 91 / 49 / 76 / 944 / 0 of 1571** | **0.00 / 90 / 50 / 79 / 502 / 0 of 1571** | **0.00 / 95 / 56 / 87 / 244 / 0 of 1571** |

## 10 Mbit/s, latency 0 to 14 ms; two erasures

| workload | session 0 Hz | session 1 Hz | session 2 Hz | session 5 Hz |
|---|---|---|---|---|
| normal | **0.00 / 90 / 45 / 69 / -1 / 0 of 758** | **0.00 / 91 / 48 / 75 / 943 / 0 of 787** | **0.00 / 91 / 50 / 77 / 503 / 0 of 787** | **0.00 / 91 / 55 / 86 / 242 / 0 of 787** |
| together by cell | **0.00 / 96 / 44 / 69 / -1 / 0 of 750** | **0.00 / 93 / 48 / 74 / 944 / 0 of 750** | **0.00 / 93 / 49 / 77 / 502 / 0 of 750** | **0.00 / 94 / 55 / 85 / 243 / 0 of 750** |
| strings by cell | 0.64 / 109 / 45 / 71 / -1 / 7 of 1569 | 1.85 / 117 / 49 / 76 / 943 / 5 of 1571 | 2.23 / 115 / 50 / 79 / 502 / 5 of 1571 | 4.23 / 122 / 56 / 87 / 244 / 22 of 1571 |

## 20 Mbit/s, exponential latency; no injected loss

| workload | session 0 Hz | session 1 Hz | session 2 Hz | session 5 Hz |
|---|---|---|---|---|
| normal | 0.09 / 121 / 22 / 69 / -1 / 0 of 758 | 0.11 / 120 / 24 / 75 / 943 / 0 of 787 | 0.05 / 125 / 25 / 77 / 503 / 0 of 787 | 0.05 / 108 / 27 / 86 / 242 / 0 of 787 |
| together by cell | 0.05 / 110 / 22 / 69 / -1 / 0 of 750 | 0.05 / 109 / 24 / 74 / 942 / 0 of 750 | 0.07 / 115 / 25 / 77 / 502 / 0 of 750 | 0.07 / 112 / 27 / 85 / 243 / 0 of 750 |
| strings by cell | 0.09 / 121 / 23 / 71 / -1 / 8 of 1569 | 0.08 / 126 / 24 / 76 / 942 / 1 of 1571 | 0.07 / 127 / 25 / 79 / 502 / 4 of 1571 | 0.10 / 115 / 28 / 87 / 243 / 10 of 1571 |

## 20 Mbit/s, exponential latency; two erasures

| workload | session 0 Hz | session 1 Hz | session 2 Hz | session 5 Hz |
|---|---|---|---|---|
| normal | 2.04 / 171 / 22 / 69 / -1 / 9 of 758 | 2.18 / 142 / 24 / 75 / 943 / 23 of 787 | 2.02 / 152 / 25 / 77 / 503 / 23 of 787 | 2.17 / 147 / 27 / 86 / 242 / 20 of 787 |
| together by cell | 2.19 / 176 / 22 / 69 / -1 / 9 of 750 | 2.31 / 137 / 24 / 74 / 942 / 6 of 750 | 2.10 / 136 / 25 / 77 / 502 / 7 of 750 | 2.21 / 165 / 27 / 85 / 243 / 6 of 750 |
| strings by cell | 2.18 / 154 / 23 / 71 / -1 / 34 of 1569 | 2.14 / 139 / 24 / 76 / 942 / 54 of 1571 | 2.08 / 148 / 25 / 79 / 502 / 39 of 1571 | 2.15 / 143 / 28 / 87 / 243 / 17 of 1571 |
