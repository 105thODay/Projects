# Cell size at 64 participants (MANET channel model, two erasures)

Each entry: worst input to effect, with the late share when any input is late. **Bold** has every input on time. Three 30 s seeds.

## 20 Mbit/s

| workload | 16 cells of 4 | 8 cells of 8 | 4 cells of 16 | 2 cells of 32 | one group of 64 |
|---|---|---|---|---|---|
| normal | **90 ms** | **90 ms** | **90 ms** | **90 ms** | **90 ms** |
| each cell fires together | **90 ms** | **90 ms** | **90 ms** | **89 ms** | **96 ms** |
| each cell fires strings together | **90 ms** | **90 ms** | **91 ms** | **97 ms** | **97 ms** |
| all 64 fire at one instant | **99 ms** | **98 ms** | **98 ms** | **98 ms** | **97 ms** |

## 50 Mbit/s

| workload | 16 cells of 4 | 8 cells of 8 | 4 cells of 16 | 2 cells of 32 | one group of 64 |
|---|---|---|---|---|---|
| normal | **90 ms** | **90 ms** | **90 ms** | **90 ms** | **90 ms** |
| each cell fires together | **90 ms** | **90 ms** | **90 ms** | **90 ms** | **90 ms** |
| each cell fires strings together | **90 ms** | **90 ms** | **90 ms** | **90 ms** | **90 ms** |
| all 64 fire at one instant | **90 ms** | **90 ms** | **90 ms** | **90 ms** | **90 ms** |
