"""Independent check of the metric two-tool demo, using actual NC and GPU data."""
import argparse
import json
from pathlib import Path
import re

import numpy as np


def read_moves(path):
    tool = None
    moves = []
    changes = []
    for line in path.read_text(encoding="utf-8").splitlines():
        # GRBL puts the manual tool number in the stop comment.
        change = re.search(r"\bT(8|3)\b", line)
        if change and re.search(r"\bM0?(?:0|6)\b", line):
            tool = int(change[1])
            changes.append(tool)
        block = re.match(r"(?:N\d+ )?G0?([01]) X([-\d.]+) Y([-\d.]+) Z([-\d.]+)", line)
        if block:
            assert tool and not any(float(x) for x in re.findall(r" [AC]([-\d.]+)", line))
            moves.append((tool, int(block[1]), *map(float, block.groups()[1:])))
    assert changes == [8, 3], (path, changes)
    return moves


def check_sweeps(moves):
    """Minimum clearance to all walls over whole moves, including changing Z."""
    data = np.asarray(moves)
    cutting = data[1:, 1] == 1
    a, b = data[:-1][cutting, 2:], data[1:][cutting, 2:]
    flat = data[1:][cutting, 0] == 8
    assert (data[:, 4] >= 4.5).all()
    assert (data[data[:, 1] == 0, 4] == 10).all()
    # Vertical entries from clearance have the same XY as the cutting tip.
    entry = a[:, 2] > 5
    assert (a[entry, :2] == b[entry, :2]).all()
    a[entry] = b[entry]
    # At full depth the flat mill must also respect the 0.5 mm bevel.
    r0 = np.where(flat, 0.75 + 0.5, 5 - a[:, 2])
    r1 = np.where(flat, 0.75 + 0.5, 5 - b[:, 2])
    for p, r in [(a, r0), (b, r1)]:
        wall = np.minimum.reduce([p[:, 0]-1, 9-p[:, 0], p[:, 1]-1, 19-p[:, 1]])
        assert np.min(wall - r) >= -0.00015
    # Distance to a convex rectangle minus a linearly varying radius is
    # convex in travel time. Minimise per move independently of the CAM code.
    def gap(t):
        x = a[:, 0] + (b[:, 0] - a[:, 0]) * t
        y = a[:, 1] + (b[:, 1] - a[:, 1]) * t
        dx = np.maximum(0, abs(x-5) - 1)
        dy = np.maximum(0, abs(y-10) - 2)
        return np.hypot(dx, dy) - (r0 + (r1-r0)*t)

    lo, hi = np.zeros(len(a)), np.ones(len(a))
    for _ in range(60):
        left, right = (2*lo + hi)/3, (lo + 2*hi)/3
        mask = gap(left) <= gap(right)
        lo, hi = np.where(mask, lo, left), np.where(mask, right, hi)
    island = gap((lo+hi)/2).min()
    print(f"Minimum island clearance incl. required bevel for T8: {island:.6f} mm")
    assert island >= -0.00015
    return [(x[:2], y[:2], f) for x, y, f in zip(a, b, flat) if x[2] == y[2] == 4.5]


def floor_mask(xs, ys, pad=0.):
    return ((xs >= 1.5-pad) & (xs <= 8.5+pad) & (ys >= 1.5-pad) & (ys <= 18.5+pad)
            & (np.hypot(np.maximum(abs(xs-5)-1, 0), np.maximum(abs(ys-10)-2, 0)) >= 0.5-pad))


def check_floor(segments):
    pitch = 0.005
    pad = pitch / np.sqrt(2)
    xs = 1.5 + (np.arange(1400) + 0.5)*pitch
    ys = 1.5 + (np.arange(3400) + 0.5)*pitch
    # Estimate only from full-depth moves. Earlier moves and V ramps can
    # remove more material, hence omitting them is conservative.
    flat_distance = np.full((len(ys), len(xs)), np.inf)
    v_distance = np.full_like(flat_distance, np.inf)
    for a, b, flat in segments:
        reach = 0.76 if flat else 0.03
        lower = np.minimum(a, b) - reach
        upper = np.maximum(a, b) + reach
        ix = slice(*xs.searchsorted([lower[0], upper[0]]))
        iy = slice(*ys.searchsorted([lower[1], upper[1]]))
        dx, dy = b - a
        x, y = xs[None, ix]-a[0], ys[iy, None]-a[1]
        t = np.clip((x*dx + y*dy) / max(dx*dx+dy*dy, 1e-20), 0, 1)
        d = np.hypot(x-dx*t, y-dy*t)
        view = (flat_distance if flat else v_distance)[iy, ix]
        np.minimum(view, d, out=view)

    mask = floor_mask(xs[None, :], ys[:, None])
    remaining = mask & (flat_distance > 0.75)
    # Sharp 90 degree V mill: millimetres of lateral distance equal
    # millimetres of residual height. Cover entire cells, including those
    # straddling the rounded corners of the protected island.
    possible = floor_mask(xs[None, :], ys[:, None], pad) & (flat_distance + pad > 0.75)
    upper = np.max(v_distance[possible]) + pad
    maximum = v_distance[remaining].max()
    print(f"Uncleared area after T8 ~{remaining.sum()*pitch**2:.5f} mm²")
    print(f"Residual from full-depth moves: grid max {maximum:.6f} mm, cell bound {upper:.6f} mm")
    assert upper <= 0.02


def check_gpu(directory):
    meta = json.loads((directory / "depths.json").read_text())
    w, h = meta["size"]
    assert meta["progress"] == 1 and meta["bounds_mm"] == [[0, 0, 0], [10, 20, 5]]
    depth = np.fromfile(directory / "depths.f32", dtype="<f4").reshape(h, w)
    xs = (np.arange(w)[None, :] + 0.5)*10/w
    ys = (np.arange(h)[:, None] + 0.5)*20/h
    floor = floor_mask(xs, ys)
    island = (abs(xs-5) < 1) & (abs(ys-10) < 2)
    outside = (xs < 1) | (xs > 9) | (ys < 1) | (ys > 19)
    assert np.isfinite(depth).all() and depth.min() >= 0 and depth.max() <= 0.50001
    assert depth[island | outside].max() < 0.00015
    residual = 0.5 - depth[floor]
    print(f"GPU floor samples {floor.sum()}, max residual {residual.max():.6f} mm")
    assert residual.max() <= 0.02


def check(directory, nc_only):
    report = json.loads((directory / "report.json").read_text(encoding="utf-8"))
    assert report["passed"] and len(report["posts_checked"]) == 7
    reference = read_moves(directory / "LinuxCNC.nc")
    assert len(reference) == report["points"]
    for post in report["posts_checked"]:
        assert read_moves(directory / (post + ".nc")) == reference, post
    print(f'{report["paths"]} paths, {len(reference)} points, {report["timing"]["total_minutes"]:.3f} min')
    check_floor(check_sweeps(reference))
    if not nc_only:
        check_gpu(directory)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("directory", type=Path)
    parser.add_argument("--nc-only", action="store_true")
    args = parser.parse_args()
    check(args.directory, args.nc_only)
