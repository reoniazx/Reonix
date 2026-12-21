"""Keep the generated inputs alive so Python heap profiling can inspect them."""
from pairs import baseline


def workload():
    values = [i % 1000 for i in range(5000)]
    return values, baseline(values)


data, answer = workload()
print(answer)
