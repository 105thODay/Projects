# Timing-margin tests at 8 participants: ideal channel and MANET channel model

| test | ideal channel | MANET, 20 Mbit/s, latency 0 to 14 ms |
|---|---|---|
| blockage, 1 copy period | on time; worst 76 ms | 1.5 % late; worst 1037 ms |
| blockage, 2 copy periods | 5.4 % late; worst 1672 ms | 49.3 % late; worst 3751 ms |
| blockage, 3 copy periods | 99.9 % late; worst 14896 ms | 97.6 % late; worst 7501 ms |
| blockage, 5 copy periods | 100.0 % late; worst 11156 ms | 100.0 % late; worst 7665 ms |
| 90 opportunities a second, 2 erasures | on time; worst 76 ms | on time; worst 89 ms |
| 90 opportunities a second, 1 erasure | on time; worst 65 ms | on time; worst 78 ms |
| 60 opportunities a second, 2 erasures | on time; worst 93 ms | 9.0 % late; worst 106 ms |
| 60 opportunities a second, 1 erasure | on time; worst 76 ms | on time; worst 90 ms |
| 45 opportunities a second, 2 erasures | 43.1 % late; worst 110 ms | 72.3 % late; worst 123 ms |
| 45 opportunities a second, 1 erasure | on time; worst 87 ms | 0.4 % late; worst 101 ms |
| blackout 50 ms every 10 s | 0.7 % late; worst 749 ms | 0.5 % late; worst 771 ms |
| blackout 100 ms every 10 s | 1.2 % late; worst 749 ms | 1.1 % late; worst 782 ms |
| blackout 250 ms every 10 s | 2.8 % late; worst 866 ms | 2.9 % late; worst 888 ms |
| two erasures, 1 % loss, 5 ms jitter | 1.0 % late; worst 1032 ms | 0.9 % late; worst 1067 ms |
| all 8 fire 7-pull strings in lockstep, two erasures | on time; worst 78 ms | on time; worst 89 ms |
| all 8 fire 10-pull strings in lockstep, two erasures | on time; worst 69 ms | on time; worst 80 ms |
| phase sweep, two erasures | 432 of 432 points pass; worst 76 ms | 432 of 432 points pass; worst 90 ms |
