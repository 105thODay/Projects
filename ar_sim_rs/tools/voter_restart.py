"""Linux UDP multicast restart checks. Run from a release build of ar_device."""
import argparse
import json
from pathlib import Path
import secrets
import socket
import subprocess
import tempfile
import time

BINARY = Path(__file__).resolve().parents[1] / "target/release/ar_device"


def run(count, scenario):
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    roster = [f"{i+1:08x}" for i in range(count)]
    session = secrets.token_hex(4)
    cells = count // 8
    cold = scenario in ("all", "minority")
    elected = 0 if cold else (2 if scenario == "two_writers" else 1)
    after_election = scenario == "all_after_election"
    stopped = list(range(count if cold or after_election else elected))
    restored = [0, 1] if scenario == "minority" else stopped
    active = sorted((set(range(count)) - set(stopped)) | set(restored))
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        processes = {}

        def launch(i, mode, duration):
            output = root / mode
            output.mkdir(exist_ok=True)
            args = [
                str(BINARY), "net", f"uid={roster[i]}", "role=member" if i else "role=leader",
                f"log_id={i}", f"session={session}", f"succession={','.join(roster)}",
                "capacity=64", f"cells={cells}", f"cell={i % cells}", "iface=127.0.0.1",
                f"group=239.255.81.1:{port}", "loop=1", "warmup_s=0.2", f"out={output}",
                f"duration_s={duration:.3f}", "input_hz=0", f"voter_dir={root}/peer-{i}",
                f"voter_start={mode}", "opportunity_hz=90",
            ]
            processes[i] = subprocess.Popen(args, stdout=subprocess.PIPE, text=True)

        try:
            start = time.monotonic()
            for i in range(count):
                launch(i, "create", 9)
            time.sleep(1.4)
            for i in stopped:
                proc = processes[i]
                assert proc.poll() is None and (root / f"peer-{i}/state").is_file()
                proc.kill()
                proc.communicate(timeout=5)
                assert proc.returncode == -9
                if not cold and (not after_election or i == 0):
                    time.sleep(1.4)  # let the remaining voters elect a successor
            for i in restored:
                launch(i, "resume", 5 if cold or after_election else 9 - (time.monotonic() - start))
            rows = {}
            for i in active:
                proc = processes[i]
                stdout, _ = proc.communicate(timeout=15)
                if proc.returncode:
                    raise RuntimeError((i, proc.returncode, stdout))
                rows[i] = json.loads(stdout.splitlines()[-1])
        finally:
            for proc in processes.values():
                if proc.poll() is None:
                    proc.kill()
                proc.wait()

        writers = []
        for i, row in rows.items():
            assert row["what"] == "net_done"
            assert row["ledger_violations"] == row["decode_failures"] == row["send_failures"] == 0
            assert row["ledger_max_rolling_bits"] <= 200000
            result = row["session"]
            assert result["durable"] and not result["storage_failed"]
            assert result["state"] == "ready" and result["index"] == i, result
            assert result["epoch"] == 1 and result["revision"] == elected + 1, result
            assert result["roster"] == roster and result["departed"] == []
            assert result["leader_uid"] == roster[elected], result
            if result["role"] == "leader":
                writers.append(i)
            mode = "resume" if i in restored else "create"
            log = (root / mode / f"tx_{i}.csv").read_text().splitlines()
            seqs = [int(line.split(",")[4]) for line in log
                    if line.startswith("S,") and ",state,1," in line]
            assert seqs and min(seqs) > (9 * 90 * 2 + 4 if i in restored else 0), (i, seqs[:3])
            if i in restored:
                assert any(",authority_restored," in line for line in log)
                assert any(",writer_revalidated," in line for line in log) == (i == elected and len(active) >= 3)
        assert writers == ([] if scenario == "minority" else [elected]), writers
        terms = {r["session"]["writer_term"] for r in rows.values()}
        assert len(terms) == 1 and (not cold or terms == {64})
        sizes = [(root / f"peer-{i}/state").stat().st_size for i in active]
        return dict(scenario=scenario, peers=count, cells=cells, killed=len(stopped),
                    resumed=len(restored), final_processes=len(active), writers=writers,
                    term=terms.pop(), revision=elected + 1, epoch=1,
                    peak_rolling_bits=max(r["ledger_max_rolling_bits"] for r in rows.values()),
                    max_snapshot_bytes=max(sizes),
                    writes_final_processes=sum(r["session"]["authority_writes"] for r in rows.values()),
                    ledger_violations=0, decode_failures=0, send_failures=0)


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run with Python assertions enabled")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--full", action="store_true", help="include 64 peers in eight cells")
    args = parser.parse_args()
    for case in ("all", "minority", "two_writers"):
        print(json.dumps(run(8, case)), flush=True)
    if args.full:
        for case in ("writer", "all", "all_after_election"):
            print(json.dumps(run(64, case)), flush=True)
