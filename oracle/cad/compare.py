"""Compare Cereal bytes and solved coordinates with the linked C++ replay."""
import random
import subprocess
import sys

ref, rust, seed, count = sys.argv[1:5]
rng = random.Random(int(seed))
cases = [f"{i%4} {rng.randint(-50,50)} {rng.randint(-50,50)} "
         f"{rng.randint(1,50)} {rng.randint(1,50)} {rng.randint(1,50)}\n"
         for i in range(int(count))]


for i in range(int(count)//4):
    cases.append(f"{4+i%2} {rng.randint(-50,50)} {rng.randint(-50,50)} "
                 f"{rng.randint(12,60)} {rng.randint(12,60)} {rng.randint(2,25)}\n")


def replay(executable):
    return subprocess.run([executable], input=''.join(cases), text=True,
                          capture_output=True, check=True).stdout.splitlines()


size = 0
errors = []
for case, left, right in zip(cases, replay(ref), replay(rust), strict=True):
    expected, a, b, volume = left.split()
    actual, x, y, solid = right.split()
    error = abs(float(volume)-float(solid))/float(volume)
    if not error < 1e-12:
        raise ValueError((case, volume, solid))
    errors.append(error)
    if expected != actual:
        offset = next(i for i, pair in enumerate(zip(expected, actual, strict=True))
                      if pair[0] != pair[1])
        raise ValueError((case, offset//2, expected[offset:offset+16], actual[offset:offset+16]))
    if (float(a), float(b)) != (float(x), float(y)):
        raise ValueError((case, a, b, x, y))
    size += len(actual)//2
print(f"seed {seed}: {len(cases)} recipes ({size} bytes), {2*len(cases)} exact coordinates")
print(f"OCCT volume: {errors.count(0.)} exact, worst relative error {max(errors)}")

if len(sys.argv) == 6:
    from pathlib import Path
    for version in (4, 5):
        path = Path(sys.argv[5]) / 'tests/data' / f'cad_recipe_v{version}.bin'
        normalized = subprocess.check_output([ref, path, '--normalize'])
        if not normalized or normalized != subprocess.check_output([rust, path]):
            raise ValueError(f'v{version} feature records differ after normalization')
        print(f'v{version}: {len(normalized)} normalized bytes identical')
