# Recovery while a catch-up runs: repair priority and repair once to the group (MANET channel model, 20 Mbit/s)

Worst recovery over five seeds. "Lane" is the repair-class rate a device carried, catch-up included.

## 8 participants, one group

| summaries | repair | 250 ms blackout, steady play | 250 ms blackout, during a catch-up | 1 s partition, steady play | 1 s partition, during a catch-up |
|---|---|---|---|---|---|
| 3 Hz | to each asker | 1.07 s | 1.51 s; lane 24 kbit/s | 0.69 s | 2.71 s; lane 24 kbit/s |
| 3 Hz | repair outranks catch-up | 1.07 s | 0.97 s; lane 22 kbit/s | 0.69 s | 2.09 s; lane 22 kbit/s |
| 3 Hz | once to the group | 0.68 s | 0.68 s; lane 24 kbit/s | 0.69 s | 0.67 s; lane 24 kbit/s |
| 3 Hz | both | 0.68 s | 0.69 s; lane 22 kbit/s | 0.69 s | 0.68 s; lane 22 kbit/s |
| 5 Hz | to each asker | 0.44 s | 1.44 s; lane 24 kbit/s | 0.43 s | 3.03 s; lane 24 kbit/s |
| 5 Hz | repair outranks catch-up | 0.44 s | 0.86 s; lane 22 kbit/s | 0.43 s | 2.22 s; lane 22 kbit/s |
| 5 Hz | once to the group | 0.42 s | 0.42 s; lane 24 kbit/s | 0.43 s | 0.43 s; lane 24 kbit/s |
| 5 Hz | both | 0.42 s | 0.42 s; lane 22 kbit/s | 0.43 s | 0.42 s; lane 22 kbit/s |

## 64 participants, eight groups (section 14)

| summaries | repair | 250 ms blackout, steady play | 250 ms blackout, during a catch-up |
|---|---|---|---|
| 3 Hz | to each asker | 11.73 s | 22.73 s (3446 unrecovered); lane 26 kbit/s |
| 3 Hz | repair outranks catch-up | 11.73 s | 12.58 s (8 unrecovered); lane 24 kbit/s |
| 3 Hz | once to the group | 0.94 s | 0.88 s; lane 24 kbit/s |
| 3 Hz | both | 0.94 s | 0.85 s; lane 22 kbit/s |
| 5 Hz | to each asker | 14.90 s | 22.74 s (3456 unrecovered); lane 26 kbit/s |
| 5 Hz | repair outranks catch-up | 14.90 s | 12.67 s (11 unrecovered); lane 24 kbit/s |
| 5 Hz | once to the group | 0.67 s | 0.69 s; lane 24 kbit/s |
| 5 Hz | both | 0.67 s | 0.66 s; lane 22 kbit/s |
