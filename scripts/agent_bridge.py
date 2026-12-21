"""Private adapter between the JSON tools and the embedded advanced engine."""
import argparse
import fcntl
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time
import types


def collector(engine, folder, options):
    def state(status, **extra):
        tmp = folder / 'state.tmp'
        tmp.write_text(json.dumps(dict(status=status, pid=options['pid'], **extra)))
        tmp.replace(folder / 'state.json')

    def ready():
        # Never leave an unclaimed, unbounded sampler if its caller was cancelled.
        state('running')
        for _ in range(200):
            if (folder / 'accepted').exists():
                return
            time.sleep(0.05)
        raise RuntimeError('Profiling startup was not acknowledged')

    with (folder / 'collector.lock').open('w') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        try:
            args = argparse.Namespace(out=folder, **options)
            state(engine.watch(args, folder / 'stop', ready))
        except Exception as error:
            state('failed', error=str(error)[-1000:])


def session(folder, tool, args):
    data = json.loads((folder / 'state.json').read_text())
    if data['status'] == 'running':
        with (folder / 'collector.lock').open() as lock:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                if tool == 'stop_profiling':
                    (folder / 'stop').touch()
                if (folder / 'stop').exists():
                    data['status'] = 'stopping'
            else:
                data = json.loads((folder / 'state.json').read_text())
                if data['status'] == 'running':
                    data['status'] = 'interrupted'
    report = folder / 'report.json'
    capture = json.loads(report.read_text()) if report.exists() else {}
    windows = capture.get('Profile windows · sample shares', [])
    stamps = [str(row['start_ns']) for row in windows]
    data.update(session_id=folder.name, directory=str(folder), windows=stamps)
    if tool == 'read_profiling_window':
        if not stamps:
            raise ValueError('No completed windows yet. Check profiling_status.')
        stamp = args.get('start_ns', stamps[-1])
        if stamp not in stamps:
            raise ValueError('Window unavailable. Check retained timestamps in profiling_status.')
        data['window'] = dict(windows[stamps.index(stamp)], start_ns=stamp)
        data['stacks'] = [dict(row, start_ns=stamp) for row in capture['Hot stacks per window']
                          if str(row['start_ns']) == stamp]
    return data


def dispatch(engine, source, tool, root, args):
    if 'session_id' in args:
        key = args['session_id']
        if not re.fullmatch(r'session-[a-zA-Z0-9_-]+', key) or (root / key).is_symlink():
            raise ValueError('Invalid session_id')
        return session(root / key, tool, args)
    root.mkdir(mode=0o700, exist_ok=True)
    if tool == 'start_profiling':
        folder = Path(tempfile.mkdtemp(prefix='session-', dir=root))
        options = dict(seconds=1, interval=59, windows=1, keep=60)
        options.update(args)
        # An independent interpreter owns the lock across CLI and MCP lifetimes.
        with (folder / 'collector.log').open('w') as log:
            child = subprocess.Popen([sys.executable, '-I', '-c', 'import sys; exec(sys.argv[1])', BRIDGE, source,
                                      'collect', str(folder), json.dumps(options)],
                                     start_new_session=True, stdin=subprocess.DEVNULL,
                                     stdout=subprocess.DEVNULL, stderr=log)
        for _ in range(200):
            if (folder / 'state.json').exists():
                return session(folder, tool, args)
            if child.poll() is not None:
                break
            time.sleep(0.025)
        (folder / 'stop').touch()
        raise RuntimeError(f'Collector failed to start. See {folder}/collector.log')
    if tool == 'hardware_counters':
        report = engine.counters(argparse.Namespace(
            input=Path(args['input']) if 'input' in args else None,
            command=args.get('command', [])))
    elif tool == 'performance_bisect':
        os.chdir(args.pop('directory', '.'))
        args['limit'] = args.pop('limit_ms')
        args.setdefault('runs', 7)
        args.setdefault('build', None)
        report = engine.bisect(argparse.Namespace(**args))
    elif tool == 'offcpu_analysis':
        report = engine.scheduler(Path(args['input']))
    else:
        sections = {'tokio_profile': ['Async tasks'], 'lock_contention': ['Mutex contention'],
                    'struct_layout': ['Struct layout', 'Fields in memory order']}[tool]
        with open(args['input']) as stream:
            full = engine.probes(stream)
        report = {key: full[key] for key in sections}
        if not report[sections[0]]:
            raise ValueError(f'No {sections[0]} events in input')
    folder = Path(tempfile.mkdtemp(prefix='report-', dir=root))
    engine.publish(folder, report)
    return dict(directory=str(folder), report=str(folder / 'report.json'),
                dashboard=str(folder / 'index.html'),
                counts={k: len(v) for k, v in report.items()},
                sections={k: v[:50] for k, v in report.items()})


if __name__ == '__main__':
    BRIDGE, source, tool, root, *paths = sys.argv[1:]
    engine = types.ModuleType('advanced')
    exec(source, engine.__dict__)
    if tool == 'collect':
        collector(engine, Path(root), json.loads(paths[0]))
    else:
        request, result = map(Path, paths)
        try:
            output = dispatch(engine, source, tool, Path(root), json.loads(request.read_text()))
            result.write_text(json.dumps(output, allow_nan=False))
        except Exception as error:
            result.write_text(str(error))
            sys.exit(1)
