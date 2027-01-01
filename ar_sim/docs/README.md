# Interface control documents

Word exports of the two interface control documents for the Networked AR Renderer.

| File | Document | Exported | Source revision |
|---|---|---|---|
| `HICD_Networked_AR_Renderer.docx` | HICD: session, cell and marker controls | 1 January 2027 | 47 |
| `Network_Layer_ICD_Networked_AR_Renderer.docx` | Network Layer ICD: peer messaging | 1 January 2027 | 81 |

Both carry the rulings through 31 December 2026: 64 players in eight cells of 8, the marker cap
kept at 50, and split readiness. They also describe writer succession, built as an opt-in mode and
not yet ruled (HICD 4.11, Network Layer ICD 15). They report the build state at commit `b98d580`. The measured figures they cite come from `../HANDOFF_ar_sim.md`,
Rev 9.

The working documents are the master. Every change is made there first, and these files are
re-exported and committed after each change, with the table above updated. Do not edit the Word
files here: the next export replaces them.
