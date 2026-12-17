#!/usr/bin/env python3
"""Pair unaltered original/native header frames and bind them to source/binary hashes."""
import hashlib,html,json,os
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
def sha(path):
 with path.open('rb')as file:return hashlib.file_digest(file,'sha256').hexdigest()
def main():
 original=ROOT/'rust/visual/header-original';native=Path(os.environ.get('SCORIA_HEADER_OUTPUT',ROOT/'rust/visual/native/header-smoke'))
 output=Path(os.environ.get('SCORIA_HEADER_COMPARE_OUTPUT',ROOT/'rust/visual/header-comparison'));output.mkdir(parents=True,exist_ok=True)
 source=json.loads((original/'report.json').read_text());actual=json.loads((native/'report.json').read_text())
 assert not source.get('error')and not source['errors']and not source['blockedRequests']
 assert actual['error']is None and all(check['passed']for check in actual['checks'])
 for file,digest in source['headerSourceHashes'].items():assert sha(ROOT/file)==digest,file
 pairs=[]
 for key in ['basalt-empty','dark-empty','light-empty','basalt-notes','dark-notes','light-notes','chat','narrow','peek']:
  name=key.replace('-', '-header-',1)if'-'in key else'basalt-header-'+key
  left=original/('electron-'+name+'.png');right=native/actual['frames'][key]
  assert left.name in source['screenshots']and left.is_file()and right.is_file()
  pairs.append({'state':key,'source':str(left.relative_to(ROOT)),'source_sha256':sha(left),'native':str(right.relative_to(ROOT)),'native_sha256':sha(right)})
 residuals=[
  'Live backdrop blur/saturate/brightness remains open; the real alpha fills and contour colors are rendered over live content.',
  'Per-chat Routines popover, Mini owner, docked browser/live state, inactive-workspace busy indicators and busy-workspace handoff remain separate controller work.',
  'Sidebar manual width persistence/resize/snapping/bones and peek entry/exit motion remain separate work; this unit adds responsive default width and working peek.',
  'Footer Usage currently opens the working Usage settings page; Source Usage peek and anchored Source row-menu presentation remain separate work.',
  'Workspace label tracking/bloom and color easing, notes arrival/count pulses and exact ink-mass centering remain presentation gaps.',
  'Transcript, composer and sidebar row body/icon differences outside the header are visible in the complete frames and are not attested by this unit.',
  'Physical evidence is Linux X11/lavapipe only; Windows GNU cross-compilation does not establish Windows/macOS physical parity.'
 ]
 manifest={'full_parity_attested':False,'source_report_sha256':sha(original/'report.json'),'source_hashes':source['headerSourceHashes'],'native_report_sha256':sha(native/'report.json'),'native_binary_sha256':actual['binary_sha256'],'physical_checks':len(actual['checks']),'pairs':pairs,'residuals':residuals}
 (output/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
 body=['<!doctype html><meta charset="utf-8"><title>Scoria header comparison</title><style>body{background:#151a1f;color:#e9ecee;font:15px system-ui;margin:24px}section{margin:32px 0}.pair{display:grid;grid-template-columns:1fr 1fr;gap:16px}img{max-width:100%;height:auto}code{overflow-wrap:anywhere}</style><h1>Original and native header comparison</h1><p>Unaltered complete frames. Full parity is not attested.</p><ul>']
 body.extend('<li>'+html.escape(item)+'</li>'for item in residuals);body.append('</ul>')
 for pair in pairs:
  body.append('<section><h2>'+html.escape(pair['state'])+'</h2><div class="pair">')
  for side in ['source','native']:
   relative=os.path.relpath(ROOT/pair[side],output)
   body.append('<figure><figcaption>'+side+' · <code>'+pair[side+'_sha256']+'</code></figcaption><img src="'+html.escape(relative,quote=True)+'"></figure>')
  body.append('</div></section>')
 (output/'index.html').write_text('\n'.join(body)+'\n')
 print(json.dumps({'pairs':len(pairs),'checks':len(actual['checks']),'binary':actual['binary_sha256'],'full_parity_attested':False}))
if __name__=='__main__':main()
