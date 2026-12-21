#!/usr/bin/env python3
"""Persisted original ledger, real request counting and month navigation on private X11."""
from datetime import date,timedelta
import importlib.util
import json
from pathlib import Path
import threading
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location("usage_controls",Path(__file__).with_name("smoke-native-controls.py"))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls)
state=controls.state
class Peer(BaseHTTPRequestHandler):
    calls=0
    def log_message(self,*_):pass
    def do_POST(self):
        self.rfile.read(int(self.headers["Content-Length"]));type(self).calls+=1
        body=json.dumps({"choices":[{"message":{"content":"USAGE_REPLY_SENTINEL"},"finish_reason":"stop"}],"usage":{"prompt_tokens":33,"completion_tokens":17,"total_tokens":50,"cached_tokens":9}}).encode()
        self.send_response(200);self.send_header("Content-Type","application/json");self.send_header("Content-Length",str(len(body)));self.end_headers();self.wfile.write(body)
def fixture():
    today=date.today()
    return {"version":1,"since":int(__import__("time").time()*1000)-40*86400000,"days":{
        str(today):{"custom|alpha":[700,350,0,300,1],"custom|beta":[100,0,0,100,1]},
        str(today-timedelta(days=6)):{"custom|alpha":[300,0,0,200,1]},
        str(today-timedelta(days=29)):{"custom|alpha":[50,0,0,50,1]},
        str(today-timedelta(days=40)):{"custom|beta":[40,0,0,60,1]}
    },"names":{"custom|alpha":"Usage Alpha","custom|beta":"Usage Beta"},"rates":{},"unknown":"PRESERVE_USAGE_METADATA"}
def main():
    output=ROOT/"rust/visual/native/usage-smoke";output.mkdir(parents=True,exist_ok=True)
    report={"checks":[],"error":None};server=ThreadingHTTPServer(("127.0.0.1",0),Peer)
    threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with state.capture.NativeCapture(ROOT/"rust/app/target/debug/scoria",output,software=True) as ui:
            report["binary_sha256"]=ui.binary_sha256
            profile=ui.temporary/"profile";store=profile/"store";(store/"providers").mkdir(parents=True)
            (profile/"quick.json").write_text('{"on":false}');(profile/"awake.json").write_text('{"on":false}');(profile/"notify.json").write_text('{"on":false,"sound":false}')
            (store/"native-preferences.json").write_text(json.dumps({"provider":"custom","model":"owned-usage","mode":"ask"}))
            (store/"providers/custom.json").write_text(json.dumps({"id":"custom","name":"Owned usage peer","kind":"openai","base_url":f"http://127.0.0.1:{server.server_port}","model":"owned-usage"}))
            data=fixture();ledger=store/"usage.json";ledger.write_text(json.dumps(data));before=ledger.read_bytes()
            (output/"public-usage-fixture.json").write_text(json.dumps(data,indent=2)+"\n")
            f=state.Flow(ui,report,"usage").start("settings-usage",profile)
            try:
                for value in ["1200","1700","1800","1900"]:f.expect_text(value,f"Original ledger period includes {value} tokens")
                f.expect_text("Usage Alpha","Model names load from the original persisted ledger")
                f.check("Opening Usage makes no provider request and does not rewrite the ledger",Peer.calls==0 and ledger.read_bytes()==before)
                initial=output/f.shot("original-ledger-periods-models")
                controls.click_word(f,"Earlier");current=output/f.shot("current-month")
                controls.click_word(f,"Earlier");previous=output/f.shot("previous-month")
                f.check("Earlier month controls render different calendar scopes",len({initial.read_bytes(),current.read_bytes(),previous.read_bytes()})==3)
                controls.click_word(f,"Later");controls.click_word(f,"Later")
                f.click(981,134);f.shot("closed-settings");f.click(650,482);f.text("Count this owned request");f.shot("request-ready");f.keys("Return")
                f.expect_text("USAGE_REPLY_SENTINEL","The real native provider reply completes")
                state.wait(lambda:"custom|owned-usage" in state.read(ledger)["days"][str(date.today())],"Completed request did not persist usage")
                saved=state.read(ledger);row=saved["days"][str(date.today())]["custom|owned-usage"]
                f.check("One real provider request records input cache output and request count once",row==[33,9,0,17,1] and Peer.calls==1)
                f.check("Recording preserves old model rows and unknown metadata",saved["unknown"]==data["unknown"] and saved["days"][str(date.today())]["custom|alpha"]==data["days"][str(date.today())]["custom|alpha"])
                f.close();f.start("settings-usage",profile)
                f.expect_text("1950","Usage survives restart and includes exactly the new 50 tokens")
                f.shot("restart-counted-request")
                f.keys("Escape")
                f.check("Escape closes Usage and restores the conversation","Tokens sent to the models" not in f.ocr("escape-closed"))
                report["saved_usage"]=state.read(ledger)
            finally:f.close()
    except BaseException as error:report["error"]=repr(error);raise
    finally:
        server.shutdown();(output/"report.json").write_text(json.dumps(report,indent=2)+"\n")
if __name__=="__main__":main()
