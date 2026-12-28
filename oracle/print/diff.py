"""Shows where two answers first differ: diff.py <requests> <reference> <port> [cases]"""
import collections
import sys

requests, a, b = (open(p, errors="replace").read().split("\n") for p in sys.argv[1:4])
limit = int(sys.argv[4]) if len(sys.argv) > 4 else 3
kinds, shown = collections.Counter(), 0
for n, (x, y) in enumerate(zip(a, b)):
    if x == y:
        continue
    for f, g in zip(x.split("\t"), y.split("\t")):
        if f != g:
            break
    p, q = f.split(" "), g.split(" ")
    words = [(i, u, v) for i, (u, v) in enumerate(zip(p + ["end"], q + ["end"])) if u != v]
    kinds[p[0], words[0][1].split("=")[0] if "=" in words[0][1] else ""] += 1
    if shown < limit:
        shown += 1
        print(f"case {n + 1}: {p[0]} word {words[0]}\n  C++  {f[:600]}\n  Rust {g[:600]}")
print(len(a), len(b), "answers,", sum(kinds.values()), "differ:", *kinds.most_common(12), sep="\n")
