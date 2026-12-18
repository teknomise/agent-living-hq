#!/usr/bin/env python3
"""AHQ-E02.1-R1 FIX-02: derive the STANDBY office artwork from the approved one.

The approved artwork `public/assets/office-floorplan-clean.png` has dynamic
claims baked into its pixels (seeded activity):
  * "DEVELOPMENT ROOM 1" and "WAITING AREA 1" occupancy digits,
  * the "MrE agent-hq #9ab1" session pill above the Development Room desks,
  * a desk name plate ("Cousa cos") on the lead desk.
Those are fabricated runtime facts. This script writes a derived image with only
those pixels corrected; the approved original is NOT modified and the three-floor
artwork, rooms and furniture are otherwise untouched. Re-runnable and deterministic.

Usage: python3 make-standby-floorplan.py <original.png> <output.png>
"""
import sys
from PIL import Image
import numpy as np

src, dst = sys.argv[1], sys.argv[2]
im = Image.open(src).convert("RGB")
a = np.array(im).astype(np.float64)


def lum(px):
    return 0.2126 * px[..., 0] + 0.7152 * px[..., 1] + 0.0722 * px[..., 2]


def paste_zero_glyph(src_box, dst_box):
    """Copy the '0' glyph of the Research Room label onto a target label, mapped
    onto the TARGET pill's own background colour (alpha from glyph luminance)."""
    sx0, sy0, sx1, sy1 = src_box
    dx0, dy0, dx1, dy1 = dst_box
    blk = a[sy0:sy1, sx0:sx1]
    edge = np.concatenate([blk[0], blk[-1], blk[:, 0], blk[:, -1]])
    bg_s = np.median(edge, axis=0)
    ls = lum(blk)
    lbg = lum(bg_s)
    lmax = ls.max()
    alpha = np.clip((ls - lbg) / max(lmax - lbg, 1.0), 0.0, 1.0)[..., None]
    tgt = a[dy0:dy1, dx0:dx1]
    tedge = np.concatenate([tgt[0], tgt[-1], tgt[:, 0], tgt[:, -1]])
    bg_t = np.median(tedge, axis=0)
    glyph = np.clip(blk * 1.0, 0, 255)
    a[dy0:dy1, dx0:dx1] = bg_t * (1 - alpha) + glyph * alpha


# 1) occupancy digits: Development "1" and Waiting "1" -> "0" (no active session).
#    Source glyph: Research Room "0" (x 107..117, y 203..214).
paste_zero_glyph((107, 203, 118, 214), (594, 203, 605, 214))  # Development Room
paste_zero_glyph((107, 203, 118, 214), (574, 362, 585, 373))  # Waiting Area

# 2) remove the "MrE agent-hq #9ab1" session pill: per-row horizontal
#    interpolation between plain wall columns left and right of the pill.
X0, X1, Y0, Y1 = 586, 713, 268, 293
for y in range(Y0, Y1):
    left = a[y, 581:585].mean(axis=0)
    right = a[y, 714:718].mean(axis=0)
    for x in range(X0, X1):
        t = (x - X0) / (X1 - X0 - 1)
        a[y, x] = left * (1 - t) + right * t

# 3) blank the desk name plate text (keep the plate itself).
plate = a[323:331, 634:666]
edge_cols = np.concatenate([a[323:331, 632:634].reshape(-1, 3), a[323:331, 666:668].reshape(-1, 3)])
plate_col = np.median(edge_cols, axis=0)
a[323:331, 634:666] = plate_col

# ---------------------------------------------------------------------------
# AHQ-E02.1-R1-FINAL-ARTWORK-CLOSURE (local retouching of the standby image only)
# ---------------------------------------------------------------------------
# 4) remove the human figures baked into the Development Room desk row. Furniture,
#    monitors, desks, chairs and the plant are preserved; only the people are
#    painted out using colours sampled from the surrounding wall / chair / desk.
#    Coordinates are image pixels (924x537), measured on the 12x gridded crops.


def row_ref(y, x0, x1):
    return a[y, x0:x1].mean(axis=0)


def fill_wall(x0, x1, y0, y1, left, rowmap=None):
    """Paint the wall behind a removed head: each row takes the colour of the plain
    wall column(s) `left` (a (xa, xb) pair) on that row; `rowmap` redirects a row
    whose reference would hit another object (e.g. a plant) to a clean row."""
    rowmap = rowmap or {}
    for y in range(y0, y1 + 1):
        ref = row_ref(rowmap.get(y, y), left[0], left[1])
        a[y, x0 : x1 + 1] = ref


def chair_copy(x0, x1, y0, y1, dy):
    """Rebuild the top of an empty chair back by copying the clean chair body that
    lies `dy` rows below (same columns), so texture and colour match exactly."""
    a[y0 : y1 + 1, x0 : x1 + 1] = a[y0 + dy : y1 + 1 + dy, x0 : x1 + 1].copy()


def diffuse(box, pred, passes=12):
    """Remove small remnants: pixels in `box` matching `pred` take the average of
    their non-matching 8-neighbours, repeated until nothing matches."""
    x0, y0, x1, y1 = box
    mask = np.zeros(a.shape[:2], dtype=bool)
    for y in range(y0, y1 + 1):
        for x in range(x0, x1 + 1):
            if pred(a[y, x]):
                mask[y, x] = True
    for _ in range(passes):
        if not mask.any():
            break
        todo = np.argwhere(mask)
        new = {}
        for y, x in todo:
            vals = [
                a[yy, xx]
                for yy in range(y - 1, y + 2)
                for xx in range(x - 1, x + 2)
                if (yy, xx) != (y, x) and not mask[yy, xx]
            ]
            if vals:
                new[(y, x)] = np.mean(vals, axis=0)
        for (y, x), v in new.items():
            a[y, x] = v
            mask[y, x] = False


def reddish(p):
    return p[0] > p[1] + 22 and p[0] > 80


def yellowish(p):
    return p[0] > 90 and p[1] > 90 and p[2] < p[1] - 15


def pale(p):
    return lum(p) > 150


def teal(p):
    return p[1] > p[0] + 22 and p[1] > 70


# seated worker 1 (olive jacket): wall behind the head, chair back, sleeve remnants.
# Worker 1's own left edge is vignetted, so the clean wall between monitor 1 and
# worker 2 is used as the colour reference.
fill_wall(504, 519, 296, 312, left=(543, 546))
chair_copy(504, 519, 313, 319, 14)
# sleeve remnants beside the chair: take the dark navy column x=519 across x 520-522
for yy in range(313, 318):
    a[yy, 520:523] = a[yy, 519]
# seated worker 2 (red scarf)
fill_wall(550, 563, 296, 312, left=(546, 548))
chair_copy(549, 566, 313, 322, 13)
diffuse((566, 314, 570, 322), lambda p: p[0] - p[1] >= 9 and lum(p) < 160)
# seated worker 3 (headphones); the plant at x 590-595 is kept (rows redirected)
fill_wall(594, 607, 296, 311, left=(592, 593), rowmap={310: 309, 311: 309})
chair_copy(594, 608, 312, 316, 12)
# seated worker 4 (dark hair, right)
fill_wall(682, 698, 296, 312, left=(678, 680))
chair_copy(683, 699, 313, 318, 12)
diffuse((679, 310, 683, 319), lambda p: p[1] > p[0] + 20)
# standing lead behind the orange desk: head, sweater and papers (rows above desk top)
fill_wall(636, 659, 288, 309, left=(629, 630))
fill_wall(638, 659, 310, 317, left=(629, 630), rowmap={r: 309 for r in range(310, 318)})
# dark hair edge left over beside the lead's monitor frame
diffuse((658, 292, 664, 302), lambda p: lum(p) < 80 and p[0] >= p[1] - 1 and p[2] < p[0] + 12)

# 5) remove the permanent yellow "selected room" frame baked around the Waiting Area.
#    Selection is drawn dynamically by OfficeFloorplan (from the real selectedRoom state),
#    so the bitmap must not carry any highlight. The frame is a ~3 px gold core with
#    glow on both sides. Each side band is rebuilt by copying the nearest clean pixel
#    line from the side it borders (no blending across the band, so no smear):
#      left   x 485..499 (core 489-490)   right  x 729..742 (core 738-739)
#      top    y 347..359 (core 352-354)   bottom y 511..521 (core 515-516)
def copy_cols(x0, x1, y0, y1, src):
    for x in range(x0, x1 + 1):
        a[y0:y1+1, x] = a[y0:y1+1, src]


def copy_rows(x0, x1, y0, y1, src):
    for y in range(y0, y1 + 1):
        a[y, x0:x1+1] = a[src, x0:x1+1]


# vertical sides (full height, corners included)
copy_cols(485, 488, 347, 521, 483)    # left outside glow  <- dark steel
copy_cols(489, 499, 347, 521, 500)    # left core + inside glow <- wall edge
copy_cols(729, 737, 347, 521, 728)    # right inside glow  <- wall edge
copy_cols(738, 742, 347, 521, 744)    # right core + outside glow <- pillar
# top: slab above (row 346), wall beige below
wall_beige = a[361:364, 610:720].reshape(-1, 3).mean(axis=0)
copy_rows(485, 742, 347, 351, 346)
for y in range(352, 360):
    a[y, 489:735] = wall_beige
copy_cols(735, 742, 352, 359, 744)   # top-right corner: pillar
# bottom: floor above (row 510), dark floor slab below (row 522)
copy_rows(485, 742, 511, 515, 510)
copy_rows(485, 742, 516, 521, 522)

Image.fromarray(np.clip(a, 0, 255).astype(np.uint8)).save(dst)
print("wrote", dst)
