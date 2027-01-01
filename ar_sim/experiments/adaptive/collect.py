"""Validate the paired design and assemble all run-level inputs to analyze.py."""
import argparse
import csv
import gzip
import io
import statistics
from pathlib import Path

from pilot import rows
from run import cases, folder, verify
from audit import summarize


def write(path, records):
    # Deterministic gzip, including timestamp, to keep all 64 sender ledgers.
    src = io.StringIO()
    writer = csv.DictWriter(src, records[0], lineterminator='\n')
    writer.writeheader()
    writer.writerows(records)
    data = src.getvalue().encode()
    if path.suffix == '.gz':
        data = gzip.compress(data, mtime=0)
    path.write_bytes(data)


def ranking(work):
    report = []
    for seed in range(106, 111):
        run = folder(work, ('primary', seed, 'B1', 5))
        second = [x for x in rows(run, 'decisions')
                  if x['slot'] == '2' and 45_000_000 <= int(x['tick']) < 585_000_000]
        for arm in ['C', 'D']:
            ranked = sorted(second, key=lambda x: float(x['score_' + arm.lower()]))
            for k in range(5):
                part = ranked[k*len(ranked)//5:(k+1)*len(ranked)//5]
                mean = statistics.mean(float(r['offline_gain']) for r in part)
                report.append(dict(seed=seed, arm=arm, quintile=k+1,
                                   n=len(part), proxy_gain_m2=round(mean, 8)))
    return report


def quality(work):
    """First choice in every active five-sample block, including deferrals."""
    report = []
    for arm in ('C', 'D'):
        path = folder(work, ('nav', 1001, arm, 5))
        choices = [r for r in rows(path, 'decisions') if r['slot'] == '2'
                   and 45_000_000 <= int(r['tick']) < 585_000_000]
        check(len(choices) == 64 * 60 * 3, arm)
        for poor in (0, 1):
            subset = [int(r['request']) for r in choices if int(r['poor']) == poor]
            report.append(dict(scenario='nav', seed=1001, arm=arm, slot=2, poor=poor,
                               opportunities=len(subset), requests=sum(subset),
                               request_pct=round(100 * statistics.mean(subset), 5)))
    return report


def check(condition, msg):
    if not condition:
        raise ValueError(msg)


def collect(work, dest):
    verify(work)
    dest.mkdir(exist_ok=True)
    metrics, senders, windows = [], [], []
    shared = {}
    for stage in ['tune', 'pilot', 'test', 'stress', 'sweep', 'smooth']:
        for case in cases(stage):
            s, seed, arm, b = case
            if seed == '101repeat':
                continue
            path = folder(work, case)
            meta = dict(scenario=s, seed=seed, arm=arm, block=b)
            result, = rows(path, 'metrics')
            m = {k: int(v) if v.isdigit() else float(v) for k,v in result.items()}
            ledgers = list(rows(path, 'senders'))
            periods = list(rows(path, 'windows'))
            check([int(r['id']) for r in ledgers] == list(range(64)), case)
            check(m['frames']+m['missing'] == 64*56*90*60, case)
            check(m['obligations'] > 0 and m['obligations'] % 63 == 0, case)
            check(m['session_bits'] == sum(int(r['bits']) for r in ledgers), case)
            check(m['session_tx'] == sum(int(r['tx']) for r in ledgers), case)
            check(m['rolling'] == max(int(r['rolling']) for r in ledgers), case)
            check(m['all_bits'] == sum(int(r['total_bits']) for r in ledgers), case)
            check(len(periods) == b+5, case)
            check(all(int(x['frames']) == 45*int(x['windows']) for x in periods), case)
            for key in ('phase','kind'):
                check(sum(int(x['frames']) for x in periods if x['group'] == key)
                      == int(periods[0]['frames']), case)
            invariant = (m['input_trace'], m['obligations'], m['near'],
                         tuple(x['frames'] for x in periods[:5]))
            check(shared.setdefault((s,seed), invariant) == invariant, case)
            for r in ledgers:
                if arm != 'B0':
                    chosen = sum(int(r[k]) for k in ('early','center','late'))
                    check(int(r['requests']) == chosen + 1, case)
                    if arm == 'B1':
                        check(chosen == int(r['center']), case)
                check(0 < int(r['tx']) <= int(r['requests']), case)
            metrics.append({**meta, **result})
            senders.extend({**meta, **r} for r in ledgers)
            windows.extend({**meta, **r} for r in periods)
    check(len(metrics) == 522, len(metrics))
    write(dest/'runs.csv', metrics)
    write(dest/'senders.csv.gz', senders)
    write(dest/'windows.csv.gz', windows)
    write(dest/'ranking.csv', ranking(work))
    write(dest/'quality.csv', quality(work))
    summarize(work, dest)
    print(f"Validated {len(metrics)} runs and {len(senders)} sender records")


if __name__ == '__main__':
    p = argparse.ArgumentParser()
    p.add_argument('work', type=Path)
    p.add_argument('dest', type=Path)
    args = p.parse_args()
    collect(args.work, args.dest)
