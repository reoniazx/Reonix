"""Sample Python frames in the target process. Intervals depend on the GIL."""
import collections
import json
import os
import sys
import threading
import types

report, target, *args = sys.argv[1:]
sys.argv = [target, *args]
sys.path[0] = os.path.dirname(target)
with open(target, "rb") as source:
    code = compile(source.read(), target, "exec")
main = types.ModuleType("__main__")
main.__file__ = target
sys.modules["__main__"] = main
stacks = collections.Counter()
stop = threading.Event()

def record():
    me = threading.get_ident()
    while not stop.wait(0.002):
        for tid, frame in sys._current_frames().items():
            if tid == me:
                continue
            frames = []
            while frame is not None and len(frames) < 96:
                if frame.f_code.co_filename != "<string>":
                    frames.append(f"{frame.f_code.co_name}  {frame.f_code.co_filename}:{frame.f_lineno}")
                frame = frame.f_back
            if frames:
                stacks[tuple(reversed(frames))] += 1

monitor = threading.Thread(target=record, daemon=True)
monitor.start()
try:
    exec(code, main.__dict__)
finally:
    stop.set()
    monitor.join()
    with open(report, "w", encoding="utf-8") as out:
        json.dump(stacks.most_common(5000), out)
