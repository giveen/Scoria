#!/usr/bin/env python3
"""Owned Linux visual fixture of the real Windows caption renderer; no Windows behavior claim."""
from pathlib import Path
import importlib.util,json,time
from PIL import Image
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('capture_native',Path(__file__).with_name('capture-native.py'))
capture=importlib.util.module_from_spec(spec);spec.loader.exec_module(capture)
output=ROOT/'rust/visual/native/caption-renderer';output.mkdir(exist_ok=True,parents=True)
report={'checks':[],'error':None,'scope':'Real caption UI rendered under private software X11. This is visual/layout evidence only; Windows nonclient hit tests/snap/close remain Windows runtime requirements.'}
try:
 with capture.NativeCapture(ROOT/'rust/app/target/debug/examples/caption-fixture',output,software=True) as ui:
  report['binary_sha256']=ui.binary_sha256
  process,window,log,_=ui.open(None,'empty')
  try:
   for key,theme,color in [('1','dark',(18,19,23)),('2','light',(240,243,248)),('3','basalt',(14,17,20))]:
    capture.run(['xdotool','key',key],ui.env)
    for _ in range(4):capture.run(['xdotool','key','ctrl+minus'],ui.env)
    for index,zoom in enumerate([.8,1.,1.25,2.]):
     if index:capture.run(['xdotool','key','ctrl+equal'],ui.env)
     time.sleep(.4)
     frame=ui.shot(window,theme+'-'+str(zoom))
     with Image.open(output/frame)as image:
      image=image.convert('RGB');height=round(36*zoom)
      glyphs=[]
      for button in range(3):
       center=1280-(button+.5)*46*zoom
       crop=image.crop((round(center-10*zoom),max(0,round(height/2-10*zoom)),round(center+10*zoom),min(height,round(height/2+10*zoom))))
       glyphs.append(sum(max(abs(crop.getpixel((x,y))[channel]-color[channel])for channel in range(3))>20 for y in range(crop.height)for x in range(crop.width)))
      passed=image.getpixel((600,0))==color and image.getpixel((600,height-1))==color and image.getpixel((600,height+2))!=color and min(glyphs)>4
      report['checks'].append({'theme':theme,'zoom':zoom,'height':height,'glyph_pixels':glyphs,'passed':passed})
      assert passed,(theme,zoom,height)
  finally:ui.close(process,window,log)
except Exception as error:
 report['error']=str(error);raise
finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
