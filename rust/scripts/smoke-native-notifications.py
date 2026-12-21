#!/usr/bin/env python3
"""Real native turns/settings -> private desktop notifications, actions, badges and sound process."""
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import threading
import time
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer

ROOT=Path(__file__).resolve().parents[2]


def module(name,filename):
    spec=importlib.util.spec_from_file_location(name,Path(__file__).with_name(filename))
    result=importlib.util.module_from_spec(spec);spec.loader.exec_module(result);return result


a=module('notify_attachments','smoke-native-attachments.py')
c=module('notify_controls','smoke-native-controls.py')


def read(path,default=None):
    try:return json.loads(path.read_text())
    except FileNotFoundError:return default


class Peer(BaseHTTPRequestHandler):
    requests=[]
    gate=threading.Event()
    def log_message(self,*_):pass
    def do_POST(self):
        body=json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        self.requests.append(body)
        index=len(self.requests)
        if index>1:self.gate.wait(20)
        text='Visible **answer**' if index==1 else f'Background **answer {index}**\n```hidden code```'
        last_user=next((message.get('content','') for message in reversed(body['messages']) if message['role']=='user'),'')
        if last_user=='Permission notification fixture' and not any(message['role']=='tool' for message in body['messages']):
            message={'content':'','tool_calls':[{'id':'notify-write','type':'function','function':{'name':'write_file','arguments':json.dumps({'path':'notify-approval.txt','content':'Must wait for explicit approval'})}}]};finish='tool_calls'
        else:message={'content':text};finish='stop'
        reply=json.dumps({'choices':[{'message':message,'finish_reason':finish}]}).encode()
        self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(reply)));self.end_headers();self.wfile.write(reply)


def main():
    output=ROOT/'rust/visual/native/notifications-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None,'isolation':'Private session bus, fake desktop notification service and a sound-process fixture; no host notification or sound'}
    peer=ThreadingHTTPServer(('127.0.0.1',0),Peer);threading.Thread(target=peer.serve_forever,daemon=True).start()
    try:
        with a.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256;f=a.Smoke(ui,report)
            try:
                f.isolate_portals();events=ui.temporary/'notifications.json';control=ui.temporary/'notification-action.json'
                f.child([str(ROOT/'rust/app/target/debug/examples/notification-fixture'),ui.env['DBUS_SESSION_BUS_ADDRESS'],str(events),str(control)],'notification-fixture.log')
                a.wait(lambda:events.exists(),'Private notification server did not start')
                sounds=ui.temporary/'sounds.jsonl';helpers=ui.temporary/'helpers';helpers.mkdir()
                player=helpers/'ffplay'
                player.write_text('#!/usr/bin/python3\nimport hashlib,json,sys\nfrom pathlib import Path\ndata=sys.stdin.buffer.read()\nwith Path('+repr(str(sounds))+').open("a") as output: output.write(json.dumps({"args":sys.argv[1:],"sha256":hashlib.sha256(data).hexdigest()})+"\\n")\n')
                player.chmod(0o700);ui.env['PATH']=str(helpers)+os.pathsep+ui.env['PATH']
                profile=ui.temporary/'profile';store=profile/'store';(store/'providers').mkdir(parents=True)
                workspace=ui.temporary/'workspace';workspace.mkdir()
                (store/'native-preferences.json').write_text(json.dumps({'provider':'custom','model':'notify-fixture','mode':'ask','workspace':str(workspace)}))
                (store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Notification mock','kind':'openai','base_url':f'http://127.0.0.1:{peer.server_port}','model':'notify-fixture'}))
                f.start(profile)
                f.click(650,482);f.text('Visible notification fixture');f.key('Return')
                a.wait(lambda:any('Visible **answer**' in path.read_text() for path in (store/'chats').glob('*.json')),'Viewed reply was not saved')
                time.sleep(.4)
                f.check('A reply in the focused visible chat produces no desktop notification',not read(events)['notes'])
                chat=read(store/'index.json')['chats'][0]['id']
                f.child(['xmessage','-title','SCORIA_NOTIFY_AWAY','-buttons','OK:0','Another isolated local window'],'away-window.log')
                away=''
                def find_away():
                    nonlocal away
                    result=a.capture.run(['xdotool','search','--onlyvisible','--name','^SCORIA_NOTIFY_AWAY$'],ui.env,check=False)
                    if result.returncode==0 and result.stdout.strip():away=result.stdout.strip().splitlines()[-1];return True
                    return False
                a.wait(find_away,'Second isolated window did not appear')

                def focus(window):
                    a.capture.run(['xdotool','windowfocus','--sync',window],ui.env);time.sleep(.25)

                def send_away(text,await_answer=True):
                    focus(f.window);Peer.gate.clear();before=len(Peer.requests)
                    f.click(650,752);f.text(text);f.key('Return')
                    a.wait(lambda:len(Peer.requests)>before,'Background turn did not reach model')
                    focus(away);Peer.gate.set()
                    if await_answer:a.wait(lambda:any(f'Background **answer {len(Peer.requests)}**' in path.read_text() for path in (store/'chats').glob('*.json')),'Background reply was not saved')

                send_away('Background notification fixture')
                a.wait(lambda:len(read(events)['notes'])==1,'Background reply did not notify')
                note=read(events)['notes'][0]
                f.check('Background completion reaches the desktop server with plain text and silent OS delivery',note['app_name']=='Scoria' and note['body']=='Background answer 2' and note['suppress_sound'] and note['actions']==['default','Open'])
                a.wait(lambda:any(badge['count']==1 and badge['visible'] for badge in read(events)['badges']),'Unread badge did not reach launcher protocol')
                f.check('Unseen reply count reaches the launcher badge protocol',True)
                a.wait(lambda:sounds.exists(),'Notification did not start its sound process')
                played=[json.loads(line) for line in sounds.read_text().splitlines()]
                f.check('Sound playback receives the original reply MP3 at the original volume',played[0]['sha256']==hashlib.sha256((ROOT/'sounds/reply.mp3').read_bytes()).hexdigest() and played[0]['args']==['-nodisp','-autoexit','-loglevel','quiet','-volume','70','-i','pipe:0'])
                focus(f.window);f.key('ctrl+n');f.shot('new-chat-before-notification-click')
                focus(away);control.write_text(json.dumps({'id':note['id']}))
                a.wait(lambda:'Background answer' in f.ocr(),'Notification click did not reopen its originating chat')
                f.check('Desktop notification action reopens the originating saved chat',True)
                focus(f.window)
                a.wait(lambda:read(events)['badges'][-1]['count']==0,'Looking at the chat did not clear the badge')
                f.check('Returning to a chat clears its unread badge',True)
                f.shot('opened-from-desktop-notification')
                f.click(70,808);c.click_word(f,'Notifications');time.sleep(.6);f.shot('notification-settings-on')
                sound_count=len(sounds.read_text().splitlines());c.click_word(f,'Listen')
                a.wait(lambda:len(sounds.read_text().splitlines())>sound_count,'Listen button did not play the notification sound')
                f.check('Physical Listen button starts the native sound process',True)

                def toggle(word,last=False):
                    _,y=c.click_word(f,word,last=last,min_x=430);f.click(980,y)

                toggle('Sound')
                a.wait(lambda:read(profile/'notify.json',{}).get('sound') is False,'Sound setting did not persist')
                f.check('Native sound switch saves the original profile notify.json',read(profile/'notify.json')=={'on':True,'sound':False})
                f.shot('notification-settings-sound-off');f.key('Escape')
                sound_count=len(sounds.read_text().splitlines());send_away('Silent background fixture')
                a.wait(lambda:len(read(events)['notes'])==2,'Silent background turn did not notify')
                time.sleep(.4)
                f.check('Sound Off keeps desktop notifications and suppresses the sound process',len(sounds.read_text().splitlines())==sound_count and read(events)['notes'][-1]['suppress_sound'])
                send_away('Permission notification fixture',await_answer=False)
                a.wait(lambda:len(read(events)['notes'])==3,'Background permission request did not notify')
                approval_note=read(events)['notes'][-1]
                f.check('Background permission request notifies without executing the effect',approval_note['body'].startswith('Waiting for your OK:') and not (workspace/'notify-approval.txt').exists())
                control.write_text(json.dumps({'id':approval_note['id']}));focus(f.window)
                c.click_word(f,'Decline')
                a.wait(lambda:len(Peer.requests)==5,'Declined tool result did not resume the model')
                a.wait(lambda:any('Background **answer 5**' in path.read_text() for path in (store/'chats').glob('*.json')),'Resumed answer did not save')
                f.check('Opening a permission notification preserves explicit approval and denial',not (workspace/'notify-approval.txt').exists())
                focus(f.window);f.click(70,808);c.click_word(f,'Notifications')
                toggle('Notifications',last=True)
                a.wait(lambda:read(profile/'notify.json',{}).get('on') is False,'Notifications Off did not save')
                f.shot('notification-settings-off');f.key('Escape');send_away('Disabled background fixture')
                time.sleep(.5)
                f.check('Notifications Off suppresses desktop delivery and sound',len(read(events)['notes'])==3 and len(sounds.read_text().splitlines())==sound_count)
                focus(f.window);f.restart(profile);f.click(70,808);c.click_word(f,'Notifications')
                f.check('Notification preferences survive restart',read(profile/'notify.json')=={'on':False,'sound':False})
                f.shot('notification-settings-after-restart')
                report['desktop_events']=read(events)
            finally:Peer.gate.set();f.cleanup()
    except BaseException as error:report['error']=repr(error);raise
    finally:peer.shutdown();(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')


if __name__=='__main__':main()
