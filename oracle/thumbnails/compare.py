"""Compare complete G-code blocks emitted for identical bottom-up RGBA pixels."""
import random
import subprocess
import sys

ref, rust = sys.argv[1:]
rng = random.Random(32619)
count = 0
for w, h in [(32, 32), (65, 33), (180, 180), (520, 270)]:
    for kind, data in [
        ('flat', b'\x00\x00\x00\x00' * (w*h)),
        ('noise', rng.randbytes(w*h*4)),
        ('stripes', b''.join(bytes((x*8 % 256, y*3 % 256, 150, 255 if x>5 else 0)) for y in range(h) for x in range(w)))
    ]:
        for fmt in ['PNG', 'QOI', 'JPG', 'BTT_TFT', 'COLPIC', 'COLPIC,COLPIC', 'BTT_TFT,PNG']:
            spec = ','.join(f'{w}x{h}/{f}' for f in fmt.split(','))
            a = subprocess.check_output([ref, str(w), str(h), spec], input=data)
            b = subprocess.check_output([rust, spec], input=data)
            if a != b:
                i = next((i for i,(x,y) in enumerate(zip(a,b)) if x!=y), min(len(a),len(b)))
                print(kind, spec, len(a), len(b), i, a[i:i+30], b[i:i+30])
            else:
                count += 1
print(count, 'complete blocks matched')
if count != 84:
    sys.exit(1)
