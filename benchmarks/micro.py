"""Paired in-process measurement for deterministic Python functions."""
import json
import os
from time import perf_counter_ns


def measure(operation):
    def batch(count):
        start = perf_counter_ns()
        for _ in range(count):
            operation()
        return perf_counter_ns() - start

    count = 1
    while count < 2**28:
        elapsed = batch(count)
        if elapsed >= 2_000_000:
            break
        count = min(2**28, count * max(2, min(16, 3_000_000 // max(1, elapsed))))
    return batch(count), count


def pair(baseline, candidate):
    answer = baseline()
    if candidate() != answer:
        raise ValueError("A/B results differ")
    if os.environ.get("REONIX_ORDER") == "BA":
        b, a = measure(candidate), measure(baseline)
    else:
        a, b = measure(baseline), measure(candidate)
    if baseline() != answer or candidate() != answer:
        raise ValueError("A/B results changed")
    print(json.dumps([a, b]))
    print(repr(answer))


if __name__ == "__main__":
    import sys
    from pairs import baseline, counted

    data = [i % 100 for i in range(int(sys.argv[1]))]
    pair(lambda: baseline(data), lambda: counted(data))
