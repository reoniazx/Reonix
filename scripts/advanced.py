"""Local Reonix performance tools. Use only trusted programs and revisions."""
import argparse
import csv
import html
import json
import math
import os
from collections import Counter, deque
from pathlib import Path
import re
import statistics
import subprocess
import sys
import tempfile
import time


def publish(folder, sections):
    folder.mkdir(mode=0o700, parents=True, exist_ok=True)
    page = ['<!doctype html><meta charset=utf-8><title>Reonix · Performance</title>',
            '<style>body{background:#101721;color:#edf3fd;font:15px system-ui;margin:4vw}'
            'section{overflow:auto}table{border-collapse:collapse;width:100%}'
            'td,th{padding:10px;text-align:left;border-bottom:1px solid #344253;white-space:nowrap}'
            'th,h2{color:#76e6c1}td{font-variant-numeric:tabular-nums}meter{margin-left:12px}</style>',
            '<h1>Reonix · Performance</h1>']
    for title, rows in sections.items():
        if not rows:
            continue
        page.append(f'<section><h2>{html.escape(title)}</h2><table><tr>')
        keys = list(dict.fromkeys(k for row in rows for k in row))
        page.extend(f'<th>{html.escape(k)}</th>' for k in keys)
        page.append('</tr>')
        for row in rows:
            page.append('<tr>')
            for k in keys:
                v = row.get(k)
                s = '—' if v is None else html.escape(str(v))
                if k.endswith('%') and isinstance(v, (int, float)):
                    s += f'<meter max="100" value="{v}"></meter>'
                page.append(f'<td>{s}</td>')
            page.append('</tr>')
        page.append('</table></section>')
    for name, data in [('report.json', json.dumps(sections, indent=2, allow_nan=False)),
                       ('index.html', ''.join(page))]:
        with tempfile.NamedTemporaryFile('w', dir=folder, delete=False, encoding='utf8') as f:
            f.write(data)
        os.replace(f.name, folder / name)
    print(folder / 'index.html', flush=True)


EVENTS = 'cycles instructions cache-references cache-misses branches branch-misses'.split()


def hardware(lines):
    counts = {}
    for row in csv.reader(lines, delimiter=';'):
        row = [v.strip() for v in row]
        if len(row) < 3 or row[2] not in EVENTS or row[0].startswith('<'):
            continue
        event = row[2]
        if event in counts:
            raise ValueError('Expected one aggregate per event')
        value = int(row[0])
        if value < 0:
            raise ValueError('Negative counter')
        counts[event] = value
    if not counts:
        raise ValueError('No supported perf stat counters')
    def ratio(a, b, scale=1):
        if a in counts and counts.get(b):
            return round(scale * counts[a] / counts[b], 4)
    return {'Hardware': [{k: counts.get(k) for k in EVENTS}],
            'Rates': [{'IPC': ratio('instructions', 'cycles'),
                       'Cache miss %': ratio('cache-misses', 'cache-references', 100),
                       'Branch miss %': ratio('branch-misses', 'branches', 100),
                       'Cache MPKI': ratio('cache-misses', 'instructions', 1000),
                       'Branch MPKI': ratio('branch-misses', 'instructions', 1000)}]}


def counters(args):
    if args.input:
        if args.command:
            raise ValueError('Choose a saved file or a command')
        return hardware(args.input.read_text().splitlines())
    if sys.platform == 'darwin':
        raise ValueError('Use --input with named perf counters on macOS. Live perf stat requires Linux.')
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / 'stat'
        subprocess.run(['perf', 'stat', '--no-big-num', '-x', ';', '-o', path,
                        '-e', ','.join(EVENTS), '--', *command(args)], check=True,
                       env=dict(os.environ, LC_ALL='C'))
        return hardware(path.read_text().splitlines())


def probes(lines):
    tasks, locks, layouts, fields = {}, {}, [], []
    for line in lines:
        row = json.loads(line)
        name, kind = row['name'], row['kind']
        if kind == 'layout':
            end = gaps = 0
            seen = set()
            for field in sorted(row['fields'], key=lambda f: f['offset']):
                gap = field['offset'] - end
                if gap < 0 or field['field'] in seen or field['bytes'] < 0:
                    raise ValueError('Duplicate or overlapping fields')
                seen.add(field['field'])
                fields.append({'type': name, **field, 'gap_before': gap})
                gaps += gap
                end = field['offset'] + field['bytes']
            tail = row['bytes'] - end
            if tail < 0:
                raise ValueError('Field exceeds struct')
            layouts.append({'type': name, 'bytes': row['bytes'], 'align': row['align'],
                            'tail': tail, 'padding': gaps + tail})
        elif kind == 'task':
            t = tasks.setdefault(name, Counter())
            t['instances'] += 1
            t['unfinished'] += int(not row['completed'])
            for key in ('polls', 'poll_ns', 'outside_poll_ns'):
                t[key] += row[key]
            t['max_poll_ns'] = max(t['max_poll_ns'], row['max_poll_ns'])
        elif kind == 'lock':
            lock = locks.setdefault(name, Counter())
            lock['calls'] += 1
            lock['held_ns'] += row['held_ns']
            lock['contended'] += int(row['contended'])
            wait = row['acquire_ns'] if row['contended'] else 0
            lock['wait_ns'] += wait
            lock['max_wait_ns'] = max(lock['max_wait_ns'], wait)
            lock['contended %'] = round(100 * lock['contended'] / lock['calls'], 2)
        else:
            raise ValueError(f'Unknown probe {kind}')
    if not (tasks or locks or layouts):
        raise ValueError('Empty capture')
    def ranked(rows, metric):
        return sorted((dict(name=k, **v) for k, v in rows.items()), key=lambda v: -v[metric])
    return {'Async tasks': ranked(tasks, 'poll_ns'), 'Mutex contention': ranked(locks, 'wait_ns'),
            'Struct layout': layouts, 'Fields in memory order': fields}


def stacks(text):
    # sample prints an inclusive tree per thread. Subtract children before ranking.
    stack, result = [], Counter()
    def pop():
        _, n, label = stack.pop()
        if n > 0 and stack:
            path = [r[2] for r in stack[1:]] + [label]
            joined = ' '.join(path).lower()
            category = 'unclassified'
            for key, pattern in [('lock', 'mutex_lock|ulock_wait|unfair_lock_lock|rwlock_'),
                                 ('sleep', 'nanosleep|sleep_for'),
                                 ('wait / I/O', 'wait|kevent|mach_msg|select|accept|poll\\b|read\\b')]:
                if re.search(pattern, joined):
                    category = key
                    break
            result[category, ' → '.join(path[-5:])] += n
    for line in text.partition('Call graph:')[2].split('Total number in stack')[0].splitlines():
        m = re.match(r'^([ |+!:]*)(\d+) (.+)', line)
        if not m:
            continue
        depth, n = len(m[1]), int(m[2])
        while stack and stack[-1][0] >= depth:
            pop()
        if stack:
            stack[-1][1] -= n
        stack.append([depth, n, m[3].split('  (in ')[0]])
    while stack:
        pop()
    if not result:
        raise ValueError('No sampled stacks')
    return result


def linux_sample(pid, seconds):
    # perf samples running threads. Do not infer blocked time from CPU samples.
    with tempfile.TemporaryDirectory() as tmp:
        data = Path(tmp) / 'perf.data'
        subprocess.run(['perf', 'record', '-q', '-F', '49', '-e', 'cpu-clock',
                        '--call-graph', 'fp', '-p', str(pid), '-o', data,
                        '--', 'sleep', str(seconds)], check=True, timeout=seconds + 60)
        result = subprocess.check_output(['perf', 'script', '-i', data, '-F', 'ip,sym,dso'],
                                         text=True, errors='replace', timeout=60)
        return linux_stacks(result)


def linux_stacks(text):
    counts = Counter()
    for block in re.split(r'\n\s*\n', text):
        frames = []
        for line in block.splitlines():
            match = re.match(r'\s*[0-9a-fA-F]+\s+(.+)', line)
            if match:
                frames.append(match[1].split('+0x')[0])
        if frames:
            counts['on CPU', ' → '.join(reversed(frames[:5]))] += 1
    if not counts:
        raise ValueError('No CPU samples from perf script')
    return counts


def sample(pid, seconds):
    if sys.platform.startswith('linux'):
        return linux_sample(pid, seconds)
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / 'sample'
        subprocess.run(['sample', str(pid), str(seconds), '10', '-file', path],
                       check=True, timeout=seconds + 60)
        return stacks(path.read_text(errors='replace'))


def snapshot(pid):
    return subprocess.check_output(['ps', '-p', str(pid), '-o', 'lstart='], text=True).strip()


def watch(args, stop=None, ready=None):
    if args.pid < 1 or args.seconds < 1 or args.interval < 0 or args.windows < 0 or args.keep < 1:
        raise ValueError('Invalid pid, sampling duration, interval or retention')
    identity = snapshot(args.pid)
    if not identity:
        raise ValueError('No target process')
    if ready:
        ready()
    history = deque(maxlen=args.keep)
    i = 0
    while not args.windows or i < args.windows:
        if stop and stop.exists():
            return 'stopped'
        if snapshot(args.pid) != identity:
            raise ValueError('Target changed')
        timestamp = time.time_ns()
        rows = sample(args.pid, args.seconds)
        total = sum(rows.values())
        groups = Counter()
        for (category, _), n in rows.items():
            groups[category] += n
        history.append(({'start_ns': timestamp, 'pid': args.pid, 'thread samples': total,
                         **{k+' %': round(n*100/total, 2) for k, n in groups.items()}},
                        rows.most_common(40)))
        publish(args.out, {'Profile windows · sample shares': [s for s, _ in history],
                           'Hot stacks per window': [
                               {'start_ns': s['start_ns'], 'class': k, 'samples': n, 'stack': p}
                               for s, top in reversed(history) for (k, p), n in top]})
        i += 1
        if not args.windows or i < args.windows:
            if stop is None:
                time.sleep(args.interval)
            else:
                deadline = time.monotonic() + args.interval
                while (remaining := deadline - time.monotonic()) > 0:
                    if stop.exists():
                        return 'stopped'
                    time.sleep(min(remaining, 0.2))
    return 'completed'


def command(args):
    cmd = args.command
    if cmd[:1] == ['--']:
        cmd = cmd[1:]
    if not cmd:
        raise ValueError('Supply -- PROGRAM [ARGS...]')
    return cmd


def bisect(args):
    cmd = command(args)
    if args.build is not None and (not isinstance(args.build, list) or not args.build
                                   or not all(isinstance(x, str) for x in args.build)):
        raise ValueError('Use a JSON argv array for --build')
    if args.runs < 1 or not math.isfinite(args.limit) or args.limit <= 0:
        raise ValueError('Expected positive runs and limit')
    def git(*argv):
        return subprocess.check_output(['git', *argv], text=True).strip()
    good, bad = [git('rev-parse', '--verify', '--end-of-options', rev+'^{commit}')
                 for rev in [args.good, args.bad]]
    commits = git('rev-list', '--first-parent', bad).splitlines()
    if good not in commits or good == bad:
        raise ValueError('good must be a first-parent ancestor of bad')
    revisions = commits[:commits.index(good)+1][::-1]
    results = []
    with tempfile.TemporaryDirectory() as tmp:
        clone = Path(tmp) / 'clone'
        subprocess.run(['git', 'clone', '-q', '--no-checkout', '--no-local', '--',
                        git('rev-parse', '--show-toplevel'), clone], check=True)
        def slow(i):
            rev = revisions[i]
            repo = Path(tmp) / rev
            subprocess.run(['git', 'worktree', 'add', '--detach', '-q', repo, rev],
                           cwd=clone, check=True)
            if args.build:
                subprocess.run(args.build, cwd=repo, check=True)
            durations = []
            for _ in range(args.runs + 1):
                start = time.perf_counter_ns()
                subprocess.run(cmd, check=True, cwd=repo, stdout=subprocess.DEVNULL)
                durations.append((time.perf_counter_ns() - start) / 1e6)
            ms = statistics.median(durations[1:])
            results.append({'commit': rev, 'median_ms': ms, 'slow': ms > args.limit,
                            'samples_ms': durations[1:]})
            return ms > args.limit
        lo, hi = 0, len(revisions)-1
        if slow(lo) or not slow(hi):
            raise ValueError('Endpoints do not bracket the specified limit')
        while hi-lo > 1:
            mid = (lo+hi)//2
            if slow(mid):
                hi = mid
            else:
                lo = mid
    return {'Regression': [{'first bad': revisions[hi], 'previous': revisions[lo],
                            'limit_ms': args.limit}], 'Measurements': results}


def offcpu(path):
    import xml.etree.ElementTree as ET
    refs, pending, state, stats, waits = {}, {}, {}, {}, {}

    def value(node):
        if 'ref' in node.attrib:
            return refs[node.get('ref')]
        v = node.get('fmt') if node.tag in ('thread', 'narrative') else node.text
        if 'id' in node.attrib:
            refs[node.get('id')] = v
        return v

    with Path(path).open("rb") as stream:
        for _, row in ET.iterparse(stream):
            if row.tag != 'row':
                continue
            if len(row) != 7 or row[0].tag != 'event-time':
                raise ValueError('Expected context-switch XML')
            timestamp, thread, event, note = (value(row[i]) for i in (0, 1, 2, 6))
            row.clear()
            if not thread or not timestamp:
                continue
            t = int(timestamp)
            if event == 'Wait':
                pending[thread] = note
                continue
            if thread in state:
                start, previous, reason = state[thread]
                ns = t - start
                if ns < 0:
                    raise ValueError('Unordered scheduler events')
                if previous in ('Blocked', 'Runnable', 'Interrupted'):
                    s = stats.setdefault(thread, Counter())
                    s[previous + '_ns'] += ns
                    if previous == 'Blocked':
                        s['blocks'] += 1
                        s['max_block_ns'] = max(s['max_block_ns'], ns)
                        if reason:
                            w = waits.setdefault(reason, Counter())
                            w['blocks'] += 1
                            w['blocked_ns'] += ns
            state[thread] = t, event, pending.pop(thread, None)
    if not stats:
        raise ValueError('No complete off-CPU intervals in context-switch table')
    return {'Off-CPU by thread': [dict(thread=k, **s) for k, s in stats.items()],
            'Event / lock hints': [dict(reason=k, **s) for k, s in sorted(
                waits.items(), key=lambda x: -x[1]['blocked_ns'])[:100]]}


def scheduler(path):
    if not path.is_dir():
        return offcpu(path)
    with tempfile.TemporaryDirectory() as tmp:
        xml = Path(tmp) / 'events.xml'
        with xml.open('wb') as out:
            subprocess.run(['xctrace', 'export', '--input', path, '--xpath',
                            '/trace-toc/run[1]/data/table[@schema="context-switch"]'],
                           check=True, stdout=out)
        return offcpu(xml)


def main():
    parser = argparse.ArgumentParser(prog='reonix advanced', description=__doc__)
    parser.add_argument('--out', type=Path, default=Path('target/reonix-report'))
    sub = parser.add_subparsers(dest='action', required=True)
    p = sub.add_parser('counters', help='Linux perf stat or saved semicolon export')
    p.add_argument('--input', type=Path)
    p.add_argument('command', nargs=argparse.REMAINDER)
    p = sub.add_parser('probes', help='Tokio, mutex and struct JSONL')
    p.add_argument('input', type=Path)
    p = sub.add_parser('offcpu', help='Analyze Xcode context-switch .trace or XML')
    p.add_argument('input', type=Path)
    p = sub.add_parser('watch', help='Rolling macOS thread stacks or Linux CPU profiles')
    p.add_argument('pid', type=int)
    p.add_argument('--seconds', type=int, default=1)
    p.add_argument('--interval', type=int, default=59)
    p.add_argument('--windows', type=int, default=1, help='0 for continuous collection')
    p.add_argument('--keep', type=int, default=60)
    p = sub.add_parser('bisect', help='Trusted first-parent wall-time regression search')
    p.add_argument('good')
    p.add_argument('bad')
    p.add_argument('--limit', type=float, required=True, help='milliseconds')
    p.add_argument('--runs', type=int, default=7)
    p.add_argument('--build', type=json.loads, help='JSON argv array')
    p.add_argument('command', nargs='+')
    args = parser.parse_args()
    if args.action == 'watch':
        return watch(args)
    if args.action == 'probes':
        with args.input.open() as f:
            report = probes(f)
    elif args.action == 'offcpu':
        report = scheduler(args.input)
    elif args.action == 'bisect':
        report = bisect(args)
    else:
        report = counters(args)
    publish(args.out, report)


if __name__ == '__main__':
    try:
        main()
    except KeyboardInterrupt:
        sys.exit(130)
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError) as e:
        sys.exit(f'Reonix: {e}')
