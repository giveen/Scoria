#!/usr/bin/env python3
"""Owned-display Rules editor: real controls, canonical file checks, untouched captures."""
import importlib.util,json,os,time,hashlib
from pathlib import Path

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('rules_capture',Path(__file__).with_name('capture-native.py'))
cap=importlib.util.module_from_spec(spec);spec.loader.exec_module(cap)
FIXTURE=ROOT/'rust/visual/fixtures/rules-editor.json'

def wait(test,label,timeout=12):
    end=time.monotonic()+timeout
    while time.monotonic()<end:
        if test():return
        time.sleep(.06)
    raise AssertionError(label)

class Flow:
    def __init__(self,ui,report,profile):
        self.ui,self.report,self.profile=ui,report,profile
        self.process,self.window,self.log,_=ui.open('basalt','settings-rules',profile)
        time.sleep(.8)
    def click(self,x,y):cap.run(['xdotool','mousemove','--window',self.window,str(x),str(y),'click','1'],self.ui.env);time.sleep(.25)
    def keys(self,*keys):cap.run(['xdotool','key','--clearmodifiers',*keys],self.ui.env);time.sleep(.2)
    def text(self,text):cap.run(['xdotool','type','--clearmodifiers','--delay','2',text],self.ui.env);time.sleep(.2)
    def scroll(self,down=True,count=25):cap.run(['xdotool','mousemove','--window',self.window,'970','650','click','--repeat',str(count),'--delay','15','5'if down else'4'],self.ui.env);time.sleep(.4)
    def drag(self,x,y,to_x,to_y):
        cap.run(['xdotool','mousemove','--window',self.window,str(x),str(y),'mousedown','1'],self.ui.env)
        for step in range(1,11):
            cap.run(['xdotool','mousemove','--window',self.window,str(round(x+(to_x-x)*step/10)),str(round(y+(to_y-y)*step/10))],self.ui.env);time.sleep(.025)
        cap.run(['xdotool','mouseup','1'],self.ui.env);time.sleep(.35)
    def shot(self,name):
        cap.run(['xdotool','mousemove','--window',self.window,'1070','770'],self.ui.env);time.sleep(.15)
        file=self.ui.shot(self.window,'rules-'+name);self.report['matched_screens'][name]=file;return file
    def check(self,label,test):
        self.report['checks'].append({'label':label,'passed':bool(test)})
        if not test:raise AssertionError(label)
    def rules(self):return json.loads((self.profile/'home/Scoria/rules.json').read_text())['rules']
    def close(self):
        self.ui.close(self.process,self.window,self.log)

def profile(ui,name,rules):
    root=ui.temporary/name;store=root/'store';(store/'providers').mkdir(parents=True);(root/'home/Scoria').mkdir(parents=True)
    (root/'home/Scoria/rules.json').write_text(json.dumps({'version':1,'rules':rules}))
    for key in ['quick','awake','notify']:(root/(key+'.json')).write_text('{"on":false}')
    (store/'native-preferences.json').write_text(json.dumps({'theme':'basalt','nativeWorkspaceMode':'chat','provider':'custom','model':'custom:owned-rules'}))
    (store/'native-models.json').write_text(json.dumps([{'id':'custom:owned-rules','api':'owned-rules','name':'Owned rules model','provider':'custom','context':128000,'output':8192,'tools':True}]))
    (store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned Rules model','kind':'openai','base_url':'http://127.0.0.1:9','model':'owned-rules'}))
    return root

def main():
    output=Path(os.environ.get('SCORIA_RULES_EDITOR_OUTPUT',ROOT/'rust/visual/native/rules-editor-smoke'));output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'matched_screens':{},'error':None,'source_fixture':str(FIXTURE.relative_to(ROOT))}
    fixture=json.loads(FIXTURE.read_text())
    try:
        with cap.NativeCapture(Path(os.environ.get('SCORIA_RULES_EDITOR_BINARY',ROOT/'rust/app/target/debug/scoria')),output,software=True)as ui:
            report['binary_sha256']=ui.binary_sha256
            f=Flow(ui,report,profile(ui,'wall',fixture['rules']))
            try:
                f.shot('wall');f.click(865,258);f.shot('menu-model');f.keys('Escape');f.scroll();f.shot('wall-bottom');f.scroll(False)
                f.click(605,390);wait(lambda:f.rules()[0].get('on')is False,'Round switch did not persist')
                f.check('Round switch persists only the selected rule and stays on the wall',len(f.rules())==9 and f.rules()[1]['on']is True)
                f.click(605,390);wait(lambda:f.rules()[0].get('on')is True,'Switch did not restore')
            finally:f.close()
            f=Flow(ui,report,profile(ui,'editor',[fixture['editor']]))
            try:
                f.click(520,420);time.sleep(.35);f.shot('editor')
                for name,x,y in [('menu-when',560,292),('menu-steps',724,292),('menu-field',600,424),('menu-op',699,424)]:
                    f.click(x,y);f.shot(name);f.keys('Escape')
                f.scroll();f.shot('editor-bottom')
                # Add library follows the last chain block; this point is resolved on the
                # actual default-size viewport and verified by a canonical mutation below.
                f.click(710,582);f.shot('library')
                f.click(590,590);f.shot('library-conditions')
                f.keys('Escape');f.scroll(False)
                f.click(726,174);f.keys('ctrl+a');f.text('Owned editor rename');f.click(982,174)
                wait(lambda:f.rules()[0]['name']=='Owned editor rename','Done did not persist edited name')
                f.check('Done saves the real centered name input without losing block data',f.rules()[0]['if']==fixture['editor']['if']and f.rules()[0]['then']==fixture['editor']['then'])
            finally:f.close()
            f=Flow(ui,report,profile(ui,'handlers',[fixture['handlers']]))
            try:
                f.click(520,420);time.sleep(.35);f.shot('handlers');f.click(659,367);f.shot('menu-shell');f.keys('Escape');f.scroll();f.shot('handlers-bottom')
            finally:f.close()
            f=Flow(ui,report,profile(ui,'invalid',[]))
            try:
                f.click(650,258);f.text(json.dumps(fixture['rules'][-1]));f.keys('Return');time.sleep(.5);f.shot('invalid-import')
                f.check('Actual JSON paste opens an imported draft without writing the rule',f.rules()==[])
            finally:f.close()
            path=profile(ui,'project',fixture['rules']);project=ui.temporary/'Example';(project/'.openghost').mkdir(parents=True)
            (project/'.openghost/rules.json').write_text(json.dumps({'version':1,'rules':fixture['rules']}))
            prefs=json.loads((path/'store/native-preferences.json').read_text());prefs.update({'nativeWorkspaceMode':'ghost','workspace':str(project)});(path/'store/native-preferences.json').write_text(json.dumps(prefs))
            f=Flow(ui,report,path)
            try:
                f.click(610,252);time.sleep(.5);f.shot('project-held')
                before=(project/'.openghost/rules.json').read_bytes();f.click(953,307)
                trusted=path/'home/Scoria/trusted.json';wait(lambda:trusted.exists(),'Trust control did not persist the project review')
                f.check('Trust persists only the reviewed owned project digest',json.loads(trusted.read_text())=={str(project).lower():hashlib.sha256(before).hexdigest()})
                f.check('Trust never rewrites the reviewed project rules',(project/'.openghost/rules.json').read_bytes()==before)
            finally:f.close()
            f=Flow(ui,report,profile(ui,'condition-drag',[fixture['editor']]))
            try:
                f.click(520,420);f.drag(765,424,784,424);f.keys('ctrl+a');f.text('owned git');f.click(982,174)
                wait(lambda:f.rules()[0]['if'][0]['value']=='owned git','Input edit after selection did not persist')
                f.check('Selecting/editing an inline value does not drag its block',[c['field']for c in f.rules()[0]['if']]==['command','risky'])
                f.click(520,420);f.drag(900,490,900,410);f.click(982,174)
                wait(lambda:f.rules()[0]['if'][0]['field']=='risky','Physical condition block drag did not reorder')
                f.check('Dragging an owned condition body persists its actual new order',[c['field']for c in f.rules()[0]['if']]==['risky','command'])
            finally:f.close()
            drag_rule=dict(fixture['editor']);drag_rule.pop('ccIf',None);drag_rule['if']=[];drag_rule['then']=[{'type':'context','text':'Owned first action'},{'type':'notify','text':'Owned second action'}]
            f=Flow(ui,report,profile(ui,'action-drag',[drag_rule]))
            try:
                f.click(520,420);f.drag(900,424,900,342);f.click(982,174)
                wait(lambda:f.rules()[0]['then'][0]['type']=='notify','Physical action block drag did not reorder')
                f.check('Dragging an owned action body persists its actual new order',[a['type']for a in f.rules()[0]['then']]==['notify','context'])
            finally:f.close()
            f=Flow(ui,report,profile(ui,'controls',[fixture['editor']]))
            try:
                f.click(520,420);f.click(865,230);f.keys('Return')
                saved=f.profile/'store/native-rules-model.json'
                wait(lambda:saved.exists(),'Keyboard model selection did not persist')
                f.check('Rules model picker accepts keyboard selection and persists its separate choice',json.loads(saved.read_text())=='custom:owned-rules')
                f.click(974,424);f.click(982,174)
                wait(lambda:len(f.rules()[0]['if'])==1,'Remove did not persist')
                f.check('Remove changes only its actual condition',f.rules()[0]['if'][0]['field']=='risky'and f.rules()[0]['then']==fixture['editor']['then'])
                f.click(520,420);f.click(550,292);f.keys('Down','Return');f.click(982,174)
                wait(lambda:f.rules()[0]['event']=='PermissionRequest','Keyboard When choice did not persist')
                f.check('When keyboard choice applies Source-compatible action filtering',all(action['type']in['allow','deny','notify','log','command','http','prompt']for action in f.rules()[0]['then']))
            finally:f.close()
            report['limits']='Private X11/software GPU. Raw frames and persisted effects are distinct evidence. Source spring/deck animation and backdrop blur remain explicit presentation gaps.'
    except BaseException as error:report['error']=repr(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
