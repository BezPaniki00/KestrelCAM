"""E7.4. The cutter clears the adjacent boss. The shank or holder may not."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import zipfile

from check_bitmap import BASE

POSTS = {'LinuxCNC','GRBL','FluidNC','Fanuc','Mach3','Mach4','Centroid'}
CASES = {'clear': None, 'holder': 'holder segment 1', 'shank': 'shank', 'stock': 'shank'}


def boxes(with_boss):
    data = ['solid assembly']
    bounds = [(0.,10.,0.,20.,5.)]
    if with_boss:
        bounds.append((11.5,14.,8.,12.,20.))
    for x0,x1,y0,y1,z in bounds:
        points = [(x,y,h) for h in (0.,z) for x,y in ((x0,y0),(x1,y0),(x1,y1),(x0,y1))]
        for a,b,c,d in ((0,3,2,1),(4,5,6,7),(0,1,5,4),(1,2,6,5),(2,3,7,6),(3,0,4,7)):
            for tri in ((a,b,c),(a,c,d)):
                data.extend(['facet normal 0 0 0','outer loop'])
                data.extend('vertex %f %f %f' % points[i] for i in tri)
                data.extend(['endloop','endfacet'])
    data.append('endsolid assembly')
    return '\n'.join(data).encode('ascii')


def project(directory, name):
    with zipfile.ZipFile(BASE / 'bitmap-strategies/flat.omp') as src:
        job = json.loads(src.read('job.json'))
        job.update(document_id='assembly-' + name, name='Assembly · ' + name)
        op = job['operations'][0]
        op.update(name='Outline · ' + name)
        tool = next(t for t in job['tools'] if t['id'] == op['tool_id'])
        tool.update(overall_length=14.5 if name == 'holder' else 17.,
                    shank_diameter=10. if name == 'shank' else 6.,
                    holder=dict(name='Ø10', origin='holder_face_at_overall_length',
                                profile=[[0.,5.],[6.,5.],[10.,8.]]))
        if name == 'stock':
            job['stock'] = dict(type='BoundingBox', margin=[0.,0.,15.])
        with zipfile.ZipFile(directory / (name+'.omp'),'w',zipfile.ZIP_DEFLATED) as out:
            for part in src.namelist():
                data = src.read(part)
                if part == 'job.json':
                    data = json.dumps(job, ensure_ascii=False)
                if part == 'flat_box.stl':
                    data = boxes(name != 'stock')
                out.writestr(part,data)


def run(directory,exe):
    directory.mkdir(parents=True)
    for name in CASES:
        project(directory,name)
        folder = directory / name
        home = folder / 'AppData'
        home.mkdir(parents=True)
        env = {k:v for k,v in os.environ.items() if not k.startswith('OPENMILL_SMOKE_')}
        env.update(APPDATA=str(home.resolve()),OPENMILL_SMOKE_PROJECTION_FACE='[5, 11, 5]')
        if name == 'stock':
            env['OPENMILL_SMOKE_STOCK_COLLISION'] = '1'
        elif name == 'clear':
            env['OPENMILL_SMOKE_EXPORT_STL'] = '1'
        else:
            env['OPENMILL_SMOKE_TARGET_COLLISION'] = '1'
        with (folder/'openmill.log').open('wb') as log:
            result = subprocess.run([exe.resolve(), '--smoke-test', directory / (name+'.omp'),folder],
                                    env=env,stdout=log,stderr=subprocess.STDOUT,timeout=180)
        report = json.loads((folder/'report.json').read_text(encoding='utf-8'))
        print(name,report['passed'],report.get('error',''),flush=True)
        if report['passed']:
            result.check_returncode()


def check(directory):
    for name,expected in CASES.items():
        folder = directory / name
        report = json.loads((folder/'report.json').read_text(encoding='utf-8'))
        assert report['passed'] and report['paths'] == 3, report
        if expected is None:
            assert report['replayed_progress'] == 1 and set(report['posts_checked']) == POSTS
            assert {p.stem for p in folder.glob('*.nc')} == POSTS
            assert set(report['stock_audits']) == POSTS
            assert all(a['blocks'] == report['points'] for a in report['stock_audits'].values())
            assert all(not a['unavailable'] and not a['uncertain_blocks'] for a in report['stock_audits'].values())
            continue
        assert set(report['posts_rejected']) == POSTS and not list(folder.glob('*.nc'))
        hits = json.loads((folder/'assembly-contacts.json').read_text(encoding='utf-8'))
        assert set(hits) == POSTS
        for hit in hits.values():
            assert hit['component'] == expected and hit['tool'] == 3, (name,hit)
            assert hit['point'] is not None and hit['block'] and len(hit['location_mm']) == 3
            if name != 'stock':
                x,y,z = hit['location_mm']
                assert 11.499 <= x <= 14.001 and 7.999 <= y <= 12.001 and 0 <= z <= 20.001
                assert hit['path'] == 1 and hit['point'] == 1 and not hit['rapid']
            else:
                x,y,z = hit['location_mm']
                assert 0 <= x <= 10 and 0 <= y <= 20 and 5 < z <= 20
                assert hit['path'] == 0 and hit['point'] == 2 and not hit['rapid']
        print(name, hits['LinuxCNC'])


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('directory',type=Path)
    parser.add_argument('--run',type=Path)
    args = parser.parse_args()
    if not __debug__:
        parser.error('checks require Python without -O')
    if args.run:
        run(args.directory,args.run)
    check(args.directory)
