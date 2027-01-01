"""Real UDP loopback exercise for Linux. Build ar_device in release mode first."""
import argparse
import json
import secrets
import socket
import subprocess
import tempfile
from pathlib import Path

BINARY = Path(__file__).resolve().parents[1] / "target/release/ar_device"


def run(count, stops, leave=False):
    # A distinct port and session per run. Cell assignment spreads the five voters.
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    roster = ",".join(f"{i+1:08x}" for i in range(count))
    session = secrets.token_hex(4)
    cells = count // 8
    with tempfile.TemporaryDirectory() as folder:
        processes = []
        try:
            for i in range(count):
                args = [
                    str(BINARY), "net", f"uid={i+1:08x}", "role=member" if i else "role=leader",
                    f"log_id={i}", f"session={session}", f"succession={roster}", "capacity=64",
                    f"cells={cells}", f"cell={i % cells}", "iface=127.0.0.1",
                    f"group=239.255.81.1:{port}", "loop=1", "warmup_s=0.2", f"out={folder}",
                    "duration_s=1.5" if i < stops and not leave else "duration_s=5",
                ]
                if leave and i == 0:
                    args.append("leave_at_s=1.5")
                processes.append(subprocess.Popen(args, stdout=subprocess.PIPE, text=True))
            rows = []
            for i, process in enumerate(processes):
                stdout, _ = process.communicate(timeout=15)
                if process.returncode:
                    raise RuntimeError((i, stdout))
                row = json.loads(stdout.splitlines()[-1])
                assert row["what"] == "net_done"
                assert row["ledger_violations"] == row["decode_failures"] == row["send_failures"] == 0, row
                assert row["ledger_max_rolling_bits"] <= 200000
                rows.append(row)
        finally:
            for process in processes:
                if process.poll() is None:
                    process.kill()
                process.wait()
        active = rows[stops:]
        elected = stops in (1, 2)
        wanted = f"{(stops if elected else 0)+1:08x}"
        for i, row in enumerate(active, stops):
            result = row["session"]
            assert row["index"] == i and result["state"] == "ready", row
            assert result["leader_uid"] == wanted, row
            assert result["epoch"] == (2 if leave else 1), row
            assert result["departed"] == ([0] if leave else []), row
            assert row["indications"].get("on_leadership_changed", 0) == int(elected), row
            log = (Path(folder) / f"tx_{i}.csv").read_text().splitlines()
            assert any(line.startswith("S,") and ",state,1," in line and
                       int(line.split(",")[1]) > 3_000_000_000 for line in log)
        writers = [r["index"] for r in active if r["session"]["role"] == "leader"]
        assert writers == ([] if stops >= 3 else [stops]), writers
        assert len({r["session"]["writer_term"] for r in active}) == 1
        return dict(peers=count, cells=cells, stopped=stops, explicit_leave=leave,
                    survivors=len(active), writer_indices=writers,
                    term=active[0]["session"]["writer_term"],
                    peak_rolling_bits=max(r["ledger_max_rolling_bits"] for r in rows),
                    deferrals=sum(sum(r["deferred"].values()) for r in rows),
                    ledger_violations=0, decode_failures=0, send_failures=0)


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run with Python assertions enabled")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--full", action="store_true", help="also run eight cells of eight")
    args = parser.parse_args()
    for failures in range(4):
        print(json.dumps(run(8, failures)), flush=True)
    print(json.dumps(run(8, 1, leave=True)), flush=True)
    if args.full:
        print(json.dumps(run(64, 1)), flush=True)
