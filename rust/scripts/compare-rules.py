#!/usr/bin/env python3
"""Verify reference hashes and pair untouched actual Electron/GPUI Rules captures."""
import hashlib,html,json,os
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
def digest(path):return hashlib.sha256(path.read_bytes()).hexdigest()
def main():
    original=ROOT/'rust/visual/rules-original/manifest.json'
    native=Path(os.environ.get('SCORIA_RULES_EDITOR_OUTPUT',ROOT/'rust/visual/native/rules-editor-smoke'))
    reportpath=native/'report.json';report=json.loads(reportpath.read_text());reference=json.loads(original.read_text())
    if report.get('error'):raise AssertionError('Native capture has an error: '+report['error'])
    for name,expected in reference['source_hashes'].items():
        if digest(ROOT/name)!=expected:raise AssertionError('Source drift: '+name)
    output=ROOT/'rust/visual/rules-comparison';output.mkdir(parents=True,exist_ok=True)
    pairs=[];missing=[];sections=[]
    for frame in reference['frames']:
        source=ROOT/frame['path']
        if digest(source)!=frame['sha256']:raise AssertionError('Reference frame changed: '+frame['path'])
        state=source.stem.removeprefix('electron-basalt-rules-');name=report.get('matched_screens',{}).get(state)
        if not name:missing.append(state);continue
        target=native/name
        if target.parent.resolve()!=native.resolve()or not target.is_file():raise AssertionError('Invalid native frame: '+name)
        pairs.append({'state':state,'source':frame,'native':{'path':str(target.relative_to(ROOT)),'sha256':digest(target)}})
        src=html.escape(os.path.relpath(source,output));dst=html.escape(os.path.relpath(target,output))
        sections.append(f'<section><h2>{html.escape(state)}</h2><div class="pair"><figure><figcaption>Electron Source</figcaption><img src="{src}"></figure><figure><figcaption>Native GPUI</figcaption><img src="{dst}"></figure></div></section>')
    residuals=['Menus use an opaque theme-neutral readable fallback; Source backdrop blur/saturate/brightness and exact shadows remain open.','Source spring menu glider, deck open/close, block lift/reorder transitions and busy outline animation are not fully reproduced. GPUI starts a drag after 2 logical window points; Source waits for 5 CSS points.','Try history date formatting currently uses English weekday/24-hour time rather than all Intl locales.','General settings chrome, fade mask and scrollbar presentation still differ; these paired images attest observed states, not complete app parity.','Windows/macOS physical Rules rendering is not covered by this private Linux/X11 run.']
    residuals.append('Inline token widths still use a character estimate; exact Source field-sizing and a small observed monospace clipping difference remain open.')
    manifest={'full_parity_attested':False,'source_manifest_sha256':digest(original),'native_report_sha256':digest(reportpath),'native_binary_sha256':report['binary_sha256'],'pairs':pairs,'missing_source_states':missing,'residuals':residuals}
    (output/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
    page='<!doctype html><meta charset="utf-8"><title>Rules Electron / GPUI comparison</title><style>body{background:#111820;color:#e8ecef;font:15px system-ui;margin:24px}.pair{display:grid;grid-template-columns:1fr 1fr;gap:16px}figure{margin:0}img{width:100%;height:auto}figcaption{margin:8px 0}section{margin-top:32px}</style><h1>Rules comparison</h1><p>Actual, unaltered captures. Full parity is not attested.</p><ul>'+''.join('<li>'+html.escape(item)+'</li>'for item in residuals)+'</ul>'+''.join(sections)
    (output/'index.html').write_text(page)
    print(json.dumps({'pairs':len(pairs),'missing':missing,'full_parity_attested':False}))
if __name__=='__main__':main()
