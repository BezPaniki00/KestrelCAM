"""Verify cumulative tool coverage, disabled operations and whole-area bounds."""
import argparse
from copy import deepcopy
import json
from pathlib import Path
import zipfile
import numpy as np

from check_bitmap import moves, run
from check_outline import make_project as make_outline, measure_residual

CASES = {
    'first': ('flat', [3, 6]),
    'last': ('flat', [6, 3]),
    'disabled': ('flat', [6]),
    'ramp20': ('incline', [3]),
    'cap20': ('dome', [3]),
    'roller20': ('cylinder', [3]),
}


def cases():
    for name, (surface, tools) in CASES.items():
        yield name, surface, tools


def project(directory, name, surface, tools):
    base = directory / (name + '-base')
    base.mkdir()
    make_outline(base, surface, 'Outline V-Carve', dict(enabled=True, max_slope_deg=70.))
    with zipfile.ZipFile(base / (surface+'.omp')) as src:
        job = json.loads(src.read('job.json'))
        job.update(document_id='coverage-'+name, name='Coverage · '+name)
        rough = deepcopy(job['operations'][0])
        rough.update(id='raised-'+name, name='T6 · lift 0.20', tool_id=6)
        rough['params']['surface_projection']['lift_margin_mm'] = .20
        finish = job['operations'][0]
        finish.update(name='T3 · lift 0.05')
        if surface == 'flat':
            job['tools'].append(dict(next(t for t in job['tools'] if t['id']==3), id=6, name='V90 rough'))
            finish['enabled'] = name != 'disabled'
            job['operations'] = [rough,finish] if tools[0] == 6 and len(tools)==2 else [finish,rough]
        else:
            finish['params']['surface_projection']['residual_warning_mm'] = .20
        with zipfile.ZipFile(directory / (name+'.omp'),'w',zipfile.ZIP_DEFLATED) as out:
            for part in src.namelist():
                out.writestr(part, json.dumps(job, ensure_ascii=False) if part=='job.json' else src.read(part))


def check(directory):
    for name, (surface, tools) in CASES.items():
        folder = directory / name
        report = json.loads((folder/'report.json').read_text(encoding='utf-8'))
        assert report['passed'] and report['replayed_progress'] == 1, report
        paths = json.loads((folder/'toolpaths.json').read_text(encoding='utf-8'))
        groups = [p for p in paths if 'projection_residual' in p]
        assert [p['tool_id'] for p in groups] == tools
        assert len(paths) == len(tools)*3
        sheet = (folder/'setup-sheet.html').read_text(encoding='utf-8')
        assert sheet.count('In program order before NC rounding') == len(tools)
        checks = [p['projection_residual'] for p in groups]
        print(name, checks)
        assert len(report['posts_checked']) == 7
        source = np.asarray([(int(p['move_type'] in ('lead_in','linear')), *p['position'], p['feed_rate'])
                             for path in paths for p in path['points']])
        for post in report['posts_checked']:
            nc = np.asarray(moves(folder / (post+'.nc')))
            assert nc.shape == source.shape and np.max(abs(nc-source)) < .000051, (name,post)
        cx,cy = (20.,20.) if surface == 'cylinder' else (5.,10.)
        for index, result in enumerate(checks):
            end = sum(len(p['points']) for p in paths[:3*(index+1)])
            residual = measure_residual(surface, nc[:end], cx, cy)
            if 3 in tools[:index+1]:
                assert result['status'] == 'covered', (name, result)
                upper = result['residual_upper_mm']
                assert upper <= result['threshold_mm']
                # STEP and STL differ slightly from the ideal analytic solids.
                error = dict(flat=.0002, incline=.0002, dome=.005, cylinder=.05)[surface]
                assert residual['residual_mm'] <= upper + error, (name, residual)
            else:
                assert result['status'] == 'witness' and result['residual_lower_mm'] > .1
                assert .199 < residual['residual_mm'] <= .211


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('directory',type=Path)
    parser.add_argument('--run',type=Path)
    args = parser.parse_args()
    if not __debug__:
        parser.error('checks require Python without -O')
    if args.run:
        run(args.run, args.directory, cases, project, export_stl=True)
    check(args.directory)
