#!/usr/bin/env python3
"""Real owned Wayland minimum/fixed-limit resize, CSD, scale and mode transitions."""
from pathlib import Path
import os,tempfile,subprocess,time,json,re,select,hashlib
from PIL import Image,ImageChops
import argparse,signal
ROOT=Path(__file__).resolve().parents[2]
parser=argparse.ArgumentParser();parser.add_argument('--version',choices=['13','16'],default='16');parser.add_argument('--scale',type=int,choices=[1,2],default=1);parser.add_argument('--inset',type=int,choices=[0,16],default=16);parser.add_argument('--binary',type=Path,default=ROOT/'rust/app/target/debug/scoria-gpui-resize-prototype');parser.add_argument('--output',type=Path)
args=parser.parse_args();version=args.version;scale=args.scale;inset=args.inset
base=Path('/tmp/scoria-owned-weston'+('16'if version=='16'else'')+'/root');libs=base/'usr/lib/x86_64-linux-gnu';out=args.output or Path(f'/tmp/scoria-wayland-resize-final-{version}-{scale}-{inset}');out.mkdir(exist_ok=True,parents=True)
binary=args.binary
def run(args,env):return subprocess.run(args,env=env,text=True,capture_output=True,check=True,timeout=15)
def stop(process):
 if process is not None and process.poll()is None:
  os.killpg(process.pid,signal.SIGTERM)
  try:process.wait(timeout=5)
  except subprocess.TimeoutExpired:os.killpg(process.pid,signal.SIGKILL);process.wait()
def wait(function,label):
 end=time.monotonic()+20
 while time.monotonic()<end:
  value=function()
  if value:return value
  time.sleep(.1)
 raise RuntimeError(label)
with tempfile.TemporaryDirectory(prefix='scoria-wayland-resize-owned-')as temp:
 runtime=Path(temp);runtime.chmod(0o700)
 config=runtime/'weston.ini';config.write_text('[shell]\nclient='+str(base/'usr/libexec/weston-desktop-shell')+'\nlocking=false\npanel-position=none\nbackground-color=0xff090b0d\nanimation=none\nstartup-animation=none\n[input-method]\npath='+str(base/'usr/libexec/weston-keyboard')+'\n[output]\nname=screen0\nscale='+str(scale)+'\n')
 env=os.environ.copy();env.pop('DISPLAY',None);env.pop('WAYLAND_DISPLAY',None)
 env.update(XDG_RUNTIME_DIR=str(runtime),LD_LIBRARY_PATH=str(libs)+':'+str(libs/'weston'),LIBGL_ALWAYS_SOFTWARE='1',VK_ICD_FILENAMES='/usr/share/vulkan/icd.d/lvp_icd.json',DBUS_SESSION_BUS_ADDRESS='unix:path='+str(runtime/'no-host-bus'),DBUS_SYSTEM_BUS_ADDRESS='unix:path='+str(runtime/'no-host-system-bus'))
 env['WESTON_MODULE_MAP']='x11-backend.so='+str(libs/('libweston-'+version+'/x11-backend.so'))+';desktop-shell.so='+str(libs/'weston/desktop-shell.so')
 xserver=compositor=client=None;logs=[];report={'checks':[],'error':None,'version':version,'scale':scale,'client_inset':inset,'binary_sha256':hashlib.sha256(binary.read_bytes()).hexdigest()}
 try:
  xlog=(out/'xvfb.log').open('w');logs.append(xlog);readfd,writefd=os.pipe()
  xserver=subprocess.Popen(['Xvfb','-displayfd',str(writefd),'-screen','0',f'{3840*scale}x{3200*scale}x24','-nolisten','tcp','-ac'],pass_fds=(writefd,),stdout=xlog,stderr=subprocess.STDOUT,start_new_session=True);os.close(writefd)
  if not select.select([readfd],[],[],5)[0]:raise RuntimeError('Private display timed out')
  with os.fdopen(readfd)as display:env['DISPLAY']=':'+display.readline().strip()
  wlog=(out/'weston.log').open('w');logs.append(wlog)
  compositor=subprocess.Popen([str(base/'usr/bin/weston'),'--backend=x11-backend.so','--renderer=pixman','--shell=desktop-shell.so','--socket=scoria-owned-wayland','--width=3840','--height=3200','--idle-time=0','--config='+str(config)],env=env,stdout=wlog,stderr=subprocess.STDOUT,start_new_session=True)
  wait(lambda:(runtime/'scoria-owned-wayland').exists(),'Owned compositor did not start')
  xenv=env.copy();clientenv=env.copy();clientenv['SCORIA_RESIZE_INSET']=str(inset);clientenv.pop('DISPLAY',None);clientenv.update(WAYLAND_DISPLAY='scoria-owned-wayland',WAYLAND_DEBUG='client',LD_LIBRARY_PATH='/tmp/scoria-native-libs:'+env['LD_LIBRARY_PATH'])
  clog=(out/'client.log').open('w');logs.append(clog)
  client=subprocess.Popen(['dbus-run-session','--',str(binary)],env=clientenv,stdout=clog,stderr=subprocess.STDOUT,start_new_session=True)
  def text():return (out/'client.log').read_text()
  wait(lambda:'SCORIA_INTERACTIVE_STAGE 0 'in text(),'Client did not install initial minimum')
  # The sole direct child of this private X server is our nested compositor.
  # Do not search or inject input into the user's display.
  tree=run(['xwininfo','-root','-children'],xenv).stdout;(out/'x11-tree.txt').write_text(tree)
  ids=re.findall(r'^\s+(0x[0-9a-f]+) .*:',tree,re.M)
  assert len(ids)==1,(ids,tree)
  window=ids[-1];run(['xdotool','windowfocus','--sync',window],xenv)
  def shot(name):
   path=out/(name+'.png');run(['import','-window',window,'PNG:'+str(path)],xenv)
   return Image.open(path).convert('RGB')
  def mask(image,ranges):
   channels=image.split();result=channels[0].point(lambda _:255)
   for channel,(lo,hi)in zip(channels,ranges):result=ImageChops.multiply(result,channel.point(lambda value:255 if lo<=value<=hi else 0))
   return result.getbbox()
  def grip(image):return mask(image,[(240,255),(40,70),(0,15)])
  def blue(image):return mask(image,[(25,40),(55,75),(85,110)])
  previous=None
  for stage,(width,height,fixed)in enumerate([(400,432,False),(500,540,False),(625,675,False),(1000,1080,False),(380,540,True),(480,620,True),(380,540,True)]):
   if stage:
    # Return keyboard focus to this owned client's blue content.
    run(['xdotool','mousemove','--window',window,str(previous[0]+60),str(previous[1]+60),'click','1','key',str(stage+1)],xenv)
   wait(lambda:f'SCORIA_INTERACTIVE_STAGE {stage} 'in text(),'Stage did not change');time.sleep(.7)
   assert f'SCORIA_INTERACTIVE_DEVICE {scale} INSET {inset}'in text(),'Actual device scale/inset mismatch'
   before=shot('stage-'+str(stage)+'-before');bounds=blue(before);corner=grip(before)
   if not(bounds and corner):raise RuntimeError('Owned frame/grip pixels not found')
   x=(corner[0]+corner[2])//2;y=(corner[1]+corner[3])//2
   run(['xdotool','mousemove','--window',window,str(x),str(y),'mousedown','1'],xenv)
   time.sleep(.1)
   for step in range(1,7):
    nx=round(x+(bounds[0]+100*scale-x)*step/6);ny=round(y+(bounds[1]+100*scale-y)*step/6)
    run(['xdotool','mousemove','--window',window,str(nx),str(ny)],xenv);time.sleep(.07)
   run(['xdotool','mouseup','1'],xenv);time.sleep(.5)
   after=shot('stage-'+str(stage)+'-after');actual=blue(after)
   sizes=re.findall(r'SCORIA_INTERACTIVE_SIZE '+str(stage)+r' (\d+) (\d+)',text());assert sizes
   content=tuple(map(int,sizes[-1]));passed=actual and content==(width,height)and abs(actual[2]-actual[0]-width*scale)<=1 and abs(actual[3]-actual[1]-height*scale)<=1
   if not fixed:passed=passed and actual[2]-actual[0]<bounds[2]-bounds[0]and actual[3]-actual[1]<bounds[3]-bounds[1]
   report['checks'].append({'stage':stage,'minimum':[width,height],'fixed':fixed,'before':bounds,'after':actual,'client_size':content,'passed':bool(passed)})
   assert passed,report['checks'][-1]
   previous=actual
  report['resize_requests']=len(re.findall(r'xdg_toplevel[#@]\d+\.resize\(',text()));assert report['resize_requests']==7
  def mode():
   values=re.findall(r'SCORIA_INTERACTIVE_MODE (\d) (\d) (\d+) (\d+)',text())
   return tuple(map(int,values[-1]))if values else None
  for key,label,flags in [('m','maximize',(1,0)),('f','fullscreen',(0,1))]:
   run(['xdotool','key',key],xenv)
   observed=wait(lambda:(value if(value:=mode())and value[:2]==flags else None),'Mode did not enter '+label)
   passed=observed[2]>1000 and observed[3]>1080;report['checks'].append({'mode':label,'viewport':observed[2:],'passed':passed});assert passed
   shot(label)
   run(['xdotool','key',key],xenv)
   wait(lambda:(value if(value:=mode())and value[:2]==(0,0)else None),'Mode did not leave '+label)
   wait(lambda:re.findall(r'SCORIA_INTERACTIVE_SIZE 6 (\d+) (\d+)',text())[-1]==('380','540'),'Normal fixed limits did not restore')
   report['checks'].append({'mode':label+'-restore','client_size':[380,540],'passed':True})
  report['toplevel_ids']=sorted(set(re.findall(r'xdg_toplevel[#@](\d+)\.set_min_size\(',text())));assert len(report['toplevel_ids'])==1
  run(['xdotool','key','ctrl+q'],xenv);client.wait(timeout=5);report['checks'].append({'name':'owned-client-graceful-exit','passed':client.returncode==0});assert client.returncode==0
  report['scope']=f'Actual public GPUI start_window_resize with owned Xvfb mouse input through Weston{version} desktop-shell, pixman compositor and an asserted GPUI software adapter; one surviving owned Wayland client across80/100/125/200% minima and fixed-card grow/shrink/reset, device scale{scale}, CSD inset{inset}.'
 except BaseException as error:report['error']=str(error);raise
 finally:
  stop(client);stop(compositor);stop(xserver)
  for log in logs:log.close()
  (out/'report.json').write_text(json.dumps(report,indent=2)+'\n')
