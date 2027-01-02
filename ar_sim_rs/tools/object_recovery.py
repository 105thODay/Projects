"""Exercise durable AR points over real loopback multicast on Linux."""
import argparse
import json
from pathlib import Path
import secrets
import socket
import subprocess
import tempfile
import time

BINARY = Path(__file__).resolve().parents[1] / "target/release/ar_device"


def phase(root, roster, session, case, resume):
    count = len(roster)
    cells = count // 8
    mode = "resume" if resume else "create"
    output = root / mode
    output.mkdir()
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    blocked = case == "minority" and not resume
    writers = [count - 3, count - 2]
    duration = 7 if resume else 8
    start = time.monotonic()
    procs = {}
    rows = {}

    def kill(ids, at):
        time.sleep(max(0, start + at - time.monotonic()))
        for i in ids:
            assert (root / f"peer-{i}/state").is_file()
            p = procs.pop(i)
            p.kill()
            p.communicate(timeout=3)
            assert p.returncode == -9

    try:
        for i, uid in enumerate(roster):
            args = [str(BINARY), "net", f"uid={uid}", "role=member" if i else "role=leader",
                    f"log_id={i}", f"session={session}", f"succession={','.join(roster)}",
                    "capacity=64", f"cells={cells}", f"cell={i % cells}", "iface=127.0.0.1",
                    f"group=239.255.83.1:{port}", "loop=1", "warmup_s=0.2", f"out={output}",
                    f"duration_s={duration}", "input_hz=0", f"voter_dir={root}/peer-{i}",
                    f"voter_start={mode}", "replace_voters=1", "shared_objects=1", "marker_cap=1"]
            if not resume:
                if i in writers:
                    args.append("marker_at_s=2.05")
                if i == count-1 and not blocked:
                    args.append("delete_at_s=5.5")
            procs[i] = subprocess.Popen(args, stdout=subprocess.PIPE, text=True)
        assert time.monotonic()-start < 1
        if not resume:
            if blocked:
                kill([2, 3, 4], 1.5)
            else:
                kill([4], 1.5)
                kill([3], 4.0)
        for i, p in procs.items():
            stdout, _ = p.communicate(timeout=duration+4)
            assert p.returncode == 0, (i, stdout)
            rows[i] = json.loads(stdout.splitlines()[-1])
    finally:
        for p in procs.values():
            if p.poll() is None:
                p.kill()
            p.wait()

    seats = ([0, 1, 2, 3, 4] if case == "minority" else
             [0, 1, 2, 5, 6] if cells == 1 else [0, 1, 2, 11, 12])
    revision = 1 if blocked else 2 if case == "minority" else 5
    logs = {i: (output / f"tx_{i}.csv").read_text().splitlines() for i in rows}
    sessions = {i: row["session"] for i, row in rows.items()}
    for i, row in rows.items():
        assert row["ledger_violations"] == row["decode_failures"] == row["send_failures"] == 0
        assert row["ledger_max_rolling_bits"] <= 200000
        s = sessions[i]
        assert s["durable"] and s["markers_ready"] and not s["storage_failed"], (i, s)
        assert s["revision"] == revision and s["epoch"] == 1 and s["index"] == i, (i, s)
        assert s["roster"] == roster and s["departed"] == []
        assert s["voter_mask"] == sum(1 << j for j in seats), (i, s)
        assert s["leader_uid"] == roster[0] and (s["role"] == "leader") == (i == 0)
        assert s["live_markers"] == int(resume and case == "minority"), s
        assert s["tombstones"] == int(case == "delete"), s
        assert s["marker_pending"] == (blocked and i in writers), s
    digests = {s["retained_digest"] for s in sessions.values()}
    assert len(digests) == 1, digests
    requests = [i for i, lines in logs.items() if any(",marker_requested," in x for x in lines)]
    assert requests == ([] if resume else writers), requests
    changes = [line.split(",")[2:5] for line in logs[0]
               if ",marker_committed," in line or ",tombstone_committed," in line]
    winner = None
    if blocked or (resume and case == "delete"):
        assert changes == [], changes
    else:
        winner = int(changes[0][1])
        assert winner in writers
        expected = [["marker_committed", str(winner), "1"]]
        if case == "delete":
            expected.append(["tombstone_committed", str(winner), "1"])
        assert changes == expected, changes
        assert sessions[next(i for i in writers if i != winner)]["markers_refused"] == 1
    if resume and case == "delete":
        assert any(",tombstone_committed," in x for x in logs[3])
        assert not any(",marker_committed," in x for x in logs[3])
    return dict(case=case, peers=count, phase=mode, completed=len(rows), seats=seats,
                revision=revision, requests=requests, winner_this_phase=winner,
                pending=sum(s["marker_pending"] for s in sessions.values()),
                live=sessions[0]["live_markers"], tombstones=sessions[0]["tombstones"],
                digest=digests.pop(), peak_rolling_bits=max(r["ledger_max_rolling_bits"] for r in rows.values()),
                state_deferred=sum(r["deferred"].get("state", 0) for r in rows.values()),
                authority_deferred=sum(",control,15," in x and x.startswith("D,")
                                       for lines in logs.values() for x in lines),
                ledger_violations=0, decode_failures=0, send_failures=0)


def trial(n, case):
    roster = [f"{i+1:08x}" for i in range(n)]
    session = secrets.token_hex(4)
    with tempfile.TemporaryDirectory() as tmp:
        first, second = [phase(Path(tmp), roster, session, case, resume) for resume in (False, True)]
        if case == "delete":
            assert first["digest"] == second["digest"]
        return first, second


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run with Python assertions enabled")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--full", action="store_true", help="include eight cells of eight")
    options = parser.parse_args()
    for size in ([8, 64] if options.full else [8]):
        for scenario in ("delete", "minority"):
            for result in trial(size, scenario):
                print(json.dumps(result), flush=True)
