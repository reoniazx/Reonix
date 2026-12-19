"""Run a saved Python program once and capture live traced blocks before shutdown."""
import json
import os
import sys
import tracemalloc
import types

report, target, *args = sys.argv[1:]
sys.argv = [target, *args]
sys.path[0] = os.path.dirname(target)
with open(target, "rb") as source:
    code = compile(source.read(), target, "exec")
main = types.ModuleType("__main__")
main.__file__ = target
sys.modules["__main__"] = main
tracemalloc.start(24)
try:
    exec(code, main.__dict__)
finally:
    live, peak = tracemalloc.get_traced_memory()
    snapshot = tracemalloc.take_snapshot()
    tracemalloc.stop()
    groups = snapshot.statistics("traceback")
    rows = []
    for group in groups[:5000]:
        stack = [f"{frame.filename}:{frame.lineno}" for frame in group.traceback
                 if frame.filename != "<string>"]
        rows.append([group.size, group.count, stack or ["Python runtime"]])
    with open(report, "w", encoding="utf-8") as out:
        json.dump([live, peak, len(groups), rows], out)
