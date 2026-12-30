# Cells of 8 sharing one channel against the channel rate (MANET channel model, two erasures)

Each entry: worst input to effect, or the late share, and channel busy. **Bold** has every input on time. Three 30 s seeds.

## normal

| cells on the channel | 2 Mbit/s | 3 Mbit/s | 5 Mbit/s | 10 Mbit/s | 20 Mbit/s |
|---|---|---|---|---|---|
| 1 (8 participants) | **92 ms, 28 % busy** | **90 ms, 19 % busy** | **90 ms, 11 % busy** | **89 ms, 6 % busy** | **89 ms, 3 % busy** |
| 2 (16 participants) | **96 ms, 56 % busy** | **91 ms, 38 % busy** | **91 ms, 23 % busy** | **90 ms, 11 % busy** | **89 ms, 6 % busy** |
| 4 (32 participants) | 99.6 % late, 99 % busy | 0.0 % late, 74 % busy | **92 ms, 45 % busy** | **90 ms, 22 % busy** | **90 ms, 11 % busy** |
| 8 (64 participants) | 100.0 % late, 100 % busy | 100.0 % late, 100 % busy | 0.6 % late, 89 % busy | **90 ms, 44 % busy** | **90 ms, 22 % busy** |

## each cell fires together

| cells on the channel | 2 Mbit/s | 3 Mbit/s | 5 Mbit/s | 10 Mbit/s | 20 Mbit/s |
|---|---|---|---|---|---|
| 1 (8 participants) | 28.3 % late, 28 % busy | **93 ms, 19 % busy** | **89 ms, 11 % busy** | **89 ms, 6 % busy** | **88 ms, 3 % busy** |
| 2 (16 participants) | 78.4 % late, 56 % busy | 26.7 % late, 37 % busy | **99 ms, 22 % busy** | **90 ms, 11 % busy** | **90 ms, 6 % busy** |
| 4 (32 participants) | 100.0 % late, 100 % busy | 55.5 % late, 74 % busy | 0.6 % late, 45 % busy | **90 ms, 22 % busy** | **90 ms, 11 % busy** |
| 8 (64 participants) | 100.0 % late, 100 % busy | 100.0 % late, 100 % busy | 46.5 % late, 89 % busy | **91 ms, 44 % busy** | **90 ms, 22 % busy** |

## each cell fires strings together

| cells on the channel | 2 Mbit/s | 3 Mbit/s | 5 Mbit/s | 10 Mbit/s | 20 Mbit/s |
|---|---|---|---|---|---|
| 1 (8 participants) | 33.9 % late, 29 % busy | **94 ms, 19 % busy** | **91 ms, 11 % busy** | **90 ms, 6 % busy** | **89 ms, 3 % busy** |
| 2 (16 participants) | 96.9 % late, 57 % busy | 42.1 % late, 38 % busy | **98 ms, 23 % busy** | **91 ms, 11 % busy** | **90 ms, 6 % busy** |
| 4 (32 participants) | 100.0 % late, 100 % busy | 96.5 % late, 76 % busy | 27.9 % late, 46 % busy | **94 ms, 23 % busy** | **90 ms, 11 % busy** |
| 8 (64 participants) | 100.0 % late, 100 % busy | 100.0 % late, 100 % busy | 96.2 % late, 88 % busy | 0.3 % late, 45 % busy | **90 ms, 23 % busy** |
