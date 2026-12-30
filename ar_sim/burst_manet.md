# Burst loss at a matched mean, and blockage length (8 participants)

Each entry: share of obligations late, and the slowest input to effect. Three 60 s seeds, 10 s drain.

## Loss in bursts

| channel | mean loss | independent | 5 ms bursts | 11 ms bursts | 22 ms bursts | 33 ms bursts | 50 ms bursts | 100 ms bursts | 250 ms bursts |
|---|---|---|---|---|---|---|---|---|---|
| MANET | 3 % | on time; 86 ms | 0.16 % late; 506 ms | 0.47 % late; 689 ms | 1.39 % late; 994 ms | 1.78 % late; 903 ms | 2.01 % late; 933 ms | 2.37 % late; 1.0 s | 2.57 % late; 2.2 s |
| MANET | 10 % | 0.16 % late; 1.2 s | 0.49 % late; 1.3 s | 1.51 % late; 1.3 s | 3.81 % late; 1.9 s | 5.21 % late; 2.0 s | 6.41 % late; 1.9 s | 8.02 % late; 2.0 s | 9.14 % late; 2.9 s |
| ideal | 3 % | on time; 74 ms | 0.04 % late; 468 ms | 0.38 % late; 648 ms | 1.08 % late; 837 ms | 1.73 % late; 912 ms | 2.14 % late; 1.3 s | 2.33 % late; 1.0 s | 3.12 % late; 2.1 s |
| ideal | 10 % | 0.09 % late; 1.1 s | 0.45 % late; 1.4 s | 1.59 % late; 1.9 s | 3.61 % late; 1.5 s | 5.08 % late; 1.6 s | 6.30 % late; 1.6 s | 8.10 % late; 2.4 s | 9.40 % late; 2.5 s |

## A blockage that begins with an input's first copy

| channel | 11.1 ms | 16.7 ms | 22.2 ms | 25.0 ms | 27.8 ms | 30.6 ms | 33.3 ms |
|---|---|---|---|---|---|---|---|
| MANET | 1.18 % late; 887 ms | 20.47 % late; 1.6 s | 47.95 % late; 2.4 s | 69.43 % late; 3.0 s | 80.44 % late; 3.3 s | 91.08 % late; 8.6 s | 97.63 % late; 8.3 s |
| ideal | on time; 75 ms | on time; 76 ms | 5.00 % late; 1.6 s | 99.74 % late; 11.9 s | 99.74 % late; 11.9 s | 99.74 % late; 11.9 s | 99.82 % late; 8.0 s |
