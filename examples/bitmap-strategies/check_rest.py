"""Verify optional projected V90 + V75 finishing in the native GUI and NC."""
import argparse
from copy import deepcopy
import json
from pathlib import Path
import re
import zipfile

import numpy as np
from check_bitmap import moves, run
from check_outline import check_cam_overlay, make_project as make_outline, measure_residual

CASES = dict(incline='incline', flat='flat', dome='dome', cylinder='cylinder',
             blunt='incline', missing='incline', coarse='incline', low='incline', prior='flat')
REJECT = dict(blunt='drugi frez V', missing='drugi frez V',
              coarse='Po wykończeniu zostaje', low='Po wykończeniu zostaje')


def cases():
    for name, surface in CASES.items():
        yield name, surface, None


def project(directory, name, surface, unused):
    base = directory / (name+'-base')
    base.mkdir()
    make_outline(base, surface, 'Outline V-Carve', dict(enabled=True, max_slope_deg=70.))
    with zipfile.ZipFile(base/(surface+'.omp')) as src:
        job = json.loads(src.read('job.json'))
        job.update(document_id='rest-'+name, name='V90 + V75 · '+name)
        bit = deepcopy(next(t for t in job['tools'] if t['id']==3))
        bit.update(id=6, name='V75 rest')
        bit['shape'].update(taper_angle=75., tip_diameter=.1 if name=='blunt' else 0.)
        if name != 'missing':
            job['tools'].append(bit)
        op = job['operations'][0]
        if name == 'prior':
            previous = deepcopy(op)
            previous.update(id='first', name='Initial cut')
            job['operations'].insert(0,previous)
        sp = op['params']['surface_projection']
        if name == 'prior':
            sp['lift_margin_mm'] = .20
        sp['residual_warning_mm'] = .02 if name=='low' else .1
        sp['finish'] = dict(tool_id=6,stepover_mm=.65 if name=='coarse' else .06,
                            step_down_mm=1.,feed_rate=290.,plunge_rate=85.,
                            spindle_speed=9500.,coolant='mist')
        op['name'] = 'Outline V90 + V75'
        with zipfile.ZipFile(directory / (name+'.omp'),'w',zipfile.ZIP_DEFLATED) as out:
            for part in src.namelist():
                out.writestr(part, json.dumps(job, ensure_ascii=False) if part=='job.json' else src.read(part))


def check(directory):
    for name, surface in CASES.items():
        folder = directory / name
        report = json.loads((folder/'report.json').read_text(encoding='utf-8'))
        if name in REJECT:
            assert not report['passed'] and REJECT[name] in report['error'], (name,report)
            assert not list(folder.glob('*.nc'))
            print(name, report['error'])
            continue
        assert report['passed'] and report['replayed_progress'] == 1, (name,report)
        paths = json.loads((folder/'toolpaths.json').read_text(encoding='utf-8'))
        checks = [p['projection_residual'] for p in paths if 'projection_residual' in p]
        assert len(checks) == (2 if name=='prior' else 1)
        assert all(c['status']=='covered' and c['residual_upper_mm'] <= .1 for c in checks)
        assert len(report['posts_checked']) == 7
        cutting = name not in ('flat','prior')
        check_cam_overlay(folder/'plan.ppm', finishing=cutting)
        assert sorted(set(p['tool_id'] for p in paths)) == ([3,6] if cutting else [3])
        tools = [p['tool_id'] for p in paths for _ in p['points']]
        assert tools == sorted(tools)
        for p in paths:
            if p['tool_id'] == 6:
                assert p['process'] == dict(spindle_speed=9500.,coolant='mist')
                assert p['machining_passes'] and p['points'][1]['feed_rate']==85.
                assert all(pt['feed_rate']==290. for pt in p['points'] if pt['move_type']=='linear')
        source = np.asarray([(int(p['move_type'] in ('lead_in','linear')), *p['position'], p['feed_rate'])
                             for path in paths for p in path['points']])
        unique = {}
        for post in report['posts_checked']:
            f = folder/(post+'.nc')
            nc = np.asarray(moves(f))
            assert nc.shape == source.shape and np.max(abs(nc-source)) < .000051, (name,post)
            active, order, posted = None, [], []
            for line in f.read_text(encoding='utf-8').splitlines():
                tool = re.search(r'\bT(\d+)\b',line)
                if tool and re.search(r'\bM0?(?:0|6)\b',line):
                    active = int(tool[1])
                    order.append(active)
                if re.match(r'(?:N\d+ )?G0?[01] X',line):
                    posted.append(active)
            assert posted == tools and order==([3,6] if cutting else [3]), (name,post,order)
            if cutting:
                assert 'S9500' in f.read_text(encoding='utf-8')
            unique[nc.tobytes()] = nc
        for nc in unique.values():
            cx,cy = (20.,20.) if surface=='cylinder' else (5.,10.)
            angles = [90 if t==3 else 75 for t in tools]
            result = measure_residual(surface,nc,cx,cy,angles,subdivisions=2 if cutting else 1)
            print(name,len(paths),len(nc),checks[-1],result)
            assert result['residual_mm'] + result['sampling_margin_mm'] < .1, (name,result)
            assert result['overcut_mm'] + result['sampling_margin_mm'] < .03, (name,result)
            if cutting:
                before = measure_residual(surface,nc[:tools.index(6)],cx,cy)
                assert before['residual_mm'] > .1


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
