"""Reproduce the compensated outline on a flat plate, ramp and cylinder."""
import argparse
import json
import math
from pathlib import Path
import zipfile

from check_bitmap import BASE, moves, run, slab


def cases():
    for name in ('flat', 'incline', 'gap', 'steep', 'cylinder'):
        yield name, 'Outline V-Carve', dict(enabled=True, max_slope_deg=3. if name == 'steep' else 70.)


PICKS = dict(flat=[5, 11, 5], incline=[5, 11, 4.5], cylinder=[21, 21, 39.97], dome=[4.9,10.2,5],
             gap=[2, 11, 4.2], steep=[5, 11, 4.5], wrong=[2, 11, 4.2], right=[6, 11, 4.6])


def selection_cases():
    yield from cases()
    for name in ('wrong', 'right', 'dome'):
        yield name, 'Outline V-Carve', dict(enabled=True, max_slope_deg=70.)


def dome():
    """Closed 10 × 20 mm slab with an R16 spherical cap and flat base."""
    data = ['solid dome']

    def facet(a, b, c):
        data.extend(['facet normal 0 0 0', 'outer loop'])
        data.extend('vertex %.8f %.8f %.8f' % p for p in (a, b, c))
        data.extend(['endloop', 'endfacet'])

    def top(x, y):
        return (x, y, math.sqrt(256 - (x-5)**2 - (y-10)**2) - 11)

    def base(p):
        return (p[0], p[1], 0.)

    for i in range(20):
        for j in range(40):
            x, y = i*.5, j*.5
            a, b, c, d = top(x, y), top(x+.5, y), top(x+.5, y+.5), top(x, y+.5)
            facet(a, b, c)
            facet(a, c, d)
            facet(base(a), base(c), base(b))
            facet(base(a), base(d), base(c))
            for edge, u, v in [(j == 0, a, b), (i == 19, b, c), (j == 39, c, d), (i == 0, d, a)]:
                if edge:
                    facet(base(u), base(v), v)
                    facet(base(u), v, u)
    data.append('endsolid dome')
    return '\n'.join(data).encode('ascii')


def make_project(directory, name, strategy, settings):
    cylinder = name == 'cylinder'
    with zipfile.ZipFile(BASE / 'flat-bottom-vcarve/demo.omp') as src:
        job = json.loads(src.read('job.json'))
        manifest = json.loads(src.read('manifest.json'))
        job.update(document_id="surface-" + name, name="Outline · " + name)
        job['stock'] = dict(type='ImportedModel')
        op = job['operations'][0]
        op.update(name=strategy + " · " + name, strategy=strategy)
        op['params'].update(reference_z=40. if cylinder else 5., sample_step_mm=0.5,
                            step_down=1., max_depth=1.1, tolerance=0.01,
                            flat_bottom=None, surface_projection=settings)
        entity = job['vectors']['entities'][0]
        x, y = (20., 20.) if cylinder else (5., 10.)
        if name in ('wrong', 'right'):
            x = 6.6
        corners = [[x-3, y-1], [x+3, y-1], [x+3, y+1], [x-3, y+1]]
        entity.update(name='6 × 2 mm', paths=[dict(start=corners[0], closed=True,
                      segments=[dict(kind='line', end=p) for p in corners[1:]])])
        if cylinder:
            manifest['model_file'] = job['model_path'] = 'curved_surface.step'
            model = (BASE / 'projected-vcarve/curved_surface.step').read_bytes()
        elif name == 'dome':
            model = dome()
        else:
            model = src.read('flat_box.stl') if name == 'flat' else slab('gap' if name in ('wrong', 'right') else name)
        with zipfile.ZipFile(directory / (name + '.omp'), 'w', zipfile.ZIP_DEFLATED) as out:
            out.writestr('job.json', json.dumps(job, ensure_ascii=False))
            out.writestr('manifest.json', json.dumps(manifest))
            out.writestr(manifest['model_file'], model)
            for part in src.namelist():
                if part.startswith('assets/'):
                    out.writestr(part, src.read(part))


def measure_residual(name, nc, cx, cy, angles=None, subdivisions=1):
    """Independent check of sharp conical sweeps on the analytical test stock."""
    import numpy as np
    # Distance to a rectangle edge is 1-Lipschitz. Surface slope stays below
    # 0.21 for the 6 x 2 mm test regions, including the R16 spherical cap.
    pitch = .01 / subdivisions
    x, y = np.meshgrid(np.linspace(cx-3, cx+3, 600*subdivisions+1),
                       np.linspace(cy-1, cy+1, 200*subdivisions+1))
    top = {'flat': lambda: np.full_like(x, 5.),
           'incline': lambda: 4 + .1*x,
           'right': lambda: 4 + .1*x,
           'cylinder': lambda: 20 + np.sqrt(400 - (x-20)**2),
           'dome': lambda: np.sqrt(256 - (x-5)**2 - (y-10)**2) - 11}[name]()
    target = top - np.minimum(3-abs(x-cx), 1-abs(y-cy))
    # Continuing the cone outside R3 cannot lower this stock.
    assert nc[:, 3].min() + 3 > top.max()
    remaining = top.copy()
    steepest = 1.
    for i, (prev, point) in enumerate(zip(nc, nc[1:]), 1):
        if not point[0]:
            assert point[3] > top.max() and (prev[3] > top.max() or np.array_equal(prev[1:3], point[1:3]))
            continue
        x0, y0, z0 = prev[1:4]
        dx, dy, dz = point[1:4] - prev[1:4]
        length = math.hypot(dx, dy)
        slope = 1. if angles is None else 1/math.tan(math.radians(angles[i])/2)
        assert slope >= 1.
        steepest = max(steepest, slope)
        if abs(dz) >= length*slope:
            # The height along this move is monotone.
            a, b, z = (prev if dz >= 0 else point)[1:4]
            bottom = z + slope*np.hypot(x-a, y-b)
        else:
            # Minimise z(s) + slope * sqrt((s-along)^2 + across^2).
            along = ((x-x0)*dx + (y-y0)*dy)/length
            across = abs((x-x0)*dy - (y-y0)*dx)/length
            s = np.clip(along - across * dz/math.sqrt((length*slope)**2 - dz**2), 0., length)
            bottom = z0 + dz*s/length + slope*np.hypot(along-s, across)
        np.minimum(remaining, bottom, out=remaining)
    delta = remaining - target
    # The steepest cone bounds the slope of the swept minimum. Include
    # the distance from an arbitrary point to its closest grid vertex.
    bound = (steepest + 1 + .21) * pitch/math.sqrt(2)
    iy, ix = np.unravel_index(np.argmax(delta), delta.shape)
    return dict(residual_mm=float(delta.max()), at=[float(x[iy,ix]), float(y[iy,ix])],
                overcut_mm=max(0., float(-delta.min())), sampling_margin_mm=bound)


def check_cam_overlay(path, *, finishing=None):
    """Look for continuous strokes in the viewport, away from UI and legend."""
    import numpy as np
    with path.open('rb') as f:
        assert f.readline().strip() == b'P6'
        width, height = map(int, f.readline().split())
        assert f.readline().strip() == b'255'
        image = np.fromfile(f, dtype=np.uint8).reshape(height, width, 3)
    r,g,b = image[int(height*.38):int(height*.80),int(width*.35):int(width*.66)].transpose(2,0,1)
    orange = (r > 240) & (g > 166) & (g < 197) & (b > 73) & (b < 112)
    thick = orange[1:,1:] & orange[:-1,1:] & orange[:-1,:-1] & orange[1:,:-1]
    assert thick.sum() > width * .02, (path, thick.sum())
    if finishing is not None:
        teal = (r < 85) & (g > 215) & (b > 188) & (b < 240)
        strokes = teal[1:,1:] & teal[:-1,1:] & teal[:-1,:-1] & teal[1:,:-1]
        assert bool(strokes.sum() > width * .02) == finishing, (path, strokes.sum())


def check(directory, select=False):
    import numpy as np
    for name, _, _ in (selection_cases() if select else cases()):
        folder = directory / name
        report = json.loads((folder / 'report.json').read_text(encoding='utf-8'))
        if select:
            with zipfile.ZipFile(folder / 'selected.omp') as f:
                face = json.loads(f.read('job.json'))['operations'][0]['params']['surface_projection']['face']
                assert face['seed'] >= 0 and face['join_deg'] == 10 and face['mesh_stamp']
        if name in ('gap', 'steep', 'wrong'):
            reason = 'wykracza poza wybraną powierzchnię' if select else 'Brak powierzchni modelu'
            if name == 'steep':
                reason = 'przekracza limit 3°'
            assert not report['passed'] and reason in report['error'], report
            assert not list(folder.glob('*.nc'))
            continue
        assert report['passed'] and report['replayed_progress'] == 1, report
        paths = json.loads((folder / 'toolpaths.json').read_text(encoding='utf-8'))
        assert len(paths) == 3
        check_cam_overlay(folder / 'plan.ppm')
        warnings = [p['projection_residual'] for p in paths if 'projection_residual' in p]
        assert len(warnings) == 1
        warning = warnings[0]
        sheet = (folder/'setup-sheet.html').read_text(encoding='utf-8')
        assert warning['threshold_mm'] == .1
        if name == 'flat':
            assert warning['status'] == 'covered' and 'whole design residual at most' in sheet, warning
            assert .0599 <= warning['residual_upper_mm'] <= .1
        else:
            assert warning['status'] == 'witness' and warning['residual_lower_mm'] > .1
            wx, wy = warning['xy']
            assert f'near X{wx:.4f} Y{wy:.4f}' in sheet
            assert any('zostaje co najmniej' in line for line in report['log'])
        assert report['operation_passes'][0]['machining_passes'] == len(paths)
        assert report['operation_passes'][0]['feed_runs'] == len(paths)
        for path in paths:
            assert path['machining_passes'] == [dict(moves=dict(start=2, end=len(path['points'])-1), number=0)]
        points = [p for path in paths for p in path['points']]
        source = np.asarray([(int(p['move_type'] in ('lead_in','linear')), *p['position'], p['feed_rate'])
                             for p in points])
        assert len(report['posts_checked']) == 7
        geometries = {}
        for post in report['posts_checked']:
            nc = np.asarray(moves(folder / (post + '.nc')))
            assert nc.shape == source.shape and np.max(abs(nc-source)) < 0.000051, (name, post)
            geometries[nc[:, :4].tobytes()] = nc
        x, y, z = source[source[:, 0] == 1, 1:4].T
        cx, cy = (20., 20.) if name == 'cylinder' else (5., 10.)
        if name == 'right':
            cx = 6.6
        for nc in geometries.values():
            residual = measure_residual(name, nc, cx, cy)
            print(name, residual)
            margin = residual['sampling_margin_mm']
            assert residual['overcut_mm'] + margin < .03, (name, residual)
            assert residual['residual_mm'] + margin < (.08 if name == 'flat' else .2), (name, residual)
            if name != 'flat':
                assert abs(wx-cx) < 3 and abs(wy-cy) < 1
                assert warning['residual_lower_mm'] <= residual['residual_mm'] + margin
            else:
                # Output XYZ is rounded to four places.
                assert warning['residual_upper_mm'] + .0002 >= residual['residual_mm']
            # Removing all cutting moves must expose the full 1 mm residual.
            if name == 'flat':
                assert measure_residual(name, nc[:1], cx, cy)['residual_mm'] >= .999
        surface = 5. if name == 'flat' else 4+0.1*x
        if name == 'cylinder':
            surface = 20 + np.sqrt(400 - (x-20)**2)
        if name == 'dome':
            surface = np.sqrt(256 - (x-5)**2 - (y-10)**2) - 11
        ideal = np.minimum(3-abs(x-cx), 1-abs(y-cy))
        depth = surface-z
        print(f'{name} · {len(source)} moves · maximum depth {depth.max():.6f} mm · excess {max(depth-ideal):.6f} mm')
        assert np.min(ideal) >= -1e-6 and np.max(depth-ideal) <= 0.03
        assert 0.75 < depth.max() <= 1.03
        assert source[source[:, 0] == 0, 3].min() >= (44.99 if name == 'cylinder' else 9.99)
        # Imported stock uses a full voxel volume. Check the actual binary
        # STL at the centre, where the bottom should lie within one voxel
        # of the central V-bit pass. Avoid heights on the opposite face.
        mesh = folder / 'stock.stl'
        with mesh.open('rb') as f:
            f.seek(80)
            n = int.from_bytes(f.read(4), 'little')
        assert n and mesh.stat().st_size == 84 + 50*n
        facets = np.memmap(mesh, mode='r', offset=84, dtype=[('normal','<3f4'), ('v','<9f4'), ('attr','<u2')])
        vx, vy, vz = facets['v'][:, :3].T
        top = dict(cylinder=40., incline=4.5, flat=5., right=4.66, dome=5.)[name]
        centre = (abs(vx-cx) < .12) & (abs(vy-cy) < .12) & (vz > top-2.)
        tip = z[(abs(x-cx) < 1e-6) & (abs(y-cy) < 1e-6)]
        assert centre.any() and tip.size and abs(vz[centre].min()-tip.min()) < .08
        print(f'{name} · STL centre Z {vz[centre].min():.6f} mm · tip Z {tip.min():.6f} mm')
        if name == 'cylinder':
            uncut = (abs(vy-10.) < .2) & (vx > 16) & (vx < 26) & (vz > 34)
            radius = np.hypot(vx[uncut]-20, vz[uncut]-20)
            assert radius.size and np.max(abs(radius-20)) < .1


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('directory', type=Path)
    parser.add_argument('--run', type=Path)
    parser.add_argument('--select', action='store_true')
    args = parser.parse_args()
    if not __debug__:
        parser.error('checks require Python without -O')
    if args.run:
        run(args.run, args.directory, selection_cases if args.select else cases, make_project,
            export_stl=True, face_picks=PICKS if args.select else None)
    check(args.directory, args.select)
