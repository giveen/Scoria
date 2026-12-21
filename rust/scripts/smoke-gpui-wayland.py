#!/usr/bin/env python3
"""Observe only owned Wayland toplevel constraints under software nested Weston."""
from pathlib import Path
import argparse,hashlib,json,os,re,select,subprocess,tempfile,time
ROOT=Path(__file__).resolve().parents[2]
parser=argparse.ArgumentParser();parser.add_argument('--weston-root',type=Path,default=Path('/tmp/scoria-owned-weston/root'));parser.add_argument('--output',type=Path,default=Path('/tmp/scoria-wayland-proof'));args=parser.parse_args()
args.output.mkdir(parents=True,exist_ok=True)
binary=ROOT/'rust/app/target/debug/scoria-gpui-constraints-prototype'
base=args.weston_root;libs=base/'usr/lib/x86_64-linux-gnu'
def stop(process):
 if process is None:return
 if process.poll()is None:
  process.terminate()
  try:process.wait(timeout=5)
  except subprocess.TimeoutExpired:process.kill();process.wait()
with tempfile.TemporaryDirectory(prefix='scoria-wayland-owned-')as temporary:
 runtime=Path(temporary);runtime.chmod(0o700)
 env=os.environ.copy();env.pop('DISPLAY',None);env.pop('WAYLAND_DISPLAY',None)
 env.update(XDG_RUNTIME_DIR=str(runtime),LD_LIBRARY_PATH=str(libs)+':'+str(libs/'weston'),LIBGL_ALWAYS_SOFTWARE='1',VK_ICD_FILENAMES='/usr/share/vulkan/icd.d/lvp_icd.json',DBUS_SESSION_BUS_ADDRESS='unix:path='+str(runtime/'no-host-bus'),DBUS_SYSTEM_BUS_ADDRESS='unix:path='+str(runtime/'no-host-system-bus'))
 if not Path(env['VK_ICD_FILENAMES']).is_file():raise RuntimeError('A software Vulkan ICD is required')
 backend_dir=next((d for d in ['libweston-16','libweston-15','libweston-14','libweston-13'] if (libs/d/'x11-backend.so').exists()),'libweston-13')
 env['WESTON_MODULE_MAP']='x11-backend.so='+str(libs/backend_dir/'x11-backend.so')+';kiosk-shell.so='+str(libs/'weston/kiosk-shell.so')
 xserver=compositor=None;readfd=writefd=None
 with (args.output/'xvfb.log').open('w')as xlog,(args.output/'weston.log').open('w')as log:
  try:
   readfd,writefd=os.pipe()
   xserver=subprocess.Popen(['Xvfb','-displayfd',str(writefd),'-screen','0','3840x2160x24','-nolisten','tcp','-ac'],pass_fds=(writefd,),stdout=xlog,stderr=subprocess.STDOUT)
   os.close(writefd);writefd=None
   if not select.select([readfd],[],[],5)[0]:raise RuntimeError('Private Xvfb display reservation timed out')
   with os.fdopen(readfd)as display:env['DISPLAY']=':'+display.readline().strip()
   readfd=None
   command=[str(base/'usr/bin/weston'),'--backend=x11-backend.so','--renderer=pixman','--shell=kiosk-shell.so','--socket=scoria-owned-wayland','--width=3840','--height=2160','--idle-time=0','--no-config']
   compositor=subprocess.Popen(command,env=env,stdout=log,stderr=subprocess.STDOUT)
   deadline=time.monotonic()+10
   while not(runtime/'scoria-owned-wayland').exists():
    if compositor.poll()is not None:raise RuntimeError('Owned Weston exited; see weston.log')
    if time.monotonic()>deadline:raise RuntimeError('Owned Weston socket timed out')
    time.sleep(.05)
   env.pop('DISPLAY',None);env.update(WAYLAND_DISPLAY='scoria-owned-wayland',WAYLAND_DEBUG='client',LD_LIBRARY_PATH='/tmp/scoria-native-libs:'+env['LD_LIBRARY_PATH'])
   result=subprocess.run(['dbus-run-session','--',str(binary)],env=env,text=True,capture_output=True,timeout=40)
   (args.output/'client.log').write_text(result.stdout+'\n'+result.stderr)
   stages=re.findall(r'SCORIA_CONSTRAINT_STAGE (\d+) (\d+) (\d+)',result.stderr)
   minima=re.findall(r'xdg_toplevel[#@]\d+\.set_min_size\((\d+), (\d+)\)',result.stderr)
   maxima=re.findall(r'xdg_toplevel[#@]\d+\.set_max_size\((\d+), (\d+)\)',result.stderr)
   gpu=re.search(r'SCORIA_SOFTWARE_GPU ([^\n]+)',result.stderr)
   report={'returncode':result.returncode,'binary_sha256':hashlib.sha256(binary.read_bytes()).hexdigest(),'stages':stages,'minimum_requests':minima,'maximum_requests':maxima,'software_gpu':gpu.group(1)if gpu else None,'invalid_constraints_rejected':'SCORIA_INVALID_CONSTRAINTS_REJECTED'in result.stderr,'done':'SCORIA_CONSTRAINT_DONE'in result.stderr,'scope':'Actual owned typed Wayland protocol requests under Weston13 nested inside private Xvfb, pixman compositor and an asserted GPUI software adapter. Kiosk shell controls placement; interactive undersize prevention is not established. Application-maximum removal retains the renderer-capacity guard.'}
   (args.output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
   if not(result.returncode==0 and len(stages)==5 and report['done']and gpu and report['invalid_constraints_rejected']):raise RuntimeError('Owned Wayland lifecycle/adapter/validation check failed')
   if minima!=[('400','432'),('500','540'),('625','675'),('1000','1080'),('2000','1080')]:raise RuntimeError('Incorrect minimum-size protocol requests')
   if maxima[-5:-1]!=[('400','432'),('500','540'),('625','675'),('1000','1080')]or maxima[-1]!=maxima[0]:raise RuntimeError('Incorrect maximum/renderer-capacity protocol requests')
   print(args.output/'report.json')
  finally:
   for fd in [readfd,writefd]:
    if fd is not None:os.close(fd)
   stop(compositor);stop(xserver)
