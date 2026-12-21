"""Compare the same greyscale artwork in the native bitmap strategies."""
import argparse
import json
import math
import os
import re
from pathlib import Path
import subprocess
import zipfile

BASE = Path(__file__).resolve().parents[1]
# A dark square and a lighter square on white. Top row is positive Y.
ART = dict(width=24, height=24, pixels=[
    0 if 2 <= x < 10 and 3 <= y < 11 else
    96 if 14 <= x < 22 and 13 <= y < 21 else 255
    for y in range(24) for x in range(24)])


def cases():
    raster = dict(width_mm=6., origin_x=-3., origin_y=-3., reference_z=0.,
                  project_on_model=False, max_depth=0.4, step_down=0.2, threshold=100)
    photo = dict(width_mm=6., height_mm=6., origin=[-3., -3.], start_z=0.,
                 line_spacing_mm=0.5, sample_step_mm=0.25, line_angle_deg=0.,
                 min_depth_mm=0.05, max_depth_mm=0.4)
    sketch = dict(width_mm=6., origin=[-3., -3.], surface_z=0., edge_depth_mm=0.35,
                  hatch_depth_mm=0.2, hatch_spacing_mm=0.4)
    yield 'raster', 'Projected V-Carve', raster
    yield 'project', 'Projected V-Carve', dict(raster, origin_x=2., origin_y=7., project_on_model=True)
    yield 'photo', 'Photo V-Carve', photo
    yield 'sketch', 'Sketch Carve', sketch
    yield 'no_model', 'Projected V-Carve', dict(raster, project_on_model=True)
    yield 'outside', 'Photo V-Carve', dict(photo, origin=[4., -3.])
    yield 'below', 'Sketch Carve', dict(sketch, edge_depth_mm=1.5)
    yield 'overdepth', 'Photo V-Carve', dict(photo, max_depth_mm=3.1)
    yield 'white', 'Photo V-Carve', dict(photo, min_depth_mm=0., image=dict(ART, pixels=[255]*576))


def geometry_cases():
    raster = next(cases())[2]
    yield 'rotate', 'Projected V-Carve', dict(raster, origin_x=3., rotation_deg=90.)
    yield 'shrink', 'Projected V-Carve', dict(raster, width_mm=3., threshold=95, row_step=2)
    yield 'negative', 'Projected V-Carve', dict(raster, threshold=96, invert=True, row_step=3)
    project = dict(raster, origin_x=2., origin_y=7., project_on_model=True, sample_step_mm=0.25)
    yield 'ramp', 'Projected V-Carve', project
    yield 'slope', 'Projected V-Carve', dict(project, max_slope_deg=3.)
    yield 'gap', 'Projected V-Carve', project
    yield 'thin', 'Projected V-Carve', project


def slab(name):
    # Top goes from 4 to 5 mm. A 20 micron gap between two closed solids
    # lies between adjacent pixel centres, at X=3.21..3.23 mm.
    ranges = [(0., 3.21), (3.23, 10.)] if name == 'gap' else [(0., 10.)]
    triangles = [(0,2,1), (0,3,2), (4,5,6), (4,6,7), (0,1,5), (0,5,4),
                 (1,2,6), (1,6,5), (2,3,7), (2,7,6), (3,0,4), (3,4,7)]
    data = ['solid slab']
    for left, right in ranges:
        base = [(left,0), (right,0), (right,20), (left,20)]
        points = [(x,y,0.) for x,y in base] + [
            (x,y,0.2 if name == 'thin' else 4.+0.1*x) for x,y in base]
        for tri in triangles:
            data.extend(['facet normal 0 0 0', 'outer loop'])
            data.extend('vertex %f %f %f' % points[i] for i in tri)
            data.extend(['endloop', 'endfacet'])
    data.append('endsolid slab')
    return '\n'.join(data).encode('ascii')


def generate(directory, name, strategy, params):
    model = name in ('project', 'ramp', 'gap', 'slope', 'thin')
    demo = 'flat-bottom-vcarve' if model else 'rosette-vcarve'
    with zipfile.ZipFile(BASE / demo / 'demo.omp') as src:
        job = json.loads(src.read('job.json'))
        job.update(document_id="bitmap-" + name, name="Bitmap · " + name)
        job['vectors']['entities'] = []
        if not model:
            job['stock'].update(width=10., depth=10., height=1.)
        job['operations'][0].update(strategy=strategy, name=strategy + " · " + name,
                                    params={'image': ART, **params}, feed_rate=0., plunge_rate=0.)
        with zipfile.ZipFile(directory / (name + '.omp'), 'w', zipfile.ZIP_DEFLATED) as out:
            out.writestr('job.json', json.dumps(job, ensure_ascii=False))
            for part in src.namelist():
                if part != 'job.json':
                    out.writestr(part, slab(name) if part == 'flat_box.stl' and name != 'project' else src.read(part))


def run(exe, directory, suite, make_project=generate, *, export_stl=False, face_picks=None):
    directory.mkdir(parents=True)
    for name, strategy, params in suite():
        make_project(directory, name, strategy, params)
        output = directory / name
        home = output / 'AppData'
        home.mkdir(parents=True)
        env = {k: v for k, v in os.environ.items() if not k.startswith('OPENMILL_SMOKE_')}
        env['APPDATA'] = str(home.resolve())
        env['OPENMILL_SMOKE_EXPORT_STL' if export_stl else 'OPENMILL_SMOKE_PREVIEW_DEPTHS'] = '1'
        if face_picks and name in face_picks:
            env['OPENMILL_SMOKE_PROJECTION_FACE'] = json.dumps(face_picks[name])
        with (output / 'openmill.log').open('wb') as log:
            result = subprocess.run([exe.resolve(), '--smoke-test', directory / (name+'.omp'), output],
                                    env=env, stdout=log, stderr=subprocess.STDOUT, timeout=180)
        report = json.loads((output / 'report.json').read_text(encoding='utf-8'))
        print(name, report['passed'], report.get('error', ''), report.get('points', ''), flush=True)
        if report['passed']:
            result.check_returncode()


def moves(path):
    rows = []
    for line in path.read_text(encoding="utf-8").splitlines():
        block = re.match(r"(?:N\d+ )?G0?([01]) X([-\d.]+) Y([-\d.]+) Z([-\d.]+)", line)
        if block:
            assert not any(float(x) for x in re.findall(r" [AC]([-\d.]+)", line))
            feed = re.search(r" F([-\d.]+)", line)
            rows.append((*map(float, block.groups()), float(feed[1]) if feed else 0.))
    return rows


def check_raster(paths, p, name):
    """Direct distance search, independent of the two-pass CAM transform."""
    import numpy as np
    bits = np.array(ART["pixels"]).reshape(24, 24) <= p["threshold"]
    if p.get("invert"):
        bits = ~bits
    white = np.argwhere(~np.pad(bits, 1)) - 1
    pitch = p["width_mm"]/24
    theta = math.radians(p.get("rotation_deg", 0))
    c, s = math.cos(theta), math.sin(theta)
    runs = []
    for row in range(0, 24, p.get("row_step", 1)):
        cols = np.flatnonzero(bits[row])
        for run in np.split(cols, np.where(np.diff(cols) > 1)[0]+1):
            if not len(run):
                continue
            distances = [np.linalg.norm(white - [row, col], axis=1).min() for col in run]
            depth = np.minimum((np.array(distances)-math.sqrt(0.5))*pitch, p["max_depth"])
            for step in range(1, math.ceil(depth.max()/p["step_down"])+1):
                runs.append((row, run, np.minimum(depth, step*p["step_down"])))
    assert len(paths) == len(runs)
    for path, (row, cols, ref) in zip(paths, runs):
        xyz = np.asarray([point["position"] for point in path["points"]])
        x, y, z = xyz[1:-1].T
        dx, dy = x-p["origin_x"], y-p["origin_y"]
        u, v = (dx*c+dy*s)/pitch-0.5, 23.5-(-dx*s+dy*c)/pitch
        assert np.allclose(v, row) and abs(u.min()-cols.min()) < 1e-6 and abs(u.max()-cols.max()) < 1e-6
        assert np.all(np.diff(u) * (-1 if row//p.get("row_step", 1) % 2 else 1) >= -1e-7)
        surface = 4+0.1*x if name == "ramp" else (5. if p["project_on_model"] else 0.)
        assert np.max(abs(surface-z-np.interp(u, cols, ref))) < 1e-6
        assert (xyz[[0, -1], 2] == (10 if p["project_on_model"] else 5)).all()
        if p["project_on_model"] and len(x) > 1:
            assert np.linalg.norm(np.diff(xyz[1:-1], axis=0), axis=1).max() <= 0.250001


def check(directory, suite):
    import numpy as np
    errors = dict(no_model="Projekcja 3D wymaga modelu", outside="wykracza poza płytę",
                  below="poniżej dna materiału", overdepth="limit głębokości frezu", white="Brak rowków")
    errors.update(slope="w X4,375 Y12,125 przekracza limit 3°",
                  gap="od X3,23 Y12,125 do X3,21 Y12,125", thin="poniżej dna modelu Z0")
    for name, strategy, params in suite():
        folder = directory / name
        report = json.loads((folder / "report.json").read_text(encoding="utf-8"))
        if name in errors:
            assert not report["passed"] and errors[name] in report["error"], report
            assert not list(folder.glob("*.nc"))
            continue
        assert report["passed"] and report["replayed_progress"] == report["requested_progress"] == 1, report
        assert set(report["posts_checked"]) == {
            "LinuxCNC", "GRBL", "FluidNC", "Fanuc", "Mach3", "Mach4", "Centroid"}
        paths = json.loads((folder / "toolpaths.json").read_text(encoding="utf-8"))
        points = [p for path in paths for p in path["points"]]
        source = np.array([(int(p["move_type"] in ("lead_in", "linear")), *p["position"], p["feed_rate"])
                           for p in points])
        assert len(source) == report["points"]
        z0 = 5 if params.get("project_on_model") else 0
        for post in report["posts_checked"]:
            nc = np.array(moves(folder / (post + ".nc")))
            assert nc.shape == source.shape and np.max(abs(nc-source)) < 0.000051, (name, post)
        rapid = source[:, 0] == 0
        assert source[rapid, 3].min() > z0
        x, y, z = source[~rapid, 1:4].T
        depth = (4 + 0.1*x if name == "ramp" else z0) - z
        assert depth.min() > 0 and depth.max() <= 0.400001
        if name == "photo":
            # At integral half-millimetre scan lines the two square centres
            # and the white background have independent reference depths.
            for px, py, grey in [(-1.5, 1.5, 0), (1.5, -1.5, 96), (0, 0, 255)]:
                match = (abs(x-px) < 1e-8) & (abs(y-py) < 1e-8)
                assert match.any() and np.allclose(depth[match], 0.05+0.35*(1-grey/255))
        elif name == "sketch":
            assert set(np.round(depth, 5)) == {0.35, 0.2}
        else:
            check_raster(paths, params, name)
        meta = json.loads((folder / "depths.json").read_text())
        w, h = meta["size"]
        heights = np.fromfile(folder / "depths.f32", dtype="<f4").reshape(h, w)
        assert np.isfinite(heights).all() and heights.min() >= 0
        # GPU reads down from the top of the rectangular blank.
        assert 0 <= z0-z.min()-float(heights.max())+1e-6 < 0.015
        print(f"{name} · {len(source)} moves · cut {depth.max():.6f} mm · GPU from stock top {heights.max():.6f} mm")


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('directory', type=Path)
    parser.add_argument('--run', type=Path)
    parser.add_argument('--geometry', action='store_true')
    args = parser.parse_args()
    if not __debug__:
        parser.error("checks require Python without -O")
    suite = geometry_cases if args.geometry else cases
    if args.run:
        run(args.run, args.directory, suite)
    check(args.directory, suite)

