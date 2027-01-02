"""Matched Linux multicast runs with fixed and replaceable voting seats."""
import argparse
import json
from pathlib import Path
import secrets
import socket
import subprocess
import tempfile
import time

BINARY = Path(__file__).resolve().parents[1] / "target/release/ar_device"


def trial(count, case, rotate):
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    roster = [f"{i+1:08x}" for i in range(count)]
    session = secrets.token_hex(4)
    cells = count // 8
    restored = set()
    duration = 7
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        procs = {}

        def launch(i, resume=False):
            mode = "resume" if resume else "create"
            output = root / mode
            output.mkdir(exist_ok=True)
            run_s = duration - (time.monotonic() - start)
            args = [str(BINARY), "net", f"uid={roster[i]}", "role=member" if i else "role=leader",
                    f"log_id={i}", f"session={session}", f"succession={','.join(roster)}",
                    "capacity=64", f"cells={cells}", f"cell={i % cells}", "iface=127.0.0.1",
                    f"group=239.255.83.1:{port}", "loop=1", "warmup_s=0.2", f"out={output}",
                    f"duration_s={run_s:.4f}", "input_hz=0", f"voter_dir={root}/peer-{i}",
                    f"voter_start={mode}", f"replace_voters={int(rotate)}"]
            procs[i] = subprocess.Popen(args, stdout=subprocess.PIPE, text=True)

        def stop(indices):
            for i in indices:
                p = procs[i]
                assert p.poll() is None and (root / f"peer-{i}/state").is_file()
                p.kill()
            for i in indices:
                p = procs.pop(i)
                p.communicate(timeout=5)
                assert p.returncode == -9

        def until(t):
            time.sleep(max(0, start+t-time.monotonic()))

        try:
            start = time.monotonic()
            for i in range(count):
                launch(i)
            assert time.monotonic() - start < 1
            until(1.5)
            if case == "simultaneous":
                stop([0, 3, 4])
            elif case == "cell":
                stop(list(range(4, count, cells)))
            elif case in ("staggered", "restart"):
                stop([3, 4])
                until(3.5)
                if case == "restart":
                    stop(list(procs))
                    restored = set(range(count))
                    for i in range(count):
                        launch(i, True)
                else:
                    stop([0])
            rows = {}
            for i, p in procs.items():
                stdout, _ = p.communicate(timeout=12)
                if p.returncode:
                    raise RuntimeError((i, p.returncode, stdout))
                rows[i] = json.loads(stdout.splitlines()[-1])
        finally:
            for p in procs.values():
                if p.poll() is None:
                    p.kill()
                p.wait()

        # Same-cell fallback uses the lowest live nonvoter. For a pair of
        # simultaneous losses the lower outgoing index is considered first.
        seats = [0, 1, 2, 3, 4]
        revision = 1
        writer = None if case in ("simultaneous", "staggered") else 0
        if rotate and case in ("staggered", "restart"):
            seats = [0, 1, 2, 5, 6] if cells == 1 else [0, 1, 2, 11, 12]
            revision = 3
            if case == "staggered":
                writer = 1
                seats = sorted(seats[1:] + [7 if cells == 1 else 8])
                revision = 5
        writers = []
        end_state_ns = []
        changes = []
        state_sent = []
        state_deferred = []
        authority_deferred = []
        for i, row in rows.items():
            assert row["what"] == "net_done"
            assert row["ledger_violations"] == row["decode_failures"] == row["send_failures"] == 0
            assert row["ledger_max_rolling_bits"] <= 200000
            result = row["session"]
            assert result["durable"] and not result["storage_failed"]
            assert result["state"] == "ready" and result["index"] == i, result
            assert result["epoch"] == 1 and result["revision"] == revision, result
            assert result["roster"] == roster and result["departed"] == []
            assert result["voter_mask"] == sum(1 << j for j in seats), result
            assert result["leader_uid"] == roster[writer or 0], result
            if result["role"] == "leader":
                writers.append(i)
            mode = "resume" if i in restored else "create"
            lines = (root / mode / f"tx_{i}.csv").read_text().splitlines()
            end_state_ns.append(max(int(x.split(",")[1]) for x in lines
                                    if x.startswith("S,") and ",state,1," in x))
            state_sent.append(sum(x.startswith("S,") and ",state,1," in x for x in lines))
            state_deferred.append(row["deferred"].get("state",0))
            authority_deferred.append(sum(x.startswith("D,") and ",control,15," in x for x in lines))
            notes = [int(x.split(",")[1]) for x in lines if ",voter_replaced," in x]
            if case == "staggered" and rotate:
                assert len(notes) == 3, (i, notes)
                changes.append(notes)
        assert min(end_state_ns) > (2.5 if restored else 6) * 1e9, min(end_state_ns)
        assert writers == ([] if writer is None else [writer]), writers
        terms = {r["session"]["writer_term"] for r in rows.values()}
        assert len(terms) == 1
        return dict(case=case, peers=count, rotate=rotate, completed=len(rows), writer=writer,
                    seats=seats, revision=revision, term=terms.pop(),
                    last_local_change_ms=[round(max(t)/1e6, 1) for t in zip(*changes)],
                    peak_rolling_bits=max(r["ledger_max_rolling_bits"] for r in rows.values()),
                    state_sent=sum(state_sent), state_deferred=sum(state_deferred),
                    authority_deferred=sum(authority_deferred),
                    deferrals=sum(sum(r["deferred"].values()) for r in rows.values()),
                    ledger_violations=0, decode_failures=0, send_failures=0)


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run with Python assertions enabled")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--full", action="store_true", help="include eight cells of eight")
    args = parser.parse_args()
    for size in ([8, 64] if args.full else [8]):
        for case, rotate in [("staggered", False), ("staggered", True),
                             ("simultaneous", True), ("restart", True),
                             ("cell" if size == 64 else "intact", True)]:
            print(json.dumps(trial(size, case, rotate)), flush=True)
