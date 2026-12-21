"""Independent column integration for the specific saddle and drill in demo.omp."""
from math import hypot, isclose
from pathlib import Path
import json
import struct
import sys
import zipfile


def top_planes():
    with zipfile.ZipFile(Path(__file__).with_name("demo.omp")) as bundle:
        data = bundle.read("target.stl")
    count, = struct.unpack_from("<I", data, 80)
    assert count == 2432
    # The first 32 x 32 pairs of triangles are the top surface. The two
    # diagonals alternate to avoid bias in the integrated saddle volume.
    planes = []
    for face in range(2048):
        _, _, _, x, y, z, bx, by, bz, cx, cy, cz, _ = struct.unpack_from(
            "<12fH", data, 84 + 50 * face)
        det = (bx-x)*(cy-y) - (by-y)*(cx-x)
        assert det > 0
        dx = ((bz-z)*(cy-y) - (cz-z)*(by-y)) / det
        dy = ((bx-x)*(cz-z) - (cx-x)*(bz-z)) / det
        planes.append((dx, dy, z - x*dx - y*dy, hypot(1, dx, dy)))
    return planes


def reference(n, tol):
    planes = top_planes()
    # Offset a face along its unit normal. At seams this is approximate.
    # This calculation uses the ideal drill cylinder and the actual STL,
    # independently of the simulation grid and interpolated distance field.
    a, b = 9.15, 9.05
    excess = missing = 0.0
    for i in range(n):
        x = (2 * (i + 0.5) / n - 1) * a
        u = 32 * (i + 0.5) / n
        ix = int(u)
        for j in range(n):
            y = (2 * (j + 0.5) / n - 1) * b
            v = 32 * (j + 0.5) / n
            iy = int(v)
            second = (u-ix + v-iy > 1) if (ix+iy) % 2 else (v-iy > u-ix)
            dx, dy, z0, slope = planes[2*(32*ix + iy) + int(second)]
            z = dx*x + dy*y + z0
            surface = -3.0 if x*x + y*y < 1.2**2 else 0.0
            excess += max(0.0, surface - z - tol*slope)
            if abs(x) < a-tol and abs(y) < b-tol:
                missing += max(0.0, z - surface - tol*slope)
    return [total*4*a*b/(n*n) for total in (excess, missing)]


def check(report):
    assert report["passed"] and report["requested_progress"] == report["replayed_progress"] == 1
    assert len(report["posts_checked"]) == 7 and not report["posts_rejected"]
    comparison = report["stock_comparison"]
    metrics = comparison["metrics"]
    assert comparison["progress"] == 1 and isclose(metrics["tolerance_mm"], 0.05, abs_tol=1e-7)
    # Choose the grid sizes such that both edge strips (0.05 mm) have
    # approximately an integer number of columns.
    coarse = reference(728, .05)
    fine = reference(1456, .05)
    for i, key in enumerate(("excess", "missing")):
        metric = metrics[key]
        low, high = metric["volume_bounds_mm3"]
        value = metric["volume_beyond_tolerance_mm3"]
        print(f"{key}  reference {coarse[i]:.4f} / {fine[i]:.4f}, OpenMill {value:.4f} mm³")
        assert abs(coarse[i] - fine[i]) < 0.1
        assert low <= fine[i] <= high and low <= value <= high
        assert abs(value - fine[i]) < fine[i] * 0.01
        assert metric["location_mm"] and metric["max_depth_mm"] > 0


if __name__ == "__main__":
    check(json.loads(Path(sys.argv[1]).read_text(encoding="utf-8")))
