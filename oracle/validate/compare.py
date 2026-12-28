"""compare.py INPUT CPP RUST: line by line. The original lists parts that are too tall in the order of their places in
memory. Copies that differ in more than their place are apart in memory, so the lists of these may differ in order."""

import json
import sys

lines = [open(name).read().splitlines() for name in sys.argv[1:]]
assert len({len(l) for l in lines}) == 1, [len(l) for l in lines]
reordered = 0
for n, (q, a, b) in enumerate(zip(*lines), 1):
    if a == b:
        continue
    apart = any(len(copy) > 3 for o in json.loads(q)["objects"] for copy in o[4])
    x, y = json.loads(a), json.loads(b)
    if not apart or x[:3] != y[:3] or sorted(x[3]) != sorted(y[3]):
        sys.exit(f"line {n} differs:\n{q}\n{a[:900]}\n{b[:900]}")
    reordered += 1
print(f"{len(lines[0])} identical, {reordered} of them but for the order of parts that are too tall")
