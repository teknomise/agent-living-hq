# usage: python3 -I webp.py <folder with *.jpg and times.json> <out.webp> [width]
import json
import sys
from pathlib import Path

from PIL import Image

src, out = Path(sys.argv[1]), sys.argv[2]
width = int(sys.argv[3]) if len(sys.argv) > 3 else 960
files = sorted(src.glob('*.jpg'))
times = json.loads((src / 'times.json').read_text())
frames = []
for f in files:
    im = Image.open(f).convert('RGB')
    frames.append(im.resize((width, round(im.height * width / im.width))))
durations = [max(20, b - a) for a, b in zip(times, times[1:])] + [1500]
frames[0].save(out, save_all=True, append_images=frames[1:], duration=durations, loop=0, quality=60, method=4)
print(len(frames), 'frames', round(sum(durations) / 1000, 1), 's', Path(out).stat().st_size // 1024, 'KB')
