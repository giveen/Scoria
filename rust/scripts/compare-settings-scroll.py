#!/usr/bin/env python3
"""Pair unaltered Source/native scrollbar frames and bind all evidence by hash."""
import hashlib, html, json
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2];VISUAL=ROOT/'rust/visual'
SOURCE=VISUAL/'settings-scroll-original';NATIVE=VISUAL/'native/settings-scroll-smoke';OUT=VISUAL/'settings-scroll-comparison'
def sha(path):return hashlib.sha256(path.read_bytes()).hexdigest()
def main():
    source=json.loads((SOURCE/'report.json').read_text());native=json.loads((NATIVE/'report.json').read_text())
    assert source.get('error') is None and not source['errors'] and not source['blockedRequests'] and native['error'] is None
    assert all(check['passed']for check in native['checks'])
    for path,digest in source['scrollbarSourceHashes'].items():assert sha(ROOT/path)==digest,path
    mapping={'top':('electron-basalt-settings-scroll-top.png','scroll-top'),'paged':('electron-basalt-settings-scroll-paged.png','track-paged'),'bottom':('electron-basalt-settings-scroll-bottom.png','thumb-bottom'),'restored':('electron-basalt-settings-scroll-restored.png','thumb-top'),'fitting':('electron-basalt-settings-scroll-fitting.png','fitting-page')}
    manifest={'source_report_sha256':sha(SOURCE/'report.json'),'native_report_sha256':sha(NATIVE/'report.json'),'native_binary_sha256':native['binary_sha256'],'source_runtime':source['scrollbarRuntime'],'source_hashes':source['scrollbarSourceHashes'],'source_hashes_verified':True,'full_parity_attested':False,'pairs':{},'residuals':['Shared Rules content geometry still differs (including wall grid baseline and therefore total scroll height); the thumb follows each actual viewport/content measurement.','Main window/sidebar/toolbars outside Settings still differ in the surrounding frames.','OS reduced-motion synchronization into the GPUI app flag remains separate; the adapter consumes the existing public flag.','Other Source scrollbar users and their actual alpha masks, plus physical Windows/macOS UI, are not attested by this Settings-only proof.']}
    sections=[]
    for name,(original,native_key)in mapping.items():
        frame=native['frames'][native_key];a=SOURCE/original;b=NATIVE/frame
        manifest['pairs'][name]={'source':str(a.relative_to(VISUAL)),'source_sha256':sha(a),'native':str(b.relative_to(VISUAL)),'native_sha256':sha(b)}
        sections.append(f'<h2>{html.escape(name)}</h2><div class="pair"><figure><figcaption>Electron Source</figcaption><img src="../settings-scroll-original/{html.escape(original)}"></figure><figure><figcaption>GPUI native</figcaption><img src="../native/settings-scroll-smoke/{html.escape(frame)}"></figure></div>')
    OUT.mkdir(exist_ok=True)
    (OUT/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
    (OUT/'index.html').write_text('<!doctype html><meta charset="utf-8"><title>Settings scrollbar comparison</title><style>body{background:#111;color:#eee;font:16px system-ui;margin:24px}.pair{display:flex;gap:16px}figure{margin:0;flex:1;min-width:0}img{width:100%;height:auto}figcaption{padding:8px}li{margin:8px 0}</style><h1>Settings scrollbar comparison</h1><p>Unaltered frames from owned isolated profiles. Full parity is not attested.</p><ul>'+''.join('<li>'+html.escape(item)+'</li>'for item in manifest['residuals'])+'</ul>'+''.join(sections))
    print(json.dumps({'pairs':len(mapping),'binary_sha256':native['binary_sha256'],'output':str(OUT)}))
if __name__=='__main__':main()
