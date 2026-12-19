"""Count equal pairs of indices in a deterministic input."""
import sys


def baseline(values):
    pairs = 0
    for i, value in enumerate(values):
        for j in range(i):
            if values[j] == value:
                pairs += 1
    return pairs


def counted(values):
    seen = {}
    pairs = 0
    for value in values:
        previous = seen.get(value, 0)
        pairs += previous
        seen[value] = previous + 1
    return pairs


if __name__ == "__main__":
    n = int(sys.argv[1])
    data = [i % 100 for i in range(n)]
    print(baseline(data))
