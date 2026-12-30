# A cell change driven by hearing against one driven by a timer (MANET channel model, 20 Mbit/s)

6 seeds of 30 s per row. Switch time is min / median / max from when the mover begins to listen to the new cell.

| test | trigger | inputs switch after | out of the old group after | new-cell members that know the mover at the switch | mover's inputs late | mover's worst rolling second |
|---|---|---|---|---|---|---|
| two erasures | timer | 1.00 s (fixed) | 2.25 s (fixed) | not known to it | 0 of 462 | 122 kbit |
| two erasures | hearing | 0.40 / 0.55 / 0.90 s | 1.15 s at worst | 8 of 8 at worst | 0 of 396 | 150 kbit |
| 3 % loss | timer | 1.00 s (fixed) | 2.25 s (fixed) | not known to it | 0 of 462 | 124 kbit |
| 3 % loss | hearing | 0.39 / 0.55 / 0.68 s | 0.93 s at worst | 8 of 8 at worst | 0 of 395 | 149 kbit |
| 10 % loss | timer | 1.00 s (fixed) | 2.25 s (fixed) | not known to it | 0 of 462 | 120 kbit |
| 10 % loss | hearing | 0.54 / 0.72 / 0.86 s | 1.11 s at worst | 8 of 8 at worst | 0 of 400 | 162 kbit |
| 30 % loss | timer | 1.00 s (fixed) | 2.25 s (fixed) | not known to it | 17 of 462 | 124 kbit |
| 30 % loss | hearing | 0.51 / 0.67 / 1.23 s | 1.48 s at worst | 7 of 8 at worst | 18 of 406 | 149 kbit |
| two erasures, exponential latency | timer | 1.00 s (fixed) | 2.25 s (fixed) | not known to it | 12 of 462 | 125 kbit |
| two erasures, exponential latency | hearing | 0.41 / 0.59 / 0.67 s | 0.92 s at worst | 8 of 8 at worst | 24 of 395 | 149 kbit |
