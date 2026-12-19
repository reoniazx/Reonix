"""Run from the repository root after cargo build --release -p reonix."""
import json
import os
from pathlib import Path
import statistics
import subprocess
import tempfile
import time

cli = Path("target/release/reonix").resolve()


def agent(tool, **payload):
    return json.loads(subprocess.check_output(
        [cli, "agent", tool, json.dumps(payload)], env=env
    ))


with tempfile.TemporaryDirectory() as temp:
    env = dict(os.environ, REONIX_LAB_PATH=str(Path(temp) / "lab"))
    source = Path("benchmarks/pairs.py").read_text()
    subprocess.run([cli, "analyze", "benchmarks", "--query", "pairs.py"], check=True)
    for n in (2000, 4000, 8000):
        repeats = n // 100
        expected = 100 * repeats * (repeats - 1) // 2
        recipe = dict(name=f"Pairs {n}", directory=temp, cargo=None,
                      command=["python3", "pairs.py", str(n)],
                      expected_stdout=f"{expected}\n", warmups=3, runs=15)
        runs = []
        for name in ("baseline", "counted"):
            driver = source.replace("print(baseline(data))", f"print({name}(data))")
            (Path(temp) / "pairs.py").write_text(driver)
            result = agent("run_lab", action="benchmark", recipe=recipe)
            runs.append(result["run_id"])
            case = result["cases"][0]
            print(n, name, case["elapsed_seconds"], case["counter_medians"]["max RSS (bytes)"])
        print(agent("compare_lab_runs", baseline=runs[0], current=runs[1]))

    times = []
    for i in range(18):
        start = time.perf_counter()
        output = subprocess.check_output([cli, "analyze", "crates", "--limit", "10"])
        if i >= 3:
            times.append(time.perf_counter() - start)
    print(output.decode().splitlines()[0], "median seconds", statistics.median(times))
