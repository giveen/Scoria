#!/usr/bin/env python3
"""Covered native Edit/Regenerate coordinates must never activate the transcript."""
import importlib.util,json,threading
from http.server import ThreadingHTTPServer
from pathlib import Path
spec=importlib.util.spec_from_file_location('message_edit_smoke',Path(__file__).with_name('smoke-native-message-edit.py'))
edit=importlib.util.module_from_spec(spec);spec.loader.exec_module(edit)
output=edit.ROOT/'rust/visual/native/message-edit-smoke/occlusion-regression';output.mkdir(parents=True,exist_ok=True)
report={'checks':[],'error':None};edit.Peer.gate.set();server=ThreadingHTTPServer(('127.0.0.1',0),edit.Peer);threading.Thread(target=server.serve_forever,daemon=True).start()
try:
    with edit.state.capture.NativeCapture(edit.ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
        report['binary_sha256']=ui.binary_sha256;edit.occlusion_controls(ui,report,server)
except BaseException as error:report['error']=repr(error);raise
finally:server.shutdown();(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
