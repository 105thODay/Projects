//! Sizes of the session record and the snapshot barrier as a session grows.
//! `cargo run --release -p cot_draft --example session_sizes`

use cot_draft::{encode, Barrier, Draft, ItemId, Phase, SessionRecord};

fn roster(n: usize) -> Vec<String> {
    (0..n)
        .map(|i| format!("{:08x}", 0x9805_1d63u32.wrapping_add(i as u32 * 0x111_1111)))
        .collect()
}

fn main() {
    println!("session record, payload B, by roster size (capacity 64, one departed):");
    for players in [8usize, 16, 32, 64, 96, 128] {
        let record = Draft::Record(SessionRecord {
            session: 0x8902_5cc1,
            leader: roster(1)[0].clone(),
            revision: 12,
            epoch: 3,
            phase: Phase::Match,
            end_us: 1_794_579_432_000_000,
            capacity: 64,
            marker_cap: 400,
            roster: roster(players),
            departed: vec![5],
            start: None,
            cells: 0,
            time_us: 1_794_577_632_000_000,
        });
        println!("  {players:>3} players: {} B", encode(&record).len());
    }
    println!("snapshot barrier, payload B, by retained items (owners 0 to 63, 4-digit sequences, one item in five a tombstone):");
    for items in [50usize, 100, 125, 150, 175, 200, 250, 400] {
        let all: Vec<ItemId> = (0..items)
            .map(|i| ItemId {
                owner: (i % 64) as _,
                sequence: 1000 + i as i64,
            })
            .collect();
        let split = items - items / 5;
        let barrier = Draft::Barrier(Barrier {
            session: 0x8902_5cc1,
            sender: roster(1)[0].clone(),
            revision: 12,
            markers: all[..split].to_vec(),
            tombstones: all[split..].to_vec(),
            time_us: 1_794_577_632_000_000,
        });
        println!("  {items:>3} items: {} B", encode(&barrier).len());
    }
}
