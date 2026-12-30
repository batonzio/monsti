#!/usr/bin/env python3
"""Rebuild only the approved Monsti runtime art from three original ZIPs.

Pillow is a build-time dependency; runtime uses regular GIF/PNG decoders.
No extraction of arbitrary ZIP entries or inclusion of source labels/metadata.
"""
from __future__ import annotations

import argparse
import hashlib
import io
import json
from pathlib import Path
import zipfile

from PIL import Image, ImageSequence

SIZE = 176
ICON_SIZE = 64
MOODS = ('annoyed','celebrate','curious','happy','idle','love','play','proud','rest','revived','satisfied','shy','sleep','sleepy','surprised','thirsty')
HEALTH = ('yellow','severe','shed','recover')
ACTIONS = ('inspect','mist','pet','play','shade','sleep','sun','water')
SOURCES = {
    'moods': ('Monsti-Pack', '184ea1e68da16938b41060058366f3720efb8fda9f51a6854451faa556d60b5f'),
    'health': ('Monsti-Growth-Health', 'a23727d8a42a6d0562757ef8aa2733ab24882d7d123c84eb9af23deda59aeacf'),
    'actions': ('Monsti-Actions', '6fa19fb06bfce8fc400d93f0443e70788a55450c3c7f7b53e03633e88be4aa78'),
}


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def open_source(path: Path, key: str) -> zipfile.ZipFile:
    prefix, expected = SOURCES[key]
    if digest(path.read_bytes()) != expected:
        raise ValueError(f'Unexpected {key} archive bytes')
    archive = zipfile.ZipFile(path)
    names = archive.namelist()
    if len(names) != len(set(names)) or any(not n.startswith(prefix+'/') or '..' in Path(n).parts for n in names):
        raise ValueError(f'Unsafe archive paths: {key}')
    if archive.testzip() is not None:
        raise ValueError(f'Invalid archive CRC: {key}')
    if key != 'moods':
        for line in archive.read(prefix+'/SHA256SUMS').decode('utf-8').splitlines():
            checksum, relative = line.split('  ', 1)
            if digest(archive.read(prefix+'/'+relative)) != checksum:
                raise ValueError(f'Invalid checksum: {relative}')
    return archive


def resize(frame: Image.Image, size: int) -> Image.Image:
    rgba = frame.convert('RGBA')
    rgba.thumbnail((size, size), Image.Resampling.LANCZOS)
    canvas = Image.new('RGBA', (size, size))
    canvas.paste(rgba, ((size-rgba.width)//2, (size-rgba.height)//2))
    return canvas


def index_transparent(rgba: Image.Image) -> Image.Image:
    # GIF stores a single transparent index. Reserve 255, retain the opaque
    # colors separately, and avoid using edge transparency as an opaque matte.
    alpha = rgba.getchannel('A')
    mask = alpha.point(lambda value: 255 if value < 128 else 0)
    rgb = rgba.convert('RGB')
    rgb.paste((0,0,0), (0,0), mask)
    indexed = rgb.quantize(colors=255, method=Image.Quantize.FASTOCTREE, dither=Image.Dither.NONE)
    palette = indexed.getpalette() or []
    indexed.putpalette((palette+[0]*768)[:768])
    indexed.paste(255, (0,0), mask)
    indexed.info['transparency'] = 255
    return indexed


def clip(data: bytes, dest: Path) -> dict:
    frames, durations = [], []
    source_ms = 0
    rounded_ms = 0
    with Image.open(io.BytesIO(data)) as original:
        if original.size != (352,352) or not 1 < original.n_frames <= 40:
            raise ValueError(f'Unexpected source dimensions/animation length: {dest}')
        for frame in ImageSequence.Iterator(original):
            frame.load()
            duration = int(frame.info.get('duration',0))
            if not 10 <= duration <= 1000:
                raise ValueError(f'Invalid frame duration: {dest}')
            source_ms += duration
            target = ((source_ms + 5)//10)*10
            durations.append(target-rounded_ms)
            rounded_ms = target
            frames.append(index_transparent(resize(frame,SIZE)))
    dest.parent.mkdir(parents=True,exist_ok=True)
    frames[0].save(dest,format='GIF',save_all=True,append_images=frames[1:],duration=durations,loop=0,transparency=255,background=255,disposal=2,optimize=False)
    # Read the actual saved artifact, not our intended animation parameters.
    actual_ms=0
    with Image.open(dest) as saved:
        if saved.size!=(SIZE,SIZE) or saved.n_frames<2 or saved.info.get('loop')!=0:
            raise ValueError(f'Bad output animation: {dest}')
        frame_count=saved.n_frames
        for frame in ImageSequence.Iterator(saved):
            frame.load()
            if frame.convert('RGBA').getchannel('A').getextrema()!=(0,255):
                raise ValueError(f'Lost frame transparency: {dest}')
            actual_ms+=int(frame.info.get('duration',0))
    if abs(actual_ms-source_ms)>5:
        raise ValueError(f'Animation duration mismatch: {dest}: {actual_ms} versus {source_ms}')
    return {'width':SIZE,'height':SIZE,'frames':frame_count,'duration_ms':actual_ms,'source_duration_ms':source_ms,'format':'gif','transparent':True}


def static(data: bytes,dest: Path,size: int) -> dict:
    with Image.open(io.BytesIO(data)) as source:
        canvas=resize(source,size)
    if canvas.getchannel('A').getextrema()!=(0,255):
        raise ValueError(f'Missing source alpha: {dest}')
    dest.parent.mkdir(parents=True,exist_ok=True)
    # Re-encode pixels only; no source EXIF, ICC, text or filename metadata.
    canvas.save(dest,format='PNG',optimize=True)
    with Image.open(dest) as saved:
        assert saved.size==(size,size) and saved.mode=='RGBA' and saved.getchannel('A').getextrema()==(0,255)
    return {'width':size,'height':size,'frames':1,'duration_ms':0,'format':'png','transparent':True}


def main() -> None:
    parser=argparse.ArgumentParser(description=__doc__)
    for key in SOURCES:parser.add_argument('--'+key,type=Path,required=True)
    parser.add_argument('--output',type=Path,required=True)
    args=parser.parse_args()
    output=args.output
    output.mkdir(parents=True,exist_ok=True)
    if any((output/name).exists() for name in ('moods','health','growth','actions','game-over.png','manifest.json')):
        raise ValueError('Refusing to overwrite an existing runtime asset set. Choose a fresh output directory.')
    manifest={'schema':1,'title':'Monsti native runtime artwork','sprite_size':SIZE,'icon_size':ICON_SIZE,'source_archives':{k:{'name':('Monsti-Complete-Pack.zip' if k=='moods' else v[0]+'.zip'),'sha256':v[1]} for k,v in SOURCES.items()},'assets':{}}
    def add(archive:zipfile.ZipFile,source:str,target:str,kind:str,playback:str,size:int=SIZE)->None:
        data=archive.read(source)
        dest=output/target
        details=clip(data,dest) if target.endswith('.gif') else static(data,dest,size)
        encoded=dest.read_bytes()
        manifest['assets'][target]={'kind':kind,'playback':playback,**details,'bytes':len(encoded),'sha256':digest(encoded),'source_sha256':digest(data)}
    with open_source(args.moods,'moods') as z:
        for stage in range(1,6):
            for mood in MOODS:
                add(z,f'Monsti-Pack/animated/stage-{stage}/{mood}.gif',f'moods/stage-{stage}/{mood}.gif','mood','cycle' if mood in ('idle','sleep','rest') else 'reaction')
        for stage in range(1,5):
            key=f'growth-{stage}-to-{stage+1}'
            add(z,f'Monsti-Pack/growth/{key}.gif',f'growth/{key}/transition.gif','transition','reaction')
    print('Moods and original transitions verified.',flush=True)
    with open_source(args.health,'health') as z:
        for stage in range(1,6):
            for state in HEALTH:
                add(z,f'Monsti-Growth-Health/animated/stage-{stage}/{state}.webp',f'health/stage-{stage}/{state}.gif','health','cycle' if state in ('yellow','severe') else 'reaction')
        for stage in range(1,5):
            key=f'growth-{stage}-to-{stage+1}'
            for step in range(3):
                add(z,f'Monsti-Growth-Health/static/{key}/step-{step}.png',f'growth/{key}/step-{step}.png','growth-still','still')
            add(z,f'Monsti-Growth-Health/animated/{key}/step-3.webp',f'growth/{key}/step-3.gif','growth-step','reaction')
        add(z,'Monsti-Growth-Health/static/game-over.png','game-over.png','game-over','still')
    print('Growth and health verified.',flush=True)
    with open_source(args.actions,'actions') as z:
        for action in ACTIONS:
            add(z,f'Monsti-Actions/icons/{action}.png',f'actions/{action}.png','action','still',ICON_SIZE)
    manifest['counts']={k:sum(a['kind']==k for a in manifest['assets'].values()) for k in ('mood','health','growth-still','growth-step','transition','action','game-over')}
    assert manifest['counts']=={'mood':80,'health':20,'growth-still':12,'growth-step':4,'transition':4,'action':8,'game-over':1}
    (output/'manifest.json').write_text(json.dumps(manifest,indent=2,ensure_ascii=True,sort_keys=True)+'\n',encoding='utf-8')
    print(json.dumps({'counts':manifest['counts'],'bytes':sum(a['bytes'] for a in manifest['assets'].values())}),flush=True)

if __name__=='__main__':
    main()
