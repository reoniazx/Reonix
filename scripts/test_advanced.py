import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import advanced


class Diagnostics(unittest.TestCase):
    def test_counters(self):
        rows = advanced.hardware(['100;;cycles', '250;;instructions', '20;;cache-references',
                                  '2;;cache-misses', '40;;branches', '1;;branch-misses'])
        rates = rows['Rates'][0]
        self.assertEqual(rates['IPC'], 2.5)
        self.assertEqual(rates['Cache miss %'], 10)
        self.assertEqual(rates['Branch miss %'], 2.5)
        self.assertIsNone(advanced.hardware(['0;;cycles', '<not counted>;;instructions'])
                          ['Rates'][0]['IPC'])
        with self.assertRaises(ValueError):
            advanced.hardware(['1;;cycles', '2;;cycles'])

    def test_stacks(self):
        result = advanced.stacks('''Call graph:
    8 Thread_1
      8 main
      + 3 mutex_lock
      + 5 work
    4 Thread_2
      4 nanosleep
Total number in stack''')
        self.assertEqual(sum(result.values()), 12)
        self.assertEqual(result['lock', 'main → mutex_lock'], 3)
        self.assertEqual(result['sleep', 'nanosleep'], 4)

    def test_linux(self):
        result = advanced.linux_stacks('  1234 work+0x10 (test)\n  567 main+0x2 (test)\n\n  1234 work+0x10 (test)')
        self.assertEqual(result['on CPU', 'main → work'], 1)
        self.assertEqual(sum(result.values()), 2)

    def test_scheduler(self):
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / 'events.xml'
            path.write_text('<root>' + ''.join(
                f'<row><event-time>{n}</event-time><thread fmt="worker"/><sched-event>{e}</sched-event>'
                '<a/><b/><c/><narrative fmt="event"/></row>' for n, e in [
                    (0, 'Wait'), (1, 'Blocked'), (5, 'Runnable'), (8, 'Running'), (9, 'Blocked')
                ]) + '</root>')
            row = advanced.offcpu(path)['Off-CPU by thread'][0]
            self.assertEqual((row['Blocked_ns'], row['Runnable_ns']), (4, 3))

    def test_probes(self):
        task = dict(kind='task', name='<timer>', polls=2, poll_ns=200, max_poll_ns=130,
                    outside_poll_ns=400, completed=True)
        lock = dict(kind='lock', name='queue', contended=True, acquire_ns=12, held_ns=30)
        layout = dict(kind='layout', name='Test', align=4, bytes=8, fields=[
            dict(field='b', offset=4, bytes=1), dict(field='a', offset=0, bytes=2)])
        report = advanced.probes(map(json.dumps, [task, task, lock, dict(lock, contended=False), layout]))
        self.assertEqual(report['Struct layout'][0]['padding'], 5)
        self.assertEqual(report['Async tasks'][0]['polls'], 4)
        self.assertEqual(report['Mutex contention'][0]['contended %'], 50)
        with tempfile.TemporaryDirectory() as d:
            advanced.publish(Path(d), report)
            self.assertIn('&lt;timer&gt;', (Path(d) / 'index.html').read_text())

    def test_bisect(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            def git(*args):
                return subprocess.check_output(['git', *args], cwd=d, text=True).strip()
            git('init', '-q')
            git('config', 'user.name', 'test')
            git('config', 'user.email', 'test@example.invalid')
            commits = []
            for n in range(5):
                (root / 'run.py').write_text(f'import time; time.sleep({0.2 if n >= 3 else 0}) # {n}')
                git('add', 'run.py')
                git('-c', 'commit.gpgsign=false', 'commit', '-qm', str(n))
                commits.append(git('rev-parse', 'HEAD'))
            (root / 'run.py').write_text('dirty')
            subprocess.run([sys.executable, Path(advanced.__file__).resolve(), 'bisect',
                            '--limit', '150', '--runs', '1', '--build',
                            json.dumps([sys.executable, '-c', 'open("marker", "x").close()']),
                            commits[0], commits[-1], '--', sys.executable, 'run.py'], cwd=d, check=True)
            report = json.loads((root / 'target/reonix-report/report.json').read_text())
            self.assertEqual(report['Regression'][0]['first bad'], commits[3])
            self.assertEqual((root / 'run.py').read_text(), 'dirty')
            self.assertEqual(git('rev-parse', 'HEAD'), commits[-1])


if __name__ == '__main__':
    unittest.main()
