#!/usr/bin/env python3
"""Exercise native MCP forms against a disposable local MCP server."""
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import threading
import time

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location("mcp_controls",Path(__file__).with_name("smoke-native-controls.py"))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls)
state=controls.state

def point(flow,word):
    return controls.word_point(flow,word,min_x=430)

def field(flow,word,text):
    x,y=point(flow,word);flow.replace(x+60,y+30,text)

def scroll(flow,direction,count):
    state.capture.run(["xdotool","mousemove","--window",flow.window,"1008","650","click","--repeat",str(count),"--delay","15","5" if direction=="down" else "4"],flow.ui.env)
    time.sleep(.4)

def main():
    output=Path(os.environ.get("SCORIA_MCP_OUTPUT",ROOT/"rust/visual/native/mcp-settings-smoke"));output.mkdir(parents=True,exist_ok=True)
    report={"checks":[],"error":None}
    try:
        with state.capture.NativeCapture(Path(os.environ.get("SCORIA_MCP_BINARY",ROOT/"rust/app/target/debug/scoria")),output,software=True) as ui:
            report["binary_sha256"]=ui.binary_sha256
            port=ui.temporary/"mcp-port";events=ui.temporary/"mcp-events.jsonl"
            env={**ui.env,"SCORIA_MCP_TEST_LOG":str(events)}
            server_log=(output/"mcp-fixture.log").open("w")
            peer=subprocess.Popen([sys.executable,str(ROOT/"rust/app/tests/fixtures/mcp_server.py"),"--http",str(port)],env=env,stdout=server_log,stderr=subprocess.STDOUT)
            try:
                state.wait(port.exists,"Owned MCP server did not start")
                address="http://127.0.0.1:"+port.read_text()+"/mcp"
                profile=ui.temporary/"profile";store=profile/"store";store.mkdir(parents=True)
                for name in ["quick","awake","notify"]:(profile/(name+".json")).write_text('{"on":false}')
                f=state.Flow(ui,report,"mcp-settings").start("settings-mcp",profile)
                try:
                    f.click(500,219) # Source toolbar .mcp-btn-add: x454..559, y202..236.
                    f.expect_text("Add MCP server","Add toolbar opens the server form")
                    f.shot("stdio-form")
                    scroll(f,"down",6);controls.click_word(f,"Save",min_x=430)
                    f.expect_text("Enter a command","Empty stdio command is rejected before any process starts")
                    f.check("Invalid stdio form writes no configuration",not (store/"native-mcp.json").exists())
                    scroll(f,"up",40);field(f,"Name","Owned MCP form")
                    controls.click_word(f,"HTTP",min_x=430)
                    f.shot("http-form")
                    controls.click_word(f,"Save",min_x=430)
                    f.expect_text("Enter a valid","Empty HTTP URL is rejected before saving or connecting")
                    f.check("Invalid form writes no configuration",not (store/"native-mcp.json").exists())
                    field(f,"URL",address)
                    field(f,"Headers","X-Fixture-Token: mcp-form-fixture")
                    controls.click_word(f,"Save",min_x=430)
                    f.expect_text("Connected","Save & connect initializes the owned HTTP server")
                    config=state.read(store/"native-mcp.json")[0];identifier=config["id"]
                    f.check("Form saves normalized name, transport, URL and header",config["name"]=="Owned MCP form" and config["transport"]=="auto" and config["url"]==address and config["headers"]["X-Fixture-Token"]=="mcp-form-fixture")
                    f.check("Only explicit Save & connect grants the stored server trust",config["trusted"] is True)
                    state.wait(lambda:events.exists() and "mcp-form-fixture" in events.read_text(),"MCP custom header did not reach the private peer")
                    f.shot("connected")
                    controls.click_word(f,"Edit",min_x=430)
                    f.expect_text("Edit MCP server","Existing server can be edited")
                    field(f,"Name","Edited MCP form")
                    controls.click_word(f,"Save",min_x=430)
                    state.wait(lambda:state.read(store/"native-mcp.json")[0]["name"]=="Edited MCP form","Edited MCP name did not persist")
                    f.check("Edit preserves the server identity instead of adding a duplicate",len(state.read(store/"native-mcp.json"))==1 and state.read(store/"native-mcp.json")[0]["id"]==identifier)
                    f.click(500,219);f.text("Cancelled form");scroll(f,"down",6);controls.click_word(f,"Cancel",min_x=430)
                    f.check("Cancel leaves existing configuration unchanged",len(state.read(store/"native-mcp.json"))==1)
                    scroll(f,"up",40);controls.click_word(f,"Import",min_x=430)
                    imported={"servers":{"Disabled CLI":{"command":["python3","-u","never-start-this-fixture.py"],"args":"--name 'two words'","disabled":True,"environment":{"FIXTURE":"only"}}}}
                    f.shot("import-form");f.replace(700,400,json.dumps(imported))
                    controls.click_word(f,"Import",last=True,min_x=430)
                    state.wait(lambda:len(state.read(store/"native-mcp.json",[]))==2,"Source-compatible JSON import did not persist")
                    item=state.read(store/"native-mcp.json")[1]
                    f.check("Import supports aliases, command arrays and quoted arguments",item["args"]==["-u","never-start-this-fixture.py","--name","two words"] and item["env"]=={"FIXTURE":"only"})
                    f.check("Imported disabled commands remain inert and untrusted",item["enabled"] is False and item["trusted"] is False)
                    f.shot("imported")
                    slow_port=ui.temporary/"mcp-slow-port";slow_events=ui.temporary/"mcp-slow-events.jsonl"
                    slow=subprocess.Popen([sys.executable,str(ROOT/"rust/app/tests/fixtures/mcp_server.py"),"--http",str(slow_port)],env={**env,"SCORIA_MCP_TEST_LOG":str(slow_events),"SCORIA_MCP_TEST_INITIALIZE_DELAY":"4"},stdout=server_log,stderr=subprocess.STDOUT)
                    try:
                        state.wait(slow_port.exists,"Delayed owned MCP peer did not start")
                        scroll(f,"up",40);f.click(500,219);f.text("Pending MCP form")
                        controls.click_word(f,"HTTP",min_x=430)
                        field(f,"URL","http://127.0.0.1:"+slow_port.read_text()+"/mcp")
                        controls.click_word(f,"Save",min_x=430)
                        state.wait(lambda:slow_events.exists() and '"initialize"' in slow_events.read_text(),"Delayed connection did not begin")
                        remove_point=controls.click_word(f,"Remove",last=True,min_x=430)
                        f.check("Removing a server requires the original second confirmation",len(state.read(store/"native-mcp.json"))==3)
                        f.click(*remove_point) # Same button position becomes Source's wider "Remove server" confirmation.
                        state.wait(lambda:len(state.read(store/"native-mcp.json"))==2,"Pending server was not removed")
                        time.sleep(4.5)
                        f.check("Removing a connecting server cannot reinsert it on late completion",len(state.read(store/"native-mcp.json"))==2 and "Pending MCP form" not in f.ocr("cancelled-connection"))
                        f.check("Cancelling a connection leaves the independently-owned HTTP service running",slow.poll() is None)
                    finally:slow.terminate();slow.wait(timeout=5)
                finally:f.close()
                report["limits"]="Private loopback MCP only; source visual comparison and remaining transport/discovery settings gaps are separate."
            finally:
                peer.terminate();peer.wait(timeout=5);server_log.close()
    except Exception as error:
        report["error"]=str(error)
        raise
    finally:(output/"report.json").write_text(json.dumps(report,indent=2)+"\n")

if __name__=="__main__":main()
