"""Turns what `film.rs` filmed into GIFs: draws the mouse on every frame and evens out the timing."""
import pathlib, subprocess, sys
import numpy as np
from PIL import Image, ImageDraw

FPS, W, H = 20, 1392, 720
src, out = pathlib.Path(sys.argv[1]), pathlib.Path(__file__).parent

def pointer(down):
    k, s = 4, 0.85 if down else 1.0
    im = Image.new("RGBA", (40 * k, 40 * k))
    shape = [(0, 0), (0, 25), (6, 19.5), (10, 28.5), (14.5, 26.5), (10.5, 18), (18.5, 18)]
    pts = [((x * s + 3) * k, (y * s + 3) * k) for x, y in shape]
    d = ImageDraw.Draw(im)
    d.polygon(pts, fill="white")
    d.line(pts + pts[:2], fill="#10131c", width=2 * k, joint="curve")
    return im.resize((40, 40), Image.LANCZOS)

pointers = [pointer(False), pointer(True)]
for log in sorted(src.glob("*.log")):
    rows = [l.split() for l in log.read_text().splitlines()]
    frames = np.memmap(log.with_suffix(".raw"), dtype=np.uint8, mode="r").reshape(-1, H, W, 4)
    times = [int(r[0]) for r in rows]
    to = out / f"{log.stem}.gif"
    ff = subprocess.Popen(["ffmpeg", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{W}x{H}", "-r", str(FPS), "-i", "-", "-filter_complex",
        "scale=1000:-1:flags=lanczos,split[a][b];[a]palettegen=stats_mode=full[p];[b][p]paletteuse=dither=none:diff_mode=rectangle", str(to)], stdin=subprocess.PIPE)
    i = 0
    for t in range(0, times[-1], 1000 // FPS):
        while i + 1 < len(times) and times[i + 1] <= t:
            i += 1
        im = Image.fromarray(np.asarray(frames[i][..., :3]))
        p = pointers[int(rows[i][3])]
        im.paste(p, (int(float(rows[i][1])) - 3, int(float(rows[i][2])) - 3), p)
        ff.stdin.write(im.tobytes())
    ff.stdin.close()
    ff.wait()
    print(to.name, f"{times[-1] / 1000:.1f} s, {len(times) / times[-1] * 1000:.0f} frames a second filmed, {to.stat().st_size // 1024} KB")
