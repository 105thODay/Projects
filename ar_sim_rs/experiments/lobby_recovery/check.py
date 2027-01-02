"""Check matrix coverage, accounting and protocol outcomes in a capture."""
from pathlib import Path
import json
import sys

CASES = """
clean miss_start immediate paced batch4 batch6 batch6_now batch8 batch8_now
batch9_now hearing lobby_input loss_erase2 restart_room restart_full writer_loss
replay boundary open sponsored closed large miss_part reserve
""".split()


def read(file):
    rows = {}
    for line in file.read_text().splitlines():
        r = json.loads(line)
        key = r["capacity"], r["case"]
        assert key not in rows, key
        rows[key] = r
    assert set(rows) == {(n, c) for n in (8, 64) for c in CASES}
    return rows


def check(row, audit):
    n, case = row["capacity"], row["case"]
    assert row["lobby_ready"] == row["starters"] and row["lobby_ms"] is not None
    assert row["peak_bits"] <= 200_000 and row["max_payload_bytes"] <= 1200
    assert row["errors"] == row["missing"] == row["refused"] == row["late"] == 0
    assert not row["preseat_map_visible"] and not audit["conflicting_revisions"]
    assert sum(v["count"] for v in row["views"]) == row["active"]
    assert len(row["views"]) == 1 and row["writers"] == 1
    changes = audit["roles"]
    assert max((len(x["writers"]) for x in changes), default=0) == row["max_match_writers"]
    end = changes[1:] + [{"tick": row["ticks"]}]
    overlaps = sum(b["tick"] - a["tick"] for a, b in zip(changes, end) if len(a["writers"]) > 1)
    assert overlaps == audit["overlap_ticks"]
    if case == "lobby_input":
        # Report the observed behavior without making pre-match acceptance a requirement.
        assert not row["lobby_marker_accepted"]
        print(n, "lobby input accepted", row["lobby_input_accepted"],
              "receivers", row["lobby_input_receivers"])
        return
    assert row["roster_agreement"] and row["started"] == row["starters"]
    assert row["start_ms"] >= row["first_start_wire_ms"]
    if case == "hearing":
        assert row["initial_writer"] == 5 and row["summary_drops"] > 0
    if case == "miss_start":
        assert row["drop_start"] == 3
    if case in ("writer_loss", "loss_erase2"):
        assert row["successor"] != row["initial_writer"]
        assert row["election_ms"] <= row["recovered_ms"]
        assert row["post_loss_write_ms"] is not None
        assert row["owed"] == 2 * (n - 1) * (n - 2)
        assert row["event_drops"] == (2 * row["owed"] if case == "loss_erase2" else 0)
        assert row["views"][0]["mask"].bit_count() == 5
        assert row["views"][0]["mask"] & 1 == 0
    elif row["starters"] == n:
        assert row["owed"] == n * (n - 1)
    elif case == "closed":
        assert row["join_index"] is None and row["join_ms"] is None
    else:
        assert row["joined_correctly"] and not row["first_map_wrong"]
        assert row["newcomer_write_ms"] is not None
        if case == "sponsored":
            assert row["before_sponsor"] is None and row["sponsor_ok"]
            assert row["join_ms"] >= 2000
        if case == "replay":
            assert not row["installs"]
        if case in ("large", "miss_part", "reserve"):
            assert row["installs"][0][3] == 32
            assert row["drop_part"] == int(case == "miss_part")
        if case.startswith("restart_"):
            assert row["resume_refused"] and row["old_index"] == row["join_index"]
            if case == "restart_room":
                assert row["rejoin_correct"] and row["new_index"] == n - 1
            else:
                assert row["new_index"] is None and row["rejoin_ms"] is None
    if overlaps:
        print(n, case, "ticks with overlapping local writer flags", overlaps)


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O so assertions are enabled")
    folder = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).parent
    results = read(folder / "results.jsonl")
    roles = read(folder / "roles.jsonl")
    for key, row in results.items():
        try:
            check(row, roles[key])
        except AssertionError as error:
            raise AssertionError(key) from error
    print("Checked", len(results), "runs")
