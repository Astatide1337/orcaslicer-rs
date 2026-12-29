"""Compare complete recipe lines against ColorDecomposeRecipe.cpp."""
from pathlib import Path
import random
import subprocess
import sys

seed, count, cpp, rust = sys.argv[1:]
rng = random.Random(int(seed))
resources = Path.home() / '.local/share/orcaslicer-rs/reference/resources'
rows = []
for _ in range(int(count)):
    mode = rng.choice(['material'] * 3 + ['CMYW', 'RYBW'])
    colors = [f'#{rng.randrange(1 << 24):06X}' for _ in range(rng.randint(0, 32))]
    if colors and rng.randrange(4) == 0:
        colors = [rng.choice(colors[:3]) for _ in colors]
    target = rng.choice(colors) if colors and rng.randrange(5) == 0 else f'#{rng.randrange(1 << 24):06X}'
    fields = [mode, target, rng.choice(['PLA', 'PETG', '-']), str(len(colors))]
    for color in colors:
        fields += [color, rng.choice(['PLA', 'PLA', 'PETG']), str(int(rng.randrange(8) == 0))]
    rows.append(' '.join(fields))
data = '\n'.join(rows) + '\n'
expected, actual = [
    subprocess.check_output([program, resources], input=data, text=True).splitlines()
    for program in [cpp, rust]
]
for row, want, got in zip(rows, expected, actual, strict=True):
    if want != got:
        sys.exit(f'{row}\nC++ {want}\nRust {got}')
print(f'{len(rows)} of {len(rows)} exact recipes matched (seed {seed})')
