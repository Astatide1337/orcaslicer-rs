"""Compare Cereal bytes and solved coordinates with the linked C++ replay."""
import random
import subprocess
import sys

ref, rust, seed, count = sys.argv[1:]
rng = random.Random(int(seed))
cases = [f"{i%4} {rng.randint(-50,50)} {rng.randint(-50,50)} "
         f"{rng.randint(1,50)} {rng.randint(1,50)} {rng.randint(1,50)}\n"
         for i in range(int(count))]


def replay(executable):
    return subprocess.run([executable], input=''.join(cases), text=True,
                          capture_output=True, check=True).stdout.splitlines()


size = 0
for case, left, right in zip(cases, replay(ref), replay(rust), strict=True):
    expected, a, b, volume = left.split()
    actual, x, y = right.split()
    if expected != actual:
        offset = next(i for i, pair in enumerate(zip(expected, actual, strict=True))
                      if pair[0] != pair[1])
        raise ValueError((case, offset//2, expected[offset:offset+16], actual[offset:offset+16]))
    if (float(a), float(b)) != (float(x), float(y)):
        raise ValueError((case, a, b, x, y))
    size += len(actual)//2
print(f"seed {seed}: {count} recipes ({size} bytes), {2*len(cases)} exact coordinates")
