# 16 participants, common delivery, encoded-wire CoT, serverless alignment (channel=manet phyBps=20000000); forms tak_lean

Urgent reserve per point: 7 inputs x 3 copies at the largest encoded event in a probe run (+8 B): tak_lean 457 B payload, 86184 bits

As specified, neither schema is admissible at 16 participants: TAK v1, as specified reserves 179928 of the 200000-bit ledger for urgent copies alone (1015 B events), leaving too little for 10 Hz state.

| test | TAK v1, lean schema |
|---|---|
| two erasures, human renewal input | on time; worst L 90 ms; state 108 ms; 50 kbps; airtime 4 % |
| phase sweep, two erasures, periodic input | 432 of 432; worst L 90 ms |
| all 16 fire 7-pull strings in lockstep, 154 ms splits, two erasures | on time; worst L 90 ms; state 101 ms; 50 kbps; airtime 4 % |
| all 16 fire 10-pull strings in lockstep, 100 ms splits, two erasures | on time; worst L 80 ms; state 100 ms; 51 kbps; airtime 4 % |
| jitter 10 ms, two erasures | on time; worst L 100 ms; state 114 ms; 50 kbps; airtime 4 % (profile 0/3) |
| independent loss 1 % | on time; worst L 85 ms; state 108 ms; 49 kbps; airtime 4 % |
| independent loss 3 % | on time; worst L 81 ms; state 109 ms; 50 kbps; airtime 4 % |
| two erasures, 1 % loss, 5 ms jitter | 1.0 % late; worst L 4054 ms; state 111 ms; 50 kbps; airtime 4 % (profile 0/3) |
| blockage, 1 copy period | 1.9 % late; worst L 3108 ms; state 108 ms; 51 kbps; airtime 4 % (profile 0/3) |
| blockage, 2 copy periods | 50.9 % late; worst L 8760 ms; state 142 ms; 87 kbps; airtime 7 % (profile 0/3) |
| blockage, 3 copy periods | 97.5 % late; worst L 28359 ms; state 228 ms; 112 kbps; airtime 9 % (profile 0/3) |
| blackout 50 ms every 10 s | 0.3 % late; worst L 1921 ms; state 108 ms; 50 kbps; airtime 4 % (profile 1/3) |
| duplicates and reordering | on time; worst L 82 ms; state 108 ms; 50 kbps; airtime 4 % (profile 0/3) |
| partition 1 s, replay, takeover | 0.2 % late; worst L 3011 ms; state 108 ms; 50 kbps; airtime 4 % (profile 0/3) |
| PHY 5 Mbit/s, two erasures | on time; worst L 90 ms; state 108 ms; 50 kbps; airtime 4 % |
| PHY 2 Mbit/s, two erasures | on time; worst L 90 ms; state 108 ms; 50 kbps; airtime 4 % |

Alignment and calibration (two erasures, human renewal input; P95 over three seeds, worst seed):

| point | control kbps | avatar near P95 m | avatar far P95 m | marker near P95 m | marker far P95 m |
|---|---|---|---|---|---|
| TAK v1, lean schema | 6.0 | 0.292 | 2.311 | 0.317 | 2.297 |
