#!/usr/bin/env python3
"""Observe About actions on a private desktop; intercept every external opener."""
import importlib.util
import json
import os
from pathlib import Path
import time

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('about_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls)
state=controls.state

def main():
    output=ROOT/'rust/visual/native/about-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None}
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            tools=ui.temporary/'openers';tools.mkdir()
            events=ui.temporary/'open-events.jsonl'
            shim='#!/usr/bin/env python3\nimport json,os,sys\nwith open(os.environ["SCORIA_ABOUT_OPEN_LOG"],"a") as output: output.write(json.dumps(sys.argv)+"\\n")\n'
            for name in ['xdg-open','gio','gnome-open','kde-open','kde-open5','kde-open6','exo-open','MUST_NOT_EXECUTE']:
                target=tools/name;target.write_text(shim);target.chmod(0o755)
            ui.env['PATH']=str(tools)+os.pathsep+ui.env.get('PATH','')
            ui.env['SCORIA_ABOUT_OPEN_LOG']=str(events)
            def opened():
                return [json.loads(line) for line in events.read_text().splitlines()] if events.exists() else []
            profile=ui.temporary/'about-profile';(profile/'store').mkdir(parents=True)
            for name in ['quick','awake','notify']:(profile/(name+'.json')).write_text('{"on":false}')
            # These records cannot execute; the About page must only count them.
            (profile/'store/native-mcp.json').write_text(json.dumps([{'id':'about-one','name':'Owned inert one','enabled':False,'transport':'stdio','command':'MUST_NOT_EXECUTE'}, {'id':'about-two','name':'Owned inert two','enabled':False,'transport':'stdio','command':'MUST_NOT_EXECUTE'}]))
            flow=state.Flow(ui,report,'about').start('settings-about',profile)
            try:
                text=flow.expect_text('GPUI','About shows the actual native engine')
                flow.check('About shows version, operating system and source action cards',all(word.casefold() in text.casefold() for word in ['Version 1.6.2','Linux','Your data','Source code','Report a problem','Support the project']))
                flow.shot('initial')
                controls.click_word(flow,'Copy',min_x=430)
                copied=flow.ocr('copied')
                flow.check('Copy action shows temporary translated confirmation','Copied' in copied)
                flow.expect_text('Copy details','Copy label returns after the source timeout')
                # Reuse the native input's real clipboard-paste path; no external clipboard utility is required.
                controls.click_word(flow,'General',min_x=260)
                flow.click(600,540);flow.keys('ctrl+v')
                context=profile/'store/context.json'
                state.wait(lambda:context.exists() and 'GPUI' in state.read(context).get('instructions',''),'Diagnostics did not paste from the real private clipboard')
                details=state.read(context)['instructions'];report['diagnostics']=details
                flow.check('Copied diagnostics contain native identity, language and inert MCP counts',details.startswith('Scoria 1.6.2 beta\nLinux (') and 'GPUI 0.3.0' in details and 'Language: en' in details and 'MCP servers: 0/2 connected' in details)
                flow.check('Diagnostics omit command payloads and server names','MUST_NOT_EXECUTE' not in details and 'Owned inert' not in details)
                # The General hint also contains "about"; click the observed navigation row.
                flow.click(320,518)
                flow.expect_text('Source code','About navigation returns to the action cards')
                flow.check('About status does not start disabled MCP commands',not opened())
                index=profile/'store/index.json';initial_index=index.read_bytes() if index.exists() else None
                links=[('new','https://github.com/giveen/Scoria/releases'),('Source','https://github.com/giveen/Scoria'),('Report','https://github.com/giveen/Scoria/issues/new'),('Support','https://github.com/sponsors/ANDRETRIPOL')]
                for word,url in links:
                    before=len(opened());controls.click_word(flow,word,min_x=430)
                    state.wait(lambda:len(opened())>before,'External link was not dispatched to the owned opener')
                    flow.check('Source '+word+' link dispatches the original target',url in opened()[-1])
                # Clicking a card gives it focus, as an HTML anchor does.
                before=len(opened());flow.keys('Return')
                state.wait(lambda:len(opened())>before,'Focused About link did not activate with Enter')
                report['keyboard_observation']={'count_before':before,'events_after':opened(),'index_unchanged':(index.read_bytes() if index.exists() else None)==initial_index}
                flow.check('Focused link Enter activates once without sending a conversation',len(opened())==before+1 and links[-1][1] in opened()[-1] and (index.read_bytes() if index.exists() else None)==initial_index)
                before=len(opened());controls.click_word(flow,'folder',min_x=430)
                home=Path(ui.env['SCORIA_CHATS_HOME'])
                state.wait(lambda:len(opened())>before,'Chats folder was not dispatched to the owned opener')
                flow.check('Folder action creates and opens the app-owned chats home',home.is_dir() and str(home) in opened()[-1])
                flow.check('About actions preserve the disabled MCP records',len(state.read(profile/'store/native-mcp.json'))==2)
                flow.shot('actions-completed')
            finally:flow.close()
            frames=[]
            for theme in ['basalt','dark','light']:
                item=ui.capture(theme,'settings-about')
                frames.append(item)
                flow.check(theme+' About frame captured',bool(item.get('file')))
            (output/'capture-report.json').write_text(json.dumps({'source':'real GPUI native X11 window','binary_sha256':ui.binary_sha256,'captures':frames,'missing':[]},indent=2)+'\n')
            report['limits']='Private X11 clipboard and executable opener shims; no real browser/network or desktop folder service. Windows/macOS GUI runtime remains separate.'
    except Exception as error:
        report['error']=str(error)
        raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')

if __name__=='__main__':main()
