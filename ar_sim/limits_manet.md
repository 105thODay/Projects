# Player-count limits on the MANET channel model

Largest count on the ladder 8, 16, 32, 64, 96, 128, 192 with every input on time in two 30 s seeds; channel busy at that count.

| layout | workload | 20 Mbit/s, no injected loss | 20 Mbit/s, two erasures | 100 Mbit/s, no injected loss | 100 Mbit/s, two erasures |
|---|---|---|---|---|---|
| one group | normal input | 192 or more (67 % busy) | 192 or more (67 % busy) | as at 20 Mbit/s | as at 20 Mbit/s |
| one group | all fire together | 128 (45 % busy) | 64 (22 % busy) | 192 or more (13 % busy) | 192 or more (13 % busy) |
| one group | all fire 7-pull strings | 128 (46 % busy) | 64 (23 % busy) | 192 or more (14 % busy) | 192 or more (14 % busy) |
| cells of 8 | normal input | 192 or more (66 % busy) | 192 or more (66 % busy) | as at 20 Mbit/s | as at 20 Mbit/s |
| cells of 8 | each cell fires together | 192 or more (66 % busy) | 192 or more (66 % busy) | as at 20 Mbit/s | as at 20 Mbit/s |
| cells of 8 | each cell fires 7-pull strings | 128 (45 % busy) | 128 (45 % busy) | 192 or more (14 % busy) | 192 or more (14 % busy) |
| cells of 8 | all fire together | 128 (44 % busy) | 64 (22 % busy) | 192 or more (13 % busy) | 192 or more (13 % busy) |
