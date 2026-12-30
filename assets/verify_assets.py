#!/usr/bin/env python3
"""Verify emitted Monsti runtime bytes, dimensions, animation and alpha."""
import argparse
import hashlib
import json
from pathlib import Path

from PIL import Image, ImageSequence
from build_assets import MOODS, HEALTH, ACTIONS, SIZE, ICON_SIZE, drag_sources, DRAG_DIRECTIONS


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--native',action='store_true',help='Also decode each clip through native GdkPixbuf')
    p.add_argument('--root',type=Path,default=Path(__file__).resolve().parent)
    args=p.parse_args()
    root=args.root
    manifest=json.loads((root/'manifest.json').read_text())
    assert manifest['schema']==1 and manifest['sprite_size']==SIZE and manifest['icon_size']==ICON_SIZE
    expected={f'moods/stage-{n}/{state}.gif' for n in range(1,6) for state in MOODS}
    expected|={f'health/stage-{n}/{state}.gif' for n in range(1,6) for state in HEALTH}
    expected|={f'growth/growth-{n}-to-{n+1}/step-{step}.png' for n in range(1,5) for step in range(3)}
    expected|={f'growth/growth-{n}-to-{n+1}/step-3.gif' for n in range(1,5)}
    assert all(manifest['assets'][f'growth/growth-{n}-to-{n+1}/step-{step}.png']['playback']=='still' for n in range(1,5) for step in range(3))
    assert all(manifest['assets'][f'growth/growth-{n}-to-{n+1}/step-3.gif']['playback']=='reaction' for n in range(1,5))
    expected|={f'growth/growth-{n}-to-{n+1}/transition.gif' for n in range(1,5)}
    expected|={f'actions/{action}.png' for action in ACTIONS}|{'game-over.png'}
    expected|={f'{subdir}/{direction}.gif' for source,subdir in drag_sources() for direction in DRAG_DIRECTIONS}
    for source,subdir in drag_sources():
        for direction in DRAG_DIRECTIONS:
            entry=manifest['assets'][f'{subdir}/{direction}.gif']
            assert entry['derived_from']==source and entry['source_sha256']==manifest['assets'][source]['sha256']
    assert expected==set(manifest['assets'])
    actual={str(f.relative_to(root)) for f in root.rglob('*') if f.suffix in ('.gif','.png','.webp')}
    assert actual==expected,('unexpected assets',sorted(actual^expected))
    if args.native:
        import gi
        gi.require_version('GdkPixbuf','2.0')
        from gi.repository import GdkPixbuf
    frames=0
    for name in sorted(expected):
        path=root/name; m=manifest['assets'][name]; data=path.read_bytes()
        assert not path.is_symlink() and len(data)==m['bytes'] and hashlib.sha256(data).hexdigest()==m['sha256'],name
        assert all(ord(c)<128 for c in name),name
        with Image.open(path) as im:
            assert im.size==(m['width'],m['height']) and im.n_frames==m['frames'],name
            duration=0
            for frame in ImageSequence.Iterator(im):
                frame.load();duration+=int(frame.info.get('duration',0));frames+=1
                assert frame.convert('RGBA').getchannel('A').getextrema()==(0,255),name
            assert duration==m['duration_ms'],name
            if path.suffix=='.gif':assert im.n_frames>=2 and abs(duration-m['source_duration_ms'])<=5,name
            else:assert im.n_frames==1 and im.mode=='RGBA',name
        if args.native:
            native=GdkPixbuf.PixbufAnimation.new_from_file(str(path))
            assert native.get_width()==m['width'] and native.get_height()==m['height'],name
            assert native.is_static_image()==(path.suffix=='.png'),name
            assert native.get_static_image().get_has_alpha(),name
            del native
    print(f'MONSTI_ASSET_VERIFY_PASS {len(expected)} assets, {frames} decoded frames, hashes/alpha/durations, native={args.native}')

if __name__=='__main__':main()
