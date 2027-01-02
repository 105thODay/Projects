# Interface control documents

Word exports of the two interface control documents for the Networked AR Renderer.

| File | Document | Exported | Source revision |
|---|---|---|---|
| `HICD_Networked_AR_Renderer.docx` | HICD: session, cell and marker controls | 2 January 2027 | 122 |
| `Network_Layer_ICD_Networked_AR_Renderer.docx` | Network Layer ICD: peer messaging | 2 January 2027 | 159 |

Both carry the rulings through 2 January 2027: 64 players in eight cells of 8, the marker cap
kept at 50, split readiness, and two profiles: a single group of 2 to 8 players with a fixed
leader, and cells of 5 to 64 with writer succession (HICD 4.11, Network Layer ICD 15). In the
cell profile the library sets the seat order, no person leads after the start, and the session
closes when two or fewer participants have been transmitting for 60 s; a lobby starts it (HICD 4.12), and it admits late joiners by a closed, sponsored or open policy (HICD 4.13). The session layer authenticates nobody; access control belongs to the radio and to TAK. They report the build state of main at commit `9dac186`; HICD 4.20 and Network Layer ICD 16.13 describe the branch `feature/spatial-runtime` at `7bdb58c`, not yet merged. The measured figures they cite come from `../HANDOFF_ar_sim.md`,
Rev 9.

The working documents are the master. Every change is made there first, and these files are
re-exported and committed after each change, with the table above updated. Do not edit the Word
files here: the next export replaces them.
