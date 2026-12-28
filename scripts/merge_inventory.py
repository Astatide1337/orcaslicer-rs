#!/usr/bin/env python3
"""Merges the sides of a conflicted port/inventory.tsv row by row: git merge, then run this and git add."""
import subprocess

ORDER = ["todo", "partial", "ported", "done"]
PATH = "port/inventory.tsv"


def rows(stage):
    text = subprocess.run(["git", "show", f":{stage}:{PATH}"], capture_output=True, check=True, text=True).stdout
    return {line.split("\t", 1)[0]: line.split("\t") for line in text.splitlines()}


base, ours, theirs = rows(1), rows(2), rows(3)
with open(PATH, "w") as out:
    for path, mine in ours.items():
        other = theirs.get(path, mine)
        if mine == base.get(path):
            mine = other
        elif other != base.get(path) and other != mine:
            # Both changed it: keep the further state and every crate and script.
            state = max(mine[2], other[2], key=lambda s: ORDER.index(s) if s in ORDER else len(ORDER))
            joined = [",".join(dict.fromkeys(w for side in (mine, other) for w in side[i].replace(",", " ").split())) for i in (3, 4)]
            print("both changed", path, mine[2:], other[2:])
            mine = [path, mine[1], state, *joined]
        print("\t".join(mine), file=out)
