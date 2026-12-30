# 64 participants as 8 multicast cells of 8

Each cell: late inputs (%) / worst input-to-effect (ms) / channel busy (%). **Bold** passes every seed.

## ideal 10 Mbit/s, no injected loss

| workload | one cell of 8, own channel | 8 cells of 8, one channel | one group of 64 |
|---|---|---|---|
| normal | **0.0 / 54 / 6** | **0.0 / 56 / 45** | **0.0 / 56 / 45** |
| together, aligned clocks | **0.0 / 47 / 6** | 0.0 / 100 / 44 | **0.0 / 100 / 45** |
| strings, aligned clocks | **0.0 / 56 / 6** | **0.0 / 100 / 45** | **0.0 / 99 / 46** |
| together, own clocks | **0.0 / 54 / 6** | **0.0 / 74 / 44** | **0.0 / 74 / 45** |
| strings, own clocks | **0.0 / 54 / 6** | **0.0 / 74 / 45** | **0.0 / 74 / 46** |
| together by cell, own clocks | **0.0 / 53 / 6** | **0.0 / 56 / 44** | **0.0 / 74 / 45** |
| strings by cell, own clocks | **0.0 / 54 / 6** | **0.0 / 66 / 45** | **0.0 / 75 / 46** |

## ideal 10 Mbit/s, two erasures

| workload | one cell of 8, own channel | 8 cells of 8, one channel | one group of 64 |
|---|---|---|---|
| normal | **0.0 / 76 / 6** | **0.0 / 77 / 45** | **0.0 / 77 / 45** |
| together, aligned clocks | **0.0 / 69 / 6** | 100.0 / 151 / 44 | 100.0 / 151 / 45 |
| strings, aligned clocks | **0.0 / 78 / 6** | 98.1 / 161 / 45 | 98.1 / 162 / 46 |
| together, own clocks | **0.0 / 76 / 6** | 100.0 / 136 / 44 | 100.0 / 136 / 45 |
| strings, own clocks | **0.0 / 76 / 6** | 100.0 / 136 / 45 | 100.0 / 136 / 46 |
| together by cell, own clocks | **0.0 / 75 / 6** | **0.0 / 78 / 44** | 100.0 / 133 / 45 |
| strings by cell, own clocks | **0.0 / 76 / 6** | **0.0 / 92 / 45** | 99.9 / 136 / 46 |

## AP, group at basic rate, all AC_BE, no injected loss

| workload | one cell of 8, own channel | 8 cells of 8, one channel | one group of 64 |
|---|---|---|---|
| normal | **0.0 / 63 / 14** | 99.6 / 12045 / 82 | 99.6 / 15174 / 81 |
| together, aligned clocks | 0.5 / 790 / 13 | 90.2 / 3551 / 73 | 98.2 / 20767 / 68 |
| strings, aligned clocks | 6.5 / 1425 / 13 | 98.4 / 5859 / 70 | 99.5 / 22510 / 70 |
| together, own clocks | 0.2 / 528 / 14 | 99.9 / 12641 / 82 | 99.8 / 19501 / 78 |
| strings, own clocks | 0.0 / 71 / 14 | 99.9 / 10567 / 82 | 99.8 / 20968 / 76 |
| together by cell, own clocks | **0.0 / 78 / 14** | 99.5 / 11444 / 82 | 99.6 / 17380 / 79 |
| strings by cell, own clocks | 0.0 / 78 / 14 | 99.6 / 9621 / 82 | 99.6 / 21774 / 75 |

## AP, group at basic rate, all AC_BE, two erasures

| workload | one cell of 8, own channel | 8 cells of 8, one channel | one group of 64 |
|---|---|---|---|
| normal | 1.8 / 760 / 14 | 100.0 / 15308 / 78 | 99.8 / 23856 / 71 |
| together, aligned clocks | 8.9 / 1735 / 13 | 100.0 / 9916 / 72 | 99.9 / 24737 / 66 |
| strings, aligned clocks | 28.3 / 2784 / 13 | 100.0 / 7735 / 72 | 100.0 / 25021 / 66 |
| together, own clocks | 4.5 / 756 / 14 | 100.0 / 16719 / 78 | 100.0 / 23505 / 71 |
| strings, own clocks | 7.3 / 1723 / 14 | 100.0 / 13717 / 78 | 100.0 / 25024 / 71 |
| together by cell, own clocks | 5.4 / 1104 / 14 | 100.0 / 14919 / 78 | 100.0 / 23964 / 71 |
| strings by cell, own clocks | 11.9 / 2389 / 14 | 100.0 / 16082 / 78 | 100.0 / 24918 / 70 |

## AP, group at basic rate, AC_VO, no injected loss

| workload | one cell of 8, own channel | 8 cells of 8, one channel | one group of 64 |
|---|---|---|---|
| normal | **0.0 / 65 / 14** | 0.3 / 3229 / 84 | 0.9 / 12037 / 82 |
| together, aligned clocks | 1.7 / 1850 / 12 | 72.3 / 19452 / 46 | 74.0 / 25028 / 48 |
| strings, aligned clocks | 45.7 / 2183 / 11 | 89.0 / 20428 / 39 | 91.5 / 25031 / 41 |
| together, own clocks | **0.0 / 75 / 13** | 71.6 / 12641 / 61 | 71.6 / 24999 / 58 |
| strings, own clocks | 0.3 / 147 / 14 | 86.6 / 12777 / 57 | 90.9 / 25020 / 50 |
| together by cell, own clocks | **0.0 / 77 / 13** | 5.4 / 2973 / 79 | 71.7 / 24705 / 56 |
| strings by cell, own clocks | 7.7 / 915 / 14 | 60.2 / 5277 / 77 | 90.8 / 24825 / 52 |

## AP, group at basic rate, AC_VO, two erasures

| workload | one cell of 8, own channel | 8 cells of 8, one channel | one group of 64 |
|---|---|---|---|
| normal | 1.1 / 1010 / 14 | 14.3 / 3537 / 83 | 58.5 / 24348 / 60 |
| together, aligned clocks | 25.5 / 2404 / 12 | 94.2 / 23010 / 49 | 91.7 / 25029 / 46 |
| strings, aligned clocks | 69.0 / 4514 / 11 | 97.7 / 24580 / 42 | 97.7 / 25021 / 42 |
| together, own clocks | 8.7 / 893 / 14 | 94.4 / 18455 / 61 | 92.1 / 25026 / 56 |
| strings, own clocks | 10.0 / 1917 / 14 | 97.3 / 16876 / 55 | 97.6 / 24981 / 50 |
| together by cell, own clocks | 12.5 / 947 / 14 | 36.7 / 9394 / 77 | 91.9 / 24869 / 55 |
| strings by cell, own clocks | 25.7 / 2264 / 14 | 79.4 / 8333 / 72 | 97.3 / 24901 / 49 |

## AP, converted to unicast, AC_VO, no injected loss

| workload | one cell of 8, own channel | 8 cells of 8, one channel | one group of 64 |
|---|---|---|---|
| normal | **0.0 / 57 / 20** | 2.8 / 283 / 72 | 100.0 / 22692 / 77 |
| together, aligned clocks | 0.0 / 95 / 16 | 81.9 / 12654 / 61 | 100.0 / 19810 / 76 |
| strings, aligned clocks | 55.8 / 647 / 15 | 94.9 / 19702 / 49 | 100.0 / 16902 / 77 |
| together, own clocks | **0.0 / 79 / 20** | 81.2 / 18551 / 69 | 100.0 / 21686 / 76 |
| strings, own clocks | 21.3 / 447 / 20 | 94.4 / 15452 / 63 | 100.0 / 21876 / 77 |
| together by cell, own clocks | **0.0 / 76 / 20** | 24.1 / 21514 / 72 | 100.0 / 21721 / 76 |
| strings by cell, own clocks | 23.9 / 368 / 19 | 91.0 / 19575 / 71 | 100.0 / 21870 / 77 |

## AP, converted to unicast, AC_VO, two erasures

| workload | one cell of 8, own channel | 8 cells of 8, one channel | one group of 64 |
|---|---|---|---|
| normal | **0.0 / 78 / 20** | 24.3 / 23560 / 73 | 100.0 / 22796 / 77 |
| together, aligned clocks | 8.9 / 1727 / 16 | 99.3 / 20378 / 61 | 100.0 / 20458 / 76 |
| strings, aligned clocks | 72.5 / 3121 / 15 | 99.7 / 24737 / 50 | 100.0 / 16974 / 77 |
| together, own clocks | 2.4 / 1100 / 20 | 99.7 / 22758 / 70 | 100.0 / 22030 / 76 |
| strings, own clocks | 34.4 / 757 / 19 | 99.9 / 23535 / 65 | 100.0 / 23629 / 77 |
| together by cell, own clocks | 1.4 / 717 / 20 | 69.8 / 24943 / 73 | 100.0 / 21830 / 76 |
| strings by cell, own clocks | 39.6 / 1930 / 19 | 96.9 / 24154 / 71 | 100.0 / 21979 / 77 |
