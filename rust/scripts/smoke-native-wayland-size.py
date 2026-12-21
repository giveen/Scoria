#!/usr/bin/env python3
"""Real Scoria sizing on an owned nested Wayland compositor and private profile."""
import argparse,hashlib,json,os,re,select,shutil,signal,subprocess,tempfile,time
from pathlib import Path
from PIL import Image,ImageChops
ROOT=Path(__file__).resolve().parents[2]
parser=argparse.ArgumentParser();parser.add_argument('--binary',type=Path,default=ROOT/'rust/app/target/debug/scoria');parser.add_argument('--scale',type=int,choices=[1,2],default=1);parser.add_argument('--output',type=Path,required=True)
args=parser.parse_args();out=args.output.resolve();out.mkdir(parents=True,exist_ok=True)
base=Path('/tmp/scoria-owned-weston16/root') if Path('/tmp/scoria-owned-weston16/root/usr/bin/weston').exists() else Path('/');libs=base/'usr/lib/x86_64-linux-gnu'
def run(command,env):return subprocess.run(command,env=env,text=True,capture_output=True,check=True,timeout=15)
def wait(test,message):
    end=time.monotonic()+25
    while time.monotonic()<end:
        value=test()
        if value:return value
        time.sleep(.15)
    raise AssertionError(message)
def stop(process):
    if process and process.poll()is None:
        os.killpg(process.pid,signal.SIGTERM)
        try:process.wait(timeout=5)
        except subprocess.TimeoutExpired:os.killpg(process.pid,signal.SIGKILL);process.wait()
report={'checks':[],'error':None,'scale':args.scale};processes=[];logs=[]
try:
 with tempfile.TemporaryDirectory(prefix='scoria-app-wayland-owned-')as temporary:
    owned=Path(temporary);owned.chmod(0o700);profile=owned/'profile';profile.mkdir();home=owned/'home';home.mkdir()
    for name in ['quick','awake','notify']:(profile/(name+'.json')).write_text('{"on":false}')
    size=profile/'size.json';size.write_text('{"choice":1.0}')
    binary=owned/'scoria';shutil.copy2(args.binary,binary);report['binary_sha256']=hashlib.sha256(binary.read_bytes()).hexdigest()
    config=owned/'weston.ini';config.write_text('[shell]\nclient='+str(base/'usr/libexec/weston-desktop-shell')+'\nlocking=false\npanel-position=none\nbackground-color=0xff090b0d\nanimation=none\nstartup-animation=none\n[input-method]\npath='+str(base/'usr/libexec/weston-keyboard')+'\n[output]\nname=screen0\nscale='+str(args.scale)+'\n')
    env=os.environ.copy();env.pop('DISPLAY',None);env.pop('WAYLAND_DISPLAY',None)
    env.update(XDG_RUNTIME_DIR=str(owned),LD_LIBRARY_PATH=str(libs)+':'+str(libs/'weston'),LIBGL_ALWAYS_SOFTWARE='1',VK_ICD_FILENAMES='/usr/share/vulkan/icd.d/lvp_icd.json',HOME=str(home),XDG_CONFIG_HOME=str(owned/'config'),XDG_DATA_HOME=str(owned/'data'),XDG_CACHE_HOME=str(owned/'cache'),DBUS_SESSION_BUS_ADDRESS='unix:path='+str(owned/'no-session-bus'),DBUS_SYSTEM_BUS_ADDRESS='unix:path='+str(owned/'no-system-bus'))
    env['WESTON_MODULE_MAP']='x11-backend.so='+str(libs/'libweston-16/x11-backend.so')+';desktop-shell.so='+str(libs/'weston/desktop-shell.so')
    log=(out/'xvfb.log').open('w');logs.append(log);readfd,writefd=os.pipe()
    xserver=subprocess.Popen(['Xvfb','-displayfd',str(writefd),'-screen','0',f'{3840*args.scale}x{3200*args.scale}x24','-nolisten','tcp','-ac'],pass_fds=(writefd,),stdout=log,stderr=subprocess.STDOUT,start_new_session=True);processes.append(xserver);os.close(writefd)
    if not select.select([readfd],[],[],5)[0]:raise AssertionError('Private X server did not start')
    with os.fdopen(readfd)as stream:env['DISPLAY']=':'+stream.readline().strip()
    log=(out/'weston.log').open('w');logs.append(log)
    weston=subprocess.Popen([str(base/'usr/bin/weston'),'--backend=x11-backend.so','--renderer=pixman','--shell=desktop-shell.so','--socket=scoria-owned-wayland','--width=3840','--height=3200','--idle-time=0','--config='+str(config)],env=env,stdout=log,stderr=subprocess.STDOUT,start_new_session=True);processes.append(weston)
    wait(lambda:(owned/'scoria-owned-wayland').exists(),'Private compositor did not start')
    xenv=env.copy();clientenv=env.copy();clientenv.pop('DISPLAY',None)
    clientenv.update(WAYLAND_DISPLAY='scoria-owned-wayland',WAYLAND_DEBUG='client',LD_LIBRARY_PATH='/tmp/scoria-native-libs:'+env['LD_LIBRARY_PATH'],SCORIA_OWNED_CLI_ROOT=str(owned),SCORIA_SKILLS_HOME=str(owned/'skills'),SCORIA_CHATS_HOME=str(owned/'chats'),DBUS_SYSTEM_BUS_ADDRESS='unix:path='+str(owned/'no-system-bus'),PULSE_SERVER='unix:'+str(owned/'no-pulse'),SDL_AUDIODRIVER='dummy')
    log=(out/'client.log').open('w');logs.append(log)
    client=subprocess.Popen(['dbus-run-session','--',str(binary),'--profile',str(profile),'--theme','basalt'],env=clientenv,cwd=owned,stdout=log,stderr=subprocess.STDOUT,start_new_session=True);processes.append(client)
    text=lambda:(out/'client.log').read_text(errors='replace')
    def minima():return [tuple(map(int,pair))for pair in re.findall(r'xdg_toplevel[#@]\d+\.set_min_size\((\d+), (\d+)\)',text())]
    def geometry():
        values=re.findall(r'xdg_surface[#@]\d+\.set_window_geometry\(-?\d+, -?\d+, (\d+), (\d+)\)',text())
        return tuple(map(int,values[-1]))if values else None
    wait(lambda:(500,540)in minima(),'Real Scoria did not install its100% logical minimum')
    tree=run(['xwininfo','-root','-children'],xenv).stdout;windows=re.findall(r'^\s+(0x[0-9a-f]+) .*:',tree,re.M);assert len(windows)==1,tree
    window=windows[0];run(['xdotool','windowfocus','--sync',window],xenv)
    def key(value):run(['xdotool','key',value],xenv);time.sleep(.25)
    def check(name,passed,**data):
        report['checks'].append({'name':name,'passed':bool(passed),**data});assert passed,report['checks'][-1]
    def shot(name):
        path=out/(name+'.png');run(['import','-window',window,'PNG:'+str(path)],xenv)
        with Image.open(path)as image:
            channels=image.convert('RGB').split();mask=channels[0].point(lambda _:255)
            for channel,target in zip(channels,(0x15,0x1a,0x1f)):
                mask=ImageChops.multiply(mask,channel.point(lambda value:255 if value==target else 0))
            return mask.getbbox()
    check('actual-output-scale',bool(re.search(r'wl_output[#@]\d+\.scale\('+str(args.scale)+r'\)',text())))
    # Weston shell resizes the focused owned client via Super+right mouse.
    # Centering the pointer follows the sole client's mapped geometry.
    for choice,expected,keys in [(1.,(500,540),[]),(.8,(400,432),['ctrl+minus']*2),(1.25,(625,675),['ctrl+equal']*4),(2.,(1000,1080),['ctrl+equal']*3)]:
        for value in keys:key(value)
        wait(lambda:json.loads(size.read_text())['choice']==choice,'Native size shortcut did not persist')
        wait(lambda:expected in minima(),'Native logical minimum did not update')
        check('logical-minimum-'+str(choice),client.poll()is None,minimum=expected)
        # X11 compositor window is3840x3200. The client starts centered; locate
        # its surface through the protocol's configured bounds and shell move.
        current=wait(geometry,'Scoria surface geometry did not map')
        visible=wait(lambda:shot('size-'+str(choice)+'-before'),'Mapped Scoria surface pixels not found')
        pointer_x=visible[2]-30;pointer_y=visible[3]-30
        run(['xdotool','mousemove','--window',window,str(pointer_x),str(pointer_y),'keydown','Super_L','mousedown','3'],xenv)
        for step in range(1,7):
            x=round(pointer_x+(visible[0]+100*args.scale-pointer_x)*step/6)
            y=round(pointer_y+(visible[1]+100*args.scale-pointer_y)*step/6)
            run(['xdotool','mousemove','--window',window,str(x),str(y)],xenv);time.sleep(.08)
        run(['xdotool','mouseup','3','keyup','Super_L'],xenv);time.sleep(.6)
        observed=geometry();shot('size-'+str(choice));check('interactive-minimum-'+str(choice),observed==expected,geometry=observed)
    check('one-owned-toplevel',len(set(re.findall(r'xdg_toplevel[#@](\d+)\.set_min_size',text())))==1)
    key('ctrl+q');client.wait(timeout=5);check('graceful-exit',client.returncode==0)
    report['scope']='Real Scoria public Wayland size integration on private Weston16/Xvfb with Lavapipe-only driver environment, private HOME/profile/cache/D-Bus and strict owned-CLI admission. No tray, Quick placement or full visual-parity claim.'
except BaseException as error:report['error']=repr(error);raise
finally:
    for process in reversed(processes):stop(process)
    for log in logs:log.close()
    (out/'report.json').write_text(json.dumps(report,indent=2)+'\n')
