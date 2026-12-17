#!/usr/bin/env python3
"""Real header hit-testing, notes owner counts and narrow sidebar on owned displays."""
import hashlib,importlib.util,json,os,subprocess,time
from pathlib import Path
from PIL import Image,ImageOps
ROOT=Path(__file__).resolve().parents[2]
def module(name,file):
 spec=importlib.util.spec_from_file_location(name,Path(__file__).with_name(file));m=importlib.util.module_from_spec(spec);spec.loader.exec_module(m);return m
controls=module('header_controls','smoke-native-controls.py');state=controls.state
class Capture(state.capture.NativeCapture):display_size='3000x2000x24'
def profile(ui,name):
 path=ui.temporary/name;store=path/'store';(store/'chats').mkdir(parents=True);(store/'notes').mkdir();(path/'size.json').write_text(json.dumps({'choice':1}))
 chats=[];now=int(time.time()*1000)
 for id,title,count in [('header-owner','Header owner',2),('other-owner','Other owner',5),('locked-owner','Protected chat',99)]:
  chat={'id':id,'title':title,'created':now,'updated':now+2 if id=='header-owner'else now,'folder':str(ui.temporary/id),'space':id}
  if id=='locked-owner':chat['lock']={'owned':'invalid fixture cannot unlock'}
  chats.append(chat)
  (store/f'chats/{id}.json').write_text(json.dumps({'version':1,'messages':[{'role':'user','content':'Owned header prompt','text':'Owned header prompt'},{'role':'assistant','text':'Owned header answer','content':'Owned header answer'}],'tokens':4}))
  items=[{'id':str(i),'text':'First unfinished note' if i==0 else'Second unfinished note'if i==1 else'Other unfinished note '+str(i)}for i in range(count)]
  items.append({'id':'done','text':'Completed note','done':True})
  (store/f'notes/{id}.json').write_text(json.dumps({'version':1,'items':items,'next':count+2}))
 (store/'index.json').write_text(json.dumps({'version':1,'chats':chats,'folders':[]}))
 (store/'native-preferences.json').write_text(json.dumps({'nativeWorkspaceMode':'ghost'}))
 return path
def yellow(image):
 with Image.open(image)as raw:
  im=raw.convert('RGB')
  points=[(x,y)for y in range(0,48)for x in range(250,min(420,im.width))if (lambda p:p[0]>180 and p[1]>130 and p[2]<70)(im.getpixel((x,y)))]
 return None if not points else [min(x for x,y in points),min(y for x,y in points),max(x for x,y in points),max(y for x,y in points)]
def badge(flow):
 file=flow.ui.output/flow.shot('badge-observation');observation=flow.ui.temporary/'header-badge-observation.png'
 with Image.open(file)as raw:ImageOps.invert(raw.crop((365,18,379,34)).convert('L')).resize((140,160)).save(observation)
 value=subprocess.run(['tesseract',str(observation),'stdout','--psm','10','-c','tessedit_char_whitelist=0123456789'],text=True,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=True).stdout.strip()
 flow.report.setdefault('badge_reads',[]).append(value)
 return value
def main():
 output=Path(os.environ.get('SCORIA_HEADER_OUTPUT',ROOT/'rust/visual/native/header-smoke'));output.mkdir(parents=True,exist_ok=True)
 report={'checks':[],'frames':{},'error':None}
 try:
  with Capture(Path(os.environ.get('SCORIA_HEADER_BINARY',ROOT/'rust/app/target/debug/scoria')),output,software=True)as ui:
   report['binary_sha256']=ui.binary_sha256
   for theme in ['basalt','dark','light']:
    path=profile(ui,'header-'+theme);f=state.Flow(ui,report,'header-'+theme)
    f.process,f.window,f.log,f.profile=ui.open(theme,'empty',path)
    try:
     f.close();empty=ui.temporary/('empty-'+theme);(empty/'store').mkdir(parents=True);(empty/'store/native-preferences.json').write_text(json.dumps({'nativeWorkspaceMode':'ghost'}));(empty/'size.json').write_text(json.dumps({'choice':1}))
     f.process,f.window,f.log,f.profile=ui.open(theme,'empty',empty)
     report['frames'][theme+'-empty']=f.shot('empty');f.close()
     f.process,f.window,f.log,f.profile=ui.open(theme,'empty',path)
     controls.click_word(f,'Header',max_x=240);f.expect_text('Owned header answer','Header row opens its original owner')
     report['frames'][theme+'-notes']=f.shot('notes')
     if theme=='basalt':
      bounds=yellow(output/report['frames'][theme+'-notes']);report['notes_bounds']=bounds
      f.check('Notes uses Source yellow glass at actual main y=11',bounds is not None and 10<=bounds[1]<=12 and 298<=bounds[0]<=302)
      f.check('The owner badge reads the two unfinished notes',badge(f)=='2')
      f.click(328,26);f.expect_text('First unfinished note','Notes header opens its actual owner shelf');f.keys('Escape')
      controls.click_word(f,'Other',max_x=240);f.check('Changing chat replaces the badge cache with that owner count',badge(f)=='5')
      controls.click_word(f,'Protected',max_x=240);f.expect_text('Unlock chat','Protected row retains its real unlock gate')
      f.keys('Escape');f.check('Locked selection exposes no stale Notes badge',yellow(output/f.shot('locked'))is None)
      controls.click_word(f,'Header',max_x=240)
      point=controls.word_point(f,'Header',max_x=240)
      state.capture.run(['xdotool','mousemove','--window',f.window,str(point[0]),str(point[1]),'click','3'],ui.env)
      f.expect_text('Pin or unpin','Sidebar right-click retains the chat action menu');f.keys('Escape')
      f.keys('shift+F10');f.expect_text('Pin or unpin','Focused sidebar keyboard context opens the same owner menu');f.keys('Escape')
      steps=0
      for steps in range(1,41):
       f.keys('shift+Tab','Home')
       f.shot('keyboard-step-'+str(steps))
       if state.read(path/'store/native-preferences.json').get('nativeWorkspaceMode')=='chat':break
      report['workspace_keyboard_steps']=steps
      f.check('Keyboard navigation reaches and activates the real workspace tab',state.read(path/'store/native-preferences.json').get('nativeWorkspaceMode')=='chat')
      def focus_pixel(name,x):
       file=output/f.shot(name)
       with Image.open(file)as image:return image.convert('RGB').getpixel((x,13))[0]
      chat_before=focus_pixel('keyboard-chat',70)
      f.keys('Tab');next_scoria=focus_pixel('keyboard-next',120)
      f.keys('shift+Tab');chat_after=focus_pixel('keyboard-previous',70)
      f.check('Real Tab and Shift+Tab move between the supplied workspace focus handles',min(chat_before,next_scoria,chat_after)>80)
      f.keys('End');f.check('End selects Scoria and retains tab focus for keyboard navigation',state.read(path/'store/native-preferences.json').get('nativeWorkspaceMode')=='ghost')
      keyboard_ring=focus_pixel('keyboard-focus-visible',120);f.click(125,26);pointer_ring=focus_pixel('pointer-focus',120)
      f.check('Focus-visible follows keyboard input and disappears after a pointer click',keyboard_ring>pointer_ring+30)
      f.click(270,26);f.check('Sidebar click collapses its actual list','Header owner'not in f.ocr('sidebar-collapsed'))
      f.keys('space');f.check('Space activates the focused header exactly once','Header owner'in f.ocr('sidebar-keyboard-restored'))
      controls.click_word(f,'Chat',max_x=150);f.check('Chat tab uses the app-owned workspace controller',state.read(path/'store/native-preferences.json').get('nativeWorkspaceMode')=='chat')
      report['frames']['chat']=f.shot('chat');controls.click_word(f,'Scoria',max_x=160)
      state.capture.run(['xdotool','windowsize',f.window,'660','840'],ui.env);ui.expected_size=(660,840);time.sleep(.5)
      report['frames']['narrow']=f.shot('narrow')
      f.click(38,26);f.expect_text('Header owner','Narrow toggle opens the actual sidebar over its owner chat')
      report['frames']['peek']=f.shot('peek')
      f.click(500,360);f.check('Outside press closes the narrow sidebar','Header owner'not in f.ocr('peek-outside'))
      f.click(38,26);f.keys('Escape');f.check('Escape closes the narrow sidebar','Header owner'not in f.ocr('peek-escape'))
      ui.expected_size=(1280,840)
      state.capture.run(['xdotool','windowsize',f.window,'1280','840'],ui.env);time.sleep(.4)
      point=controls.word_point(f,'Header',max_x=240)
      state.capture.run(['xdotool','mousemove','--window',f.window,str(point[0]),str(point[1]),'click','3'],ui.env)
      controls.click_word(f,'password');phrase='owned notes badge phrase'
      f.text(phrase);f.keys('Return');f.text(phrase);controls.click_word(f,'Lock',last=True)
      state.wait(lambda:'lock'in state.read(path/'store/index.json')['chats'][0],'Owned protection transaction did not publish')
      f.expect_text('Unlock chat','Setting a real password clears the displayed owner')
      report['frames']['encrypted-locked']=f.shot('encrypted-locked')
      f.check('A genuinely encrypted chat exposes no old notes count',yellow(output/report['frames']['encrypted-locked'])is None and 'sealed'in state.read(path/'store/notes/header-owner.json'))
      f.replace(600,435,phrase);f.keys('Return');state.wait(lambda:yellow(output/f.shot('unlock-ready'))is not None,'The real protected owner did not finish unlocking')
      f.expect_text('Owned header answer','The real protected owner unlocks')
      f.check('Unlock reloads the notes badge through its actual owner key',badge(f)=='2')
      controls.click_word(f,'Chat',max_x=150);controls.click_word(f,'Scoria',max_x=160)
      f.expect_text('Unlock chat','Returning to a protected workspace keeps its unlock gate')
      report['frames']['workspace-locked']=f.shot('workspace-locked')
      f.check('Workspace navigation revokes the protected badge before reopening',yellow(output/report['frames']['workspace-locked'])is None)
      f.replace(600,435,phrase);f.keys('Return');state.wait(lambda:yellow(output/f.shot('workspace-unlocked'))is not None,'Protected workspace did not finish reopening')
    finally:f.close()
   for zoom in[.8,1.25,2.]:
    ui.window_size=(round(1280*zoom),round(840*zoom));ui.expected_size=ui.window_size
    path=profile(ui,'zoom-'+str(zoom));(path/'size.json').write_text(json.dumps({'choice':zoom}))
    f=state.Flow(ui,report,'header-size-'+str(zoom)).start('empty',path)
    try:
     controls.click_word(f,'Header',max_x=round(240*zoom));f.click(round(328*zoom),round(26*zoom))
     f.expect_text('First unfinished note','Size '+str(zoom)+': actual Notes hit-testing follows zoom');f.keys('Escape')
     state.capture.run(['xdotool','mousemove','--window',f.window,str(round(174*zoom)),str(round(26*zoom))],ui.env);time.sleep(.7)
     before=output/f.shot('hover');state.capture.run(['xdotool','mousedown','1'],ui.env);time.sleep(.15)
     held=output/f.shot('held')
     report['frames']['size-'+str(zoom)+'-held']=held.name
     rect=tuple(round(v*zoom)for v in(158,10,190,42))
     with Image.open(before)as a,Image.open(held)as b:changed=a.crop(rect).tobytes()!=b.crop(rect).tobytes()
     f.check('Size '+str(zoom)+': held icon visibly uses the Source press motion',changed)
     state.capture.run(['xdotool','mousemove','--window',f.window,str(round(500*zoom)),str(round(450*zoom)),'mouseup','1'],ui.env);time.sleep(.35)
     f.check('Size '+str(zoom)+': release outside does not activate New chat','Header owner'in f.ocr('released-outside'))
     report['frames']['size-'+str(zoom)]=f.shot('settled')
    finally:f.close()
 except BaseException as error:report['error']=repr(error);raise
 finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
