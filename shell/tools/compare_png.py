#!/usr/bin/env python3
"""Compare PNG bytes with cmp, then decoded channels (Pillow) on mismatch."""
import pathlib
import subprocess
import sys
from PIL import Image, ImageChops

reference, actual = map(pathlib.Path, sys.argv[1:3])
limit = int(sys.argv[3]) if len(sys.argv) > 3 else 0
maximum = mismatches = count = 0
for path in sorted(reference.rglob('*.png')):
    other = actual / path.relative_to(reference)
    count += 1
    if subprocess.run(['cmp', '-s', str(path), str(other)]).returncode == 0:
        continue
    a, b = Image.open(path).convert('RGBA'), Image.open(other).convert('RGBA')
    if a.size != b.size:
        raise SystemExit(f'Size mismatch: {other}')
    diff = max(channel[1] for channel in ImageChops.difference(a, b).getextrema())
    maximum = max(maximum, diff)
    mismatches += 1
    if diff > limit:
        print(f'{path.relative_to(reference)}: max diff {diff}')
print(f'{count} PNGs; {mismatches} cmp mismatches; max channel diff {maximum}; tolerance {limit}')
sys.exit(maximum > limit)
