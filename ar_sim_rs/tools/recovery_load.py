"""Matched, disposable Linux loopback trials for session recovery under load."""
import argparse
from collections import Counter, defaultdict, deque
import json
import math
from pathlib import Path
import random
import secrets
import socket
import subprocess
import time

BINARY = Path(__file__).resolve().parents[1] / "target/release/ar_device"
NS = 1_000_000
DEADLINE = 59 * NS
DURATION = 7500
# No input in the 100 ms preceding a cut. Give the last burst time to drain.
BURSTS = (1050, 1620, 2200, 2650, 3100, 3660, 4250, 4750, 5300, 5860, 6300, 6800)
CUTS = {"intact": [], "early": [(1500, (3, 4)), (1900, (0,))],
        "late": [(1500, (3, 4)), (3500, (0,))],
        "together": [(1500, (0, 3, 4))]}
# name, failure schedule, freeze seats, discard first N copies, file delay ms, dir delay ms
ARMS = [
    ("intact", "intact", 0, 0, 0, 0),
    ("fixed", "late", 1, 0, 0, 0),
    ("late", "late", 0, 0, 0, 0),
    ("early", "early", 0, 0, 0, 0),
    ("together", "together", 0, 0, 0, 0),
    ("erase2", "late", 0, 2, 0, 0),
    ("file30", "late", 0, 0, 30, 0),
    ("dir30", "late", 0, 0, 0, 30),
    ("both", "late", 0, 2, 30, 0),
    ("intact_erase2", "intact", 0, 2, 0, 0),
    ("intact_file30", "intact", 0, 0, 30, 0),
]


EXTRA = [
    ("spread_intact", "intact", 0, 0, 0, 0),
    ("spread_late", "late", 0, 0, 0, 0),
]


def trace(i, seed, label=""):
    if label.startswith("spread_"):
        # Permute 64 evenly spaced offsets without moving events across a fault.
        slots = list(range(64))
        random.Random(seed).shuffle(slots)
        widths = {1620: 170, 6800: 200}
        return [t + slots[i] * widths.get(t, 300) // 64 for t in BURSTS]
    rng = random.Random(seed * 100 + i)
    return [t if t in (2200, 3660, 4250, 5860) else t+rng.randrange(100) for t in BURSTS]


class FaultTiming(Exception):
    """Controller could not meet the fault schedule."""


def execute(root, binary, n, arm, seed):
    label, schedule, freeze, erase, file_ms, dir_ms = arm
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    roster = [f"{i+1:08x}" for i in range(n)]
    session = secrets.token_hex(4)
    cells = n // 8
    procs, signals, finished, starts = {}, {}, {}, {}
    start_us = time.time_ns() // 1000 + 700000
    try:
        for i in range(n):
            inputs = ','.join(map(str, trace(i, seed, label)))
            args = [str(binary), "net", f"uid={roster[i]}", "role=member" if i else "role=leader",
                    f"log_id={i}", f"session={session}", f"succession={','.join(roster)}",
                    "capacity=64", f"cells={cells}", f"cell={i % cells}", "iface=127.0.0.1",
                    f"group=239.255.84.1:{port}", "loop=1", f"out={root}",
                    f"duration_s={DURATION/1000}", "input_hz=0", f"voter_dir={root}/peer-{i}",
                    "voter_start=create", "replace_voters=1", "shared_objects=1", "marker_cap=1",
                    f"trial_start_us={start_us}", f"trial_inputs_ms={inputs}", f"trial_fixed={freeze}",
                    f"trial_erase={erase}", f"trial_file_ms={file_ms}", f"trial_dir_ms={dir_ms}"]
            if i in (n-3, n-2):
                args.append("marker_at_s=3.65")
            if i == n-1:
                args.append("delete_at_s=5.85")
            procs[i] = subprocess.Popen(args, stdout=subprocess.PIPE, text=True)
        for at, indices in CUTS[schedule]:
            time.sleep(max(0, (start_us+at*1000-time.time_ns()/1000)/1e6))
            for i in indices:
                assert procs[i].poll() is None and (root/f"peer-{i}/state").is_file()
                procs[i].kill()
                signals[i] = time.time_ns()-start_us*1000
                if abs(signals[i]-at*NS) >= 50*NS:
                    raise FaultTiming(signals)
        for i, proc in procs.items():
            stdout, _ = proc.communicate(timeout=12)
            lines = stdout.splitlines()
            assert proc.returncode == (-9 if i in signals else 0), (i, stdout)
            info = json.loads(lines[0])
            assert info["what"] == "net_start"
            starts[i] = (info["utc_start_us"] - start_us)*1000
            if i not in signals:
                finished[i] = json.loads(lines[-1])
    finally:
        for p in procs.values():
            if p.poll() is None:
                p.kill()
            p.wait()
    meta = dict(arm=label, seed=seed, peers=n, starts=starts, signals=signals, finished=finished)
    (root/"meta.json").write_text(json.dumps(meta))
    return meta


def collect(base, binary, sizes, seeds, arms):
    for seed in seeds:
        for n in sizes:
            order = arms.copy()
            random.Random(seed+n).shuffle(order)
            for arm in order:
                root = base/f"{n}-{seed}-{arm[0]}"
                for attempt in range(3):
                    root.mkdir(parents=True)
                    try:
                        meta = execute(root, binary, n, arm, seed)
                        break
                    except FaultTiming as exc:
                        dest = root.with_name(f"aborted-{root.name}-{attempt}")
                        root.rename(dest)
                        (dest/"reason.txt").write_text(str(exc))
                        print(dest.name, exc, flush=True)
                        if attempt == 2:
                            raise
                rows = meta['finished'].values()
                print(root.name, sorted({r["session"]["revision"] for r in rows}),
                      [r['index'] for r in rows if r['session']['role'] == 'leader'],
                      max(r['ledger_max_rolling_bits'] for r in rows), flush=True)


def percentile(values, fraction):
    return sorted(values)[math.ceil(fraction*len(values))-1] if values else None


def ms(v):
    return None if v is None else round(v/NS, 3)


def obligations(n, seed, signals, label=""):
    # Use scheduled inputs, including any delayed or never transmitted.
    for owner in range(n):
        for seq, onset_ms in enumerate(trace(owner, seed, label), 1):
            onset = onset_ms * NS
            if onset >= signals.get(owner, math.inf):
                continue
            for peer in range(n):
                if peer != owner and onset < signals.get(peer, math.inf):
                    yield (peer, owner, seq), onset


def delays(owed, published):
    assert published.keys() <= owed.keys()
    observed = [t-owed[key] for key, t in published.items()]
    assert not observed or min(observed) >= 0
    missing = len(owed)-len(observed)
    return dict(owed=len(owed), missing=missing, late=sum(t > DEADLINE for t in observed),
                p99_ms=ms(percentile(observed, .99)), max_ms=ms(max(observed, default=None)))


def score(root):
    meta = json.loads((root/"meta.json").read_text())
    n, seed, label = (meta[k] for k in ('peers', 'seed', 'arm'))
    starts, kills, done = [{int(k): v for k, v in meta[name].items()}
                           for name in ('starts', 'signals', 'finished')]
    schedule, _, erased, _, _ = next(arm[1:] for arm in ARMS + EXTRA if arm[0] == label)
    cuts = {i: at * NS for at, indices in CUTS[schedule] for i in indices}
    assert set(starts) == set(range(n)) and set(kills) == set(cuts)
    assert all(abs(kills[i] - at) < 50 * NS for i, at in cuts.items())
    assert set(done) == set(range(n)) - set(kills)
    assert all(row['what']=='net_done' and row['index']==i and row['session']['durable']
               and not row['session']['storage_failed'] for i, row in done.items())
    owed = dict(obligations(n, seed, kills, label))
    published, emitted, first_send = {}, {}, {}
    accepted_rx = {}
    views, commits, changes, beats = (defaultdict(list) for _ in range(4))
    offsets, gaps = [], []
    max_bits = max_background = copies = 0
    duplicate = 0
    pose_counts = [0, 0]
    for peer, start in starts.items():
        window = deque()
        total = background = local_peak = 0
        for line in (root/f"tx_{peer}.csv").read_text().splitlines():
            row = line.split(',')
            tag = row[0]
            t = start + int(row[1])
            if tag == "C":
                offsets.append(abs(int(row[1])))
            elif tag == "P":
                key = (peer, int(row[2]), int(row[3]))
                if key in published:
                    duplicate += 1
                published.setdefault(key, t)
            elif tag == "E":
                key = peer, int(row[2])
                assert key not in emitted
                emitted[key] = t
            elif tag == "V":
                views[peer].append((t, int(row[2]), int(row[3]), row[4]))
            elif tag == "L":
                what = row[2]
                if what in ("marker_committed", "tombstone_committed"):
                    commits[peer].append((what, *map(int, row[3:6])))
                if what in ("leadership_changed", "voter_replaced", "marker_committed", "tombstone_committed"):
                    changes[peer].append((t, what, *map(int, row[3:6])))
                if what == "heartbeat_seen" and row[3] == "0":
                    beats[peer].append(start+int(row[5]))
            elif tag == "S":
                kind = row[2]
                bits = (int(row[6])+56)*8
                base = bits if kind in ("state","control") else 0
                while window and window[0][0]+1000*NS <= t:
                    _, old, regular = window.popleft()
                    total -= old
                    background -= regular
                window.append((t,bits,base))
                total += bits
                background += base
                local_peak = max(local_peak, total)
                max_background = max(max_background, background)
                if kind == 'urgent' and row[3] == "0":
                    copies += 1
                    first_send.setdefault((peer,int(row[4])),t)
                if kind == "state" and peer in done:
                    pose_counts[int(row[5])] += 1
        max_bits = max(max_bits,local_peak)
        if peer in done:
            assert local_peak == done[peer]['ledger_max_rolling_bits']
            # Gaps between fresh updates at the socket, on continuously live pairs.
            last = {}
            received = defaultdict(int)
            for line in (root/f"rx_{peer}.csv").read_text().splitlines():
                r = line.split(',')
                if r[0] == 'R' and r[4] == '0' and r[-1] == '1':
                    key = (peer,int(r[3]),int(r[5]))
                    received[key] += 1
                    if received[key] == erased+1:
                        accepted_rx[key] = start+int(r[1])
                if r[0]!='R' or r[4]!='1' or r[-1]!='1':
                    continue
                owner, seq, at = int(r[2]), int(r[5]), int(r[1])
                if owner not in done:
                    continue
                prev, stamp = last.get(owner, (0, 0))
                if seq > prev:
                    if prev:
                        gaps.append(at-stamp)
                    last[owner] = (seq,at)
    assert len(offsets)==len(done)
    stages = dict(no_send=0, sender=0, delivery=0, application=0, incomplete_log=0)
    for key,onset in owed.items():
        peer,src,seq = key
        deadline = onset+DEADLINE
        if published.get(key, math.inf) <= deadline:
            continue
        if (src,seq) not in first_send:
            stages['no_send'] += 1
        elif first_send[src,seq] > deadline:
            stages['sender'] += 1
        elif peer not in done:
            stages['incomplete_log'] += 1
        elif accepted_rx.get(key,math.inf) > deadline:
            stages['delivery'] += 1
        else:
            stages['application'] += 1
    # The application timestamp must follow the selected arrival, even for a repair.
    assert all(k in accepted_rx and accepted_rx[k] <= t for k,t in published.items() if k[0] in done)
    expected = {(src, seq): t for (_,src,seq), t in owed.items()}
    assert all(expected.get(k)==v for k,v in emitted.items())
    assert first_send.keys() <= emitted.keys()
    start_delays = [t - expected[k] for k, t in first_send.items()]
    assert all(t >= 0 for t in start_delays)
    marks = sorted(set(tuple(commits[i]) for i in done))
    distinct_creates = {op[1:3] for events in marks for op in events if op[0]=='marker_committed'}
    decisions = defaultdict(set)
    for log in changes.values():
        for t, what, a, b, rev in log:
            decisions[rev].add((what,a,b))
    conflicts = sum(len(x)>1 for x in decisions.values())
    states = [row['session'] for row in done.values()]
    keys = ('revision','writer_term','leader_uid','voter_mask','retained_digest','epoch')
    snapshots = Counter(tuple(s[k] for k in keys) for s in states)
    agree = len(snapshots) == 1
    final_views = [dict(count=count, **dict(zip(keys, key)))
                   for key, count in snapshots.most_common()]
    writers = sorted(s['index'] for s in states if s['role']=='leader')
    # A terminal tombstone must agree with a recorded creation of that same key.
    closed = (agree and len(marks)==1 and len(marks[0])==2 and
              marks[0][0][0]=='marker_committed' and marks[0][1][0]=='tombstone_committed'
              and marks[0][0][1:3]==marks[0][1][1:3] and all(
                  s['tombstones']==1 and not s['live_markers'] and s['markers_ready']
                  and not s['marker_pending'] for s in states))
    def latest_view(live):
        times = [next((t for t,count,l,_ in views[i] if count==1 and l==live),None) for i in done]
        return None if None in times else max(times)

    def moments(what):
        return [t for i in done for t,kind,*_ in changes[i] if kind==what]

    election = moments('leadership_changed')
    fault = kills.get(0)
    successor = writers[0] if len(writers)==1 and fault else None
    election_at = next((t for t,k,a,_,_ in changes[successor]
                        if k=='leadership_changed' and a==successor),None)
    last_beat = max((t for t in beats[successor] if election_at and t <= election_at),
                    default=None)
    # Trace the first learned writer change even when another election followed.
    first_successor = min((t for t in election if fault and t >= fault), default=None)
    moves = {rev for log in changes.values() for t,k,a,b,rev in log if k=='voter_replaced'}
    elections = {rev for log in changes.values() for t,k,a,b,rev in log if k=='leadership_changed'}
    counts = {i: sum(1 for t,k,*_ in changes[i] if k=='voter_replaced' and fault and t<fault)
              for i in done}
    granted = moments("marker_committed")
    live, dead = latest_view(1), latest_view(0)
    after = {k:t for k,t in owed.items() if fault is not None and t>=fault}
    result = dict(peers=n,seed=seed,arm=label,signals_ms={i:ms(t) for i,t in kills.items()},
                  active=len(done),writers=writers,agreement=agree,conflicts=conflicts,
                  final_views=final_views,
                  markers_ready=sum(s['markers_ready'] for s in states),
                  revisions=sorted({s['revision'] for s in states}),
                  seats=sorted({s['voter_mask'] for s in states}),
                  pending=sum(s['marker_pending'] for s in states),
                  grants=len(distinct_creates),deleted=closed,
                  visible_live_ms=ms(live),visible_deleted_ms=ms(dead),
                  elections=len(elections),moves=len(moves),swaps_before_fault_min=min(counts.values()),
                  fault_to_first_election_ms=ms(first_successor-fault if first_successor else None),
                  fault_to_writer_ms=ms(election_at-fault if election_at and fault else None),
                  heartbeat_to_writer_ms=ms(election_at-last_beat if election_at and last_beat else None),
                  fault_to_grant_ms=ms(min(granted)-fault if granted and fault else None),
                  last_election_ms=ms(max(election,default=None)),
                  inputs=len(expected),unemitted=len(expected)-len(first_send),
                  copies=copies,duplicates=duplicate,clock_drift_us=max(offsets),
                  first_send_max_ms=ms(max(start_delays,default=None)),
                  urgent=delays(owed,published),miss_stages=stages,
                  fully_observed_gaps=len(gaps),
                  reporting_cpu_cores=round(sum(r['cpu_pct_of_one_core'] for r in done.values())/100,3),
                  final_digests=len({s['retained_digest'] for s in states}),
                  distinct_marker_histories=len(marks),
                  post_fault=delays(after,{k:t for k,t in published.items() if k in after}),
                  total_peak_bits=max_bits,state_control_peak_bits=max_background,
                  poses=pose_counts,pose_gap_p99_ms=ms(percentile(gaps,.99)),
                  pose_gap_max_ms=ms(max(gaps,default=None)),
                  deferred_poses=sum(r['deferred'].get('state',0) for r in done.values()),
                  transport_errors=sum(r[k] for r in done.values() for k in
                                       ('decode_failures','send_failures','ledger_violations')))
    assert sum(stages.values())==result["urgent"]["late"]+result["urgent"]["missing"]
    return result


def matrix(full):
    if full:
        yield [8, 64], [4101, 4102], ARMS
        yield [64], [4101, 4102], EXTRA
    else:
        yield [8], [4101], ARMS


def main():
    if not __debug__:
        raise SystemExit("Enable assertions to check trial invariants")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="new trace directory, or existing traces to rescore")
    parser.add_argument("--binary", type=Path, default=BINARY)
    parser.add_argument("--full", action="store_true", help="both sizes and seeds, plus spread controls")
    parser.add_argument("--analyze-only", action="store_true", help="rebuild results from recorded trials")
    args = parser.parse_args()
    base = args.out.resolve()
    if not args.analyze_only:
        base.mkdir(parents=True)
        for sizes, seeds, arms in matrix(args.full):
            collect(base, args.binary.resolve(), sizes, seeds, arms)
    runs = {f"{n}-{seed}-{arm[0]}" for sizes, seeds, arms in matrix(args.full)
            for n in sizes for seed in seeds for arm in arms}
    found = {p.name for p in base.iterdir() if p.is_dir() and (p/"meta.json").is_file()}
    if found != runs:
        parser.error(f"missing {sorted(runs-found)}, unexpected {sorted(found-runs)}")
    for path in sorted(base.glob("aborted-*")):
        print("Excluded", path.name, (path/"reason.txt").read_text())
    rows = []
    for name in sorted(runs):
        row = score(base/name)
        assert name == f"{row['peers']}-{row['seed']}-{row['arm']}"
        rows.append(json.dumps(row, sort_keys=True))
        print(name, row["urgent"], flush=True)
    (base/"results.jsonl").write_text("\n".join(rows)+"\n")


if __name__ == "__main__":
    main()
