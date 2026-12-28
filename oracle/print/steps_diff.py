"""Counts, for results of `STEPS=1 run.sh`, the first field that differs: steps_diff.py <work directory>"""
import collections
import glob
import sys

count, examples, crashed = collections.Counter(), {}, 0
for path in sorted(glob.glob(sys.argv[1] + "/cpp.*")):
    seed = path.rsplit(".", 1)[1]
    with open(path) as cpp, open(f"{sys.argv[1]}/rust.{seed}") as rust:
        for number, (a, b) in enumerate(zip(cpp, rust), 1):
            if a == b:
                count["same"] += 1
                continue
            a, b = a.split("\t"), b.split("\t")
            at = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)) - 1)
            field = a[at].split(" ")[0] + (" error" if "error" in b[at] else "")
            count[field] += 1
            x, y = a[at].split(" "), b[at].split(" ")
            item = next((i for i, (p, q) in enumerate(zip(x, y)) if p != q), 0)
            examples.setdefault(field, []).append(f"{seed}:{number} field {at} item {item}: {' '.join(x[item:item+3])[:80]} | {' '.join(y[item:item+3])[:80]}")
for field, n in count.most_common():
    print(n, field, *examples.get(field, [])[:3], sep="\n   ")
