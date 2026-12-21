"""Reproducible Outline V-Carve variants of the bundled two-tool block."""
import argparse
import json
import math
import os
from pathlib import Path
import re
import subprocess
import zipfile


def circle(radius):
    return {"start": [5 + radius, 10], "closed": True, "segments": [
        {"kind": "arc", "center": [5, 10], "radii": [radius, radius],
         "rotation": 0, "start": 0, "sweep": math.tau}
    ]}


def rectangle(width):
    a, b = 5-width/2, 5+width/2
    return {"start": [a, 4], "closed": True, "segments": [
        {"kind": "line", "end": p} for p in ([b, 4], [b, 16], [a, 16])
    ]}


def patterns():
    yield "letterO", dict(polygons=[
        [(1, 6), (3, 4), (7, 4), (9, 6), (9, 14), (7, 16), (3, 16), (1, 14)],
        [(3, 7), (4, 6), (6, 6), (7, 7), (7, 13), (6, 14), (4, 14), (3, 13)]])
    yield "letterA", dict(polygons=[
        [(1, 4), (4, 16), (6, 16), (9, 4), (7, 4), (6.25, 7), (3.75, 7), (3, 4)],
        [(4, 9), (6, 9), (5, 13)]])
    yield "letterR", dict(polygons=[
        [(1, 4), (1, 16), (7, 16), (9, 14), (9, 11), (7, 9), (6, 9),
         (9, 4), (6.5, 4), (3.5, 9), (3, 9), (3, 4)],
        [(3, 11), (6, 11), (7, 12), (7, 13), (6, 14), (3, 14)]])
    star = []
    for i in range(10):
        radius = 4 if i % 2 == 0 else 1.65
        star.append((5 + radius * math.sin(i*math.pi/5), 10 + radius * math.cos(i*math.pi/5)))
    yield "star", dict(polygons=[star])
    yield "wedge", dict(polygons=[[(2, 4), (8, 4), (5, 16)]])
    yield "nested", dict(polygons=[
        [(1+i, 4+i), (9-i, 4+i), (9-i, 16-i), (1+i, 16-i)] for i in range(4)])


def polygon_distance(polygons, x, y):
    """Signed distance to the input segments with independent even-odd filling."""
    import numpy as np
    inside = np.zeros((y.size, x.size), dtype=bool)
    squared = np.full(inside.shape, np.inf)
    for ring in polygons:
        for (a, b), (c, d) in zip(ring, ring[1:] + ring[:1]):
            dx, dy = c-a, d-b
            if dy:
                inside ^= ((b > y) != (d > y)) & (x < a + dx * (y-b) / dy)
            t = np.clip(((x-a)*dx + (y-b)*dy) / (dx*dx + dy*dy), 0, 1)
            np.minimum(squared, (x-a-t*dx)**2 + (y-b-t*dy)**2, out=squared)
    return np.where(inside, 1, -1) * np.sqrt(squared)


def partial_cases():
    fields = [[(1, 5), (4, 5), (4, 7.94), (6, 7.94), (6, 5), (9, 5), (9, 11),
               (6, 11), (6, 8.06), (4, 8.06), (4, 11), (1, 11)],
              [(2, 14), (8, 14), (8, 14.12), (2, 14.12)]]
    yield "strict", dict(polygons=fields, tip=0.4)
    yield "noFit", dict(polygons=fields[1:], tip=0.4, partial=True)
    yield "tooDeep", dict(polygons=fields, tip=0.4, partial=True, limit=1)
    yield "noFloor", dict(width=1.3, tip=0.4, partial=True, floor=0.5)
    yield "bridge", dict(polygons=fields, tip=0.4, partial=True)
    yield "bridge60", dict(polygons=fields, tip=0.2, partial=True, angle=60)
    yield "bridge120", dict(polygons=fields, tip=0.8, partial=True, angle=120)
    yield "clear", dict(polygons=fields, tip=0.4, partial=True, floor=0.5)
    yield "fits", dict(ring=True, tip=0.4, partial=True)


def cases():
    yield "limit", dict(limit=0.998)
    yield "diameter", dict(diameter=1.996)
    yield "flute", dict(flute=0.998)
    yield "shank", dict(limit=1.0, diameter=2.0, flute=1.0)
    yield "exact", dict(limit=1.0, diameter=2.0)
    yield "rounding", dict(limit=0.50096, floor=0.50096)
    yield "narrow", dict(width=0.12, tip=0.2)
    yield "corner", dict(tip=0.2)
    for angle, tip, depth in [(30, 0, 0.9), (60, 0.2, 0.6), (90, 0.4, 0.45), (120, 0.1, 0.25)]:
        yield f"slot{angle}", dict(angle=angle)
        yield f"ring{angle}", dict(angle=angle, tip=tip, ring=True)
        yield f"floor{angle}", dict(angle=angle, tip=tip, ring=True, floor=depth)


def generate(name, directory, angle=90, tip=0., limit=5., diameter=6., flute=10.,
             ring=False, width=2., floor=None, polygons=None, partial=False):
    with zipfile.ZipFile(Path(__file__).with_name("demo.omp")) as template:
        job = json.loads(template.read("job.json"))
        job.update(document_id="v-test-" + name, name=f"Outline V-Carve {angle}° · {name}")
        if name == "clear":
            job["name"] = "Dwa pola · częściowe dno T8 i T3"
        tool = job["tools"][0]
        tool["name"] = f"V{angle} tip {tip} mm"
        tool["shape"].update(tip_diameter=tip, taper_angle=angle, diameter=diameter, flute_length=flute)
        vectors = job["vectors"]
        vectors["tolerance_mm"] = 0.002
        obj = vectors["entities"][0]
        obj.update(name=name, source_image_id=None, source_trace=None,
                   paths=[circle(3.25), circle(1.25)] if ring else [rectangle(width)])
        if polygons:
            obj["paths"] = [{"start": points[0], "closed": True, "segments": [
                {"kind": "line", "end": p} for p in points[1:]]} for points in polygons]
        op = job["operations"][0]
        op["name"] = job["name"]
        params = op["params"]
        params.update(max_depth=limit, tolerance=0.005, step_down=0.4)
        if partial:
            params["allow_partial_outline"] = True
        if floor is None:
            params["flat_bottom"] = None
        else:
            params["flat_bottom"]["depth_mm"] = floor
            job["tools"][1]["shape"]["diameter"] = 0.6
            job["tools"][1]["shank_diameter"] = 0.6
            job["tools"][1]["name"] = "Clear 0.6 mm"
        with zipfile.ZipFile(directory / (name + ".omp"), "w", zipfile.ZIP_DEFLATED) as out:
            out.writestr("job.json", json.dumps(job, ensure_ascii=False))
            for member in template.namelist():
                if member != "job.json":
                    out.writestr(member, template.read(member))


def posted(path):
    # This fixture uses absolute metric coordinates on a vertical axis.
    tool, moves = None, []
    for line in path.read_text(encoding="utf-8").splitlines():
        change = re.search(r"\bT(8|3)\b", line)
        if change and re.search(r"\bM0?(?:0|6)\b", line):
            tool = int(change[1])
        block = re.match(r"(?:N\d+ )?G0?([01]) X([-\d.]+) Y([-\d.]+) Z([-\d.]+)", line)
        if block:
            assert tool and not any(float(x) for x in re.findall(r" [AC]([-\d.]+)", line))
            moves.append((tool, int(block[1]), *map(float, block.groups()[1:])))
    return moves


EXPECTED_ERRORS = {
    "strict": "narożniki",
    "noFit": "nie mieści się",
    "tooDeep": "limit operacji",
    "noFloor": "dna w zadanej tolerancji",
    "limit": "limit operacji",
    "diameter": "pełną średnicę",
    "flute": "Część skrawająca",
    "corner": "narożniki",
    "narrow": "nie mieści się",
    "shank": "shank vs. target triangle",
}


def check_partial_floor(folder, report, reference, actual, x, y, top, bottom):
    """Only for the two 3 x 6 fields, T8 Ø0.6 and V90 with a Ø0.4 tip."""
    import numpy as np
    from check_floor import read_moves
    html = (folder / "setup-sheet.html").read_text(encoding="utf-8")
    assert f"top {top:.6f} mm² and floor {bottom:.6f} mm²" in html
    for post in report["posts_checked"]:
        program = folder / (post + ".nc")
        # read_moves requires exactly one T8 phase followed by T3.
        assert read_moves(program) == reference
        assert f"TOP {top:.6f} FLOOR {bottom:.6f}" in program.read_text(encoding="utf-8")
    # A 0.5 mm bevel on each edge. At the narrow neck include the two
    # small circular extensions of the inset, independently of CAM offsets.
    dx, dy = abs(abs(x)-2.5), abs(y+2)
    nominal = (dx <= 1) & (dy <= 2.5)
    lip = ((abs(x) < 1.5) & (abs(x) > 1.) & (dy < 0.06)
           & (np.hypot(abs(x)-1, 0.06-dy) >= 0.5))
    # Tool centres lie inside a rectangle inset by 0.7008 mm, including
    # the radial guard. Tip radius 0.2 plus 0.016 of the height allowance.
    rounded = np.hypot(np.maximum(dx-0.7992, 0), np.maximum(dy-2.2992, 0)) <= 0.216
    reachable = (nominal & rounded) | lip
    omitted = nominal & ~rounded
    assert reachable.sum() and omitted.sum()
    residual = 0.5 - actual
    assert residual[reachable].max() <= 0.02 and residual[reachable].min() >= -1e-6
    assert residual[omitted].max() > 0.02
    for tool, motion, cx, cy, z in reference:
        if tool == 8 and motion == 1:
            # Keep the entire flat end mill clear of bevels. A 0.12 mm
            # opening introduces a small circular notch in the inner wall.
            inner = math.hypot(abs(cx-5)-1, max(0, 0.06-abs(cy-8)))
            assert min(cx-1, 9-cx, cy-5, 11-cy, inner) >= 0.8-0.00015
    print(f"GPU floor {reachable.sum()} samples, residual max {residual[reachable].max():.6f} mm, "
          f"excluded corners {omitted.sum()} samples")


def check_case(directory, name, params):
    import numpy as np
    folder = directory / name
    report = json.loads((folder / "report.json").read_text(encoding="utf-8"))
    if name in EXPECTED_ERRORS:
        assert not report["passed"] and EXPECTED_ERRORS[name] in report["error"], (name, report)
        assert not list(folder.glob("*.nc")) and "inf," not in report["error"]
        print(name, "rejected", report["error"])
        return
    assert report["passed"], report
    assert report["replayed_progress"] == report["requested_progress"] == 1
    assert set(report["posts_checked"]) == {
        "LinuxCNC", "GRBL", "FluidNC", "Fanuc", "Mach3", "Mach4", "Centroid"}
    assert not report["posts_rejected"]
    reference = posted(folder / "LinuxCNC.nc")
    assert len(reference) == report["points"]
    skipped = params.get("partial", False) and "polygons" in params
    assert any("Obróbka częściowa" in item for item in report["log"]) == skipped
    for post in report["posts_checked"]:
        program = folder / (post + ".nc")
        assert posted(program) == reference, (name, post)
        assert program.read_bytes().count(b"PARTIAL V-CARVE") == int(skipped)
    angle = params.get("angle", 90)
    slope = math.tan(math.radians(angle) / 2)
    tip = params.get("tip", 0) / 2
    target_depth = params.get("floor", (1-tip) / slope)
    limit = min(params.get("limit", 5.), params.get("flute", 10.),
                (params.get("diameter", 6.)/2-tip) / slope, params.get("floor", math.inf))
    paths = json.loads((folder / "toolpaths.json").read_text(encoding="utf-8"))
    assert len(paths) == report["paths"]
    areas = [p["partial_outline"] for p in paths if "partial_outline" in p]
    assert len(areas) == int(skipped)
    assert set(p["tool_id"] for p in paths) == ({3, 8} if "floor" in params else {3})
    cursor, last = 0, {}
    for path in paths:
        label, number = path["name"].rsplit(" pass ", 1)
        tool = path["tool_id"]
        steps = np.asarray([point["position"] for point in path["points"]])
        actual = np.asarray(reference[cursor:cursor+len(steps)])
        cursor += len(steps)
        assert (actual[:, 0] == tool).all()
        assert actual[0, 1] == actual[-1, 1] == 0 and (actual[1:-1, 1] == 1).all()
        error_xyz = actual[:, 2:] - steps
        assert np.max(abs(error_xyz[:, :2])) < 0.000051
        assert error_xyz[:, 2].min() >= -0.000051 and error_xyz[:, 2].max() <= 0.00010001
        assert (steps[[0, -1], 2] == 10).all()
        assert (steps[[0, -1], :2] == steps[[1, -2], :2]).all()
        if skipped:
            # Each independent pass must stay in one field. Crossings of
            # the neck are allowed only after retracting to Z10.
            assert actual[1:-1, 3].max() < 11
            assert actual[:, 2].max() < 4 or actual[:, 2].min() > 6
            assert (actual[[0, -1], 4] == 10).all()
        depths = 5 - steps[1:-1, 2]
        assert depths.max() <= limit + 1e-12
        prev, count = last.get(label, (np.zeros(len(depths)), 0))
        assert int(number) == count + 1
        delta = depths - prev
        assert delta.min() >= -1e-12 and delta.max() <= (0.4 if tool == 3 else 0.3) + 1e-12
        last[label] = depths, int(number)
    assert cursor == len(reference)
    nc_depth = 5 - min(p[4] for p in reference)
    assert nc_depth <= limit + 1e-10
    if "polygons" not in params:
        assert abs(nc_depth-target_depth) < 0.005
    meta = json.loads((folder / "depths.json").read_text())
    assert meta["progress"] == 1 and meta["bounds_mm"] == [[0, 0, 0], [10, 20, 5]]
    w, h = meta["size"]
    actual = np.fromfile(folder / "depths.f32", dtype="<f4").reshape(h, w)
    x = (np.arange(w)[None, :] + 0.5)*10/w - 5
    y = (np.arange(h)[:, None] + 0.5)*20/h - 10
    if "polygons" in params:
        distance = polygon_distance(params["polygons"], x+5, y+10)
        if skipped:
            target_depth = params.get("floor", (1.5-tip)/slope)
            assert abs(nc_depth-target_depth) < 0.005
            assert np.isfinite(actual).all() and actual.min() >= 0
            assert actual[distance < -0.005].max() == 0
            assert actual[y[:, 0] > 3].max() == 0
            assert actual[:, abs(x[0]) < 0.9].max() == 0
            assert actual.max() <= target_depth + 0.005
            for center in [-2.5, 2.5]:
                middle = (abs(x-center) < 0.04) & (abs(y+2) < 0.5)
                assert actual[middle].min() >= target_depth - (0.02 if "floor" in params else 0.005)
            # Two 3 x 6 fields with a 2 x 0.12 neck and a separate 6 x 0.12 slot.
            # Round-off at each entrance can only trim the estimate slightly.
            estimate = 0.96 + 2*(4-math.pi)*tip**2
            top, bottom = areas[0]["top_mm2"], areas[0]["floor_mm2"]
            assert abs(top - estimate) < 0.02
            if "floor" in params:
                assert 0.04 < bottom < 0.045
                check_partial_floor(folder, report, reference, actual, x, y, top, bottom)
            else:
                assert bottom == 0
            print(f"{name} NC {nc_depth:.6f} mm, omitted top {top:.6f} mm², floor {bottom:.6f} mm²")
            return
        # A sampled peak may miss the exact vertex by half a cell diagonal.
        target_depth = distance.max()/slope
        assert abs(nc_depth-target_depth) <= 0.005 + math.hypot(5/w, 10/h)/slope
    elif params.get("ring"):
        distance = 1 - abs(np.hypot(x, y) - 2.25)
    else:
        distance = np.minimum(1 - abs(x), 6 - abs(y))
    ideal = np.clip(distance/slope, 0, target_depth)
    error = actual - ideal
    print(f"{name} reference {target_depth:.6f}, NC {nc_depth:.6f}, "
          f"GPU errors {error.min():.6f} .. {error.max():.6f} mm")
    assert np.isfinite(actual).all() and actual.min() >= 0
    assert error.max() <= 0.005 and error.min() >= (-0.02 if "floor" in params else -0.005)
    assert actual[distance < -0.005].max() == 0


def run_case(executable, directory, name, params):
    folder = directory / name
    appdata = folder / "AppData"
    appdata.mkdir(parents=True)
    generate(name, directory, **params)
    env = {k: v for k, v in os.environ.items() if not k.startswith("OPENMILL_SMOKE_")}
    env["APPDATA"] = str(appdata.resolve())
    if name not in EXPECTED_ERRORS:
        env["OPENMILL_SMOKE_PREVIEW_DEPTHS"] = "1"
    # Rejected operations also produce a report. Validate its reason below.
    with (folder / "openmill.log").open("wb") as log:
        result = subprocess.run([executable.resolve(), "--smoke-test",
                                 directory / (name + ".omp"), folder],
                                env=env, stdout=log, stderr=subprocess.STDOUT, timeout=300)
    if not (folder / "report.json").is_file():
        raise RuntimeError(f"{name}: OpenMill exited {result.returncode}, see {log.name}")
    check_case(directory, name, params)
    if name not in EXPECTED_ERRORS:
        result.check_returncode()


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("directory", type=Path)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--patterns", action="store_true", help="use the six polygon references")
    group.add_argument("--partial", action="store_true", help="test partial and strict V-carving")
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--check", action="store_true")
    modes.add_argument("--run", type=Path, metavar="OPENMILL")
    args = parser.parse_args()
    if (args.check or args.run) and not __debug__:
        parser.error("checks require Python without -O")
    if not args.check:
        args.directory.mkdir(exist_ok=not args.run, parents=True)
    suite = partial_cases if args.partial else patterns if args.patterns else cases
    for case, settings in suite():
        if args.run:
            run_case(args.run, args.directory, case, settings)
        elif args.check:
            check_case(args.directory, case, settings)
        else:
            generate(case, args.directory, **settings)
