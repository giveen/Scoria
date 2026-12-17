#!/usr/bin/env python3
"""Keep raw Source/native transcript frames and measured Source typography together."""
import hashlib, html, json, os
from pathlib import Path
from PIL import Image, ImageChops, ImageStat

ROOT = Path(__file__).resolve().parents[2]

def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()

def main():
    source = ROOT/'rust/visual/message-typography-original'
    native = ROOT/'rust/visual/native/message-typography'
    output = ROOT/'rust/visual/message-typography-comparison'
    output.mkdir(parents=True,exist_ok=True)
    old_report = json.loads((source/'report.json').read_text())
    new_report = json.loads((native/'report.json').read_text())
    assert not old_report.get('error') and not new_report.get('error')
    assert all(check['passed'] for check in new_report['checks'])
    assert old_report['fixture'] == new_report['fixture']
    report = {'full_parity_attested':False,'source_report_sha256':digest(source/'report.json'),'native_report_sha256':digest(native/'report.json'),'binary_sha256':new_report['binary_sha256'],'source_styles':old_report['states'],'pairs':[],'remaining_differences':['Transcript positioning, available width and action rows remain separate work.','Heading margins, tracking and inline code decoration retain existing native differences.','The existing native light-theme bubble colour and code-card fill differ from Source.','Screenshots use each renderer directly; antialiasing and font selection are not normalized.']}
    rows = []
    for theme in ['basalt','dark','light']:
        old, new = source/f'electron-{theme}-transcript.png', native/f'gpui-state-{theme}-transcript.png'
        with Image.open(old).convert('RGB') as a, Image.open(new).convert('RGB') as b:
            mean = sum(ImageStat.Stat(ImageChops.difference(a,b)).mean)/3 if a.size == b.size else None
            report['pairs'].append({'theme':theme,'source':str(old.relative_to(ROOT)),'native':str(new.relative_to(ROOT)),'source_sha256':digest(old),'native_sha256':digest(new),'source_size':a.size,'native_size':b.size,'mean_absolute_rgb_difference':mean})
        rows.append(f'<h2>{theme}</h2><div class="pair"><figure><figcaption>Electron Source</figcaption><img src="{html.escape(os.path.relpath(old,output))}"></figure><figure><figcaption>GPUI native</figcaption><img src="{html.escape(os.path.relpath(new,output))}"></figure></div>')
    (output/'comparison.json').write_text(json.dumps(report,indent=2)+'\n')
    (output/'index.html').write_text('<!doctype html><meta charset="utf-8"><title>Scoria transcript typography</title><style>body{background:#182027;color:#e4e8ed;font:16px system-ui;margin:24px}.pair{display:flex;gap:12px}figure{margin:0;width:49%}img{width:100%}h2{margin-top:32px}</style><h1>Transcript typography</h1><p>Identical owned message bodies, raw renderer screenshots. Source measures 16px / 26.4px, assistant weight 600, user weight 400, heading 24px, user radius 20px and maximum width 80%. Native uses a chat-specific rendering profile; Skills document rendering retains its prior profile. Layout, action-row and decoration differences remain visible. This is not a full visual parity claim.</p>'+''.join(rows))
    print(json.dumps({'pairs':len(report['pairs']),'full_parity_attested':False}))

if __name__ == '__main__':
    main()
