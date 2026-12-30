# Copy spacing against blockage and the 100 ms bound (MANET channel model, 8 participants)

A scheme lists its copies' send opportunities. "Worst erasures" erases every copy but the last. The urgent reserve is 7 events a second at the scheme's copy count.

| scheme | reserve | worst erasures | 3 % loss | blockage, 1 period | blockage, 2 periods | blockage, 3 periods |
|---|---|---|---|---|---|---|
| 0-1-2 (baseline) | 88 kbit | on time; 89 ms; state age 79 ms | on time; 87 ms | 1.8 % late; 1492 ms | 48.4 % late; 2673 ms | 98.2 % late; 7521 ms |
| 0-1-3 | 88 kbit | 0.4 % late; 101 ms; state age 79 ms | 0.0 % late; 647 ms | 0.2 % late; 101 ms | 3.1 % late; 1354 ms | 53.7 % late; 3451 ms |
| 0-2-3 | 88 kbit | 0.3 % late; 100 ms; state age 79 ms | 0.0 % late; 490 ms | 0.1 % late; 100 ms | 1.6 % late; 1061 ms | 50.4 % late; 3445 ms |
| 0-2-4 | 88 kbit | 46.7 % late; 112 ms; state age 79 ms | 0.0 % late; 101 ms | 1.1 % late; 111 ms | 24.4 % late; 112 ms | 48.1 % late; 1429 ms |
| 0-1-2-3 (four copies) | 117 kbit | 0.3 % late; 101 ms; state age 152 ms | on time; 85 ms | on time; 95 ms | 1.9 % late; 1570 ms | 49.5 % late; 4514 ms |
| 0-1 (two copies) | 58 kbit | on time; 79 ms; state age 79 ms | 0.1 % late; 1087 ms | 49.8 % late; 2053 ms | 98.2 % late; 2733 ms | 100.0 % late; 3821 ms |
| 0-2 (two copies) | 58 kbit | on time; 90 ms; state age 79 ms | 0.1 % late; 1200 ms | 2.1 % late; 1072 ms | 50.9 % late; 2020 ms | 98.0 % late; 3817 ms |
