# usage: python3 mp4.py <folder with *.jpg and times.json> <out.mp4> <ffmpeg binary>
# H.264, yuv420p, constant 15 frames a second: plays in browsers and ordinary players.
import json
import subprocess
import sys
from pathlib import Path

src, out, ffmpeg = Path(sys.argv[1]), sys.argv[2], sys.argv[3]
files = sorted(src.glob('*.jpg'))
times = json.loads((src / 'times.json').read_text())
durations = [max(0.02, (b - a) / 1000) for a, b in zip(times, times[1:])] + [1.5]
lines = []
for f, d in zip(files, durations):
    lines += [f"file '{f.resolve()}'", f'duration {d:.3f}']
lines.append(f"file '{files[-1].resolve()}'")
(src / 'list.txt').write_text('\n'.join(lines) + '\n')
subprocess.run(
    [ffmpeg, '-y', '-loglevel', 'error', '-f', 'concat', '-safe', '0', '-i', str(src / 'list.txt'),
     '-vf', 'fps=15,scale=960:-2', '-c:v', 'libx264', '-preset', 'slow', '-crf', '26',
     '-pix_fmt', 'yuv420p', '-movflags', '+faststart', out],
    check=True,
)
print(len(files), 'frames', round(sum(durations), 1), 's', Path(out).stat().st_size // 1024, 'KB')
