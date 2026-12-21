#!/usr/bin/env python3
"""Real native duplicate launch, hidden-root activation and crash recovery on private X11."""
import importlib.util
import json
from pathlib import Path
import subprocess

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location("instance_state",Path(__file__).with_name("smoke-native-state.py"))
state=importlib.util.module_from_spec(spec);spec.loader.exec_module(state)

def main():
    output=ROOT/"rust/visual/native/instance-smoke";output.mkdir(parents=True,exist_ok=True)
    report={"checks":[],"error":None}
    try:
        with state.capture.NativeCapture(ROOT/"rust/app/target/debug/scoria",output,software=True) as ui:
            report["binary_sha256"]=ui.binary_sha256
            profile=ui.temporary/"profile";profile.mkdir()
            (profile/"awake.json").write_text('{"on":false,"lid":false}')
            (profile/"notify.json").write_text('{"on":false,"sound":false}')
            (profile/"quick.json").write_text('{"on":true,"shortcut":"Ctrl+Alt+Q"}')
            f=state.Flow(ui,report,"instance").start("empty",profile)
            other=None
            def launch(path,**kwargs):
                return subprocess.run([str(ui.binary),"--profile",str(path)],env=ui.env,
                    stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,timeout=8,**kwargs)
            def mapped():
                result=state.capture.run(["xwininfo","-id",f.window],ui.env,check=False)
                return result.returncode==0 and "Map State: IsViewable" in result.stdout
            def rendered():
                try:
                    f.shot("restored-ready");return True
                except RuntimeError as error:
                    if "Native window is blank" not in str(error):raise
                    return False
            try:
                f.click(650,482);f.text("INSTANCE_DRAFT_SENTINEL")
                second=launch(profile)
                f.check("A duplicate launch exits successfully without creating another writer",second.returncode==0 and f.process.poll() is None)
                f.expect_text("INSTANCE_DRAFT_SENTINEL","Duplicate activation preserves the original composer")
                f.shot("duplicate-preserves-draft")
                # A real WM_DELETE request exercises close-to-tray ownership. xdotool
                # windowclose destroys the X window directly and is not a close request.
                state.capture.run([str(ROOT/"rust/app/target/debug/examples/x11-close-request"),f.window],ui.env)
                state.wait(lambda:not mapped(),"Quick-enabled root did not hide")
                f.check("The active shortcut keeps the same hidden root alive",f.process.poll() is None)
                second=launch(profile)
                state.wait(mapped,"Duplicate launch did not reveal the existing hidden root")
                state.wait(rendered,"Activated root did not render its restored frame")
                f.check("Second-instance activation remaps the original X11 window",second.returncode==0)
                f.expect_text("INSTANCE_DRAFT_SENTINEL","Hidden-root activation retains the original composer")
                f.shot("duplicate-reveals-hidden-root")
                otherprofile=ui.temporary/"other"
                other=ui.open("basalt","empty",otherprofile)
                f.check("A different explicit profile can run independently",other[0].poll() is None and f.process.poll() is None)
                ui.close(*other[:3]);other=None
                # Kill only this capture's child, leaving the endpoint stale.
                f.process.kill();f.process.wait(timeout=4)
                f.close();f.start("empty",profile)
                f.check("A crashed owner releases its OS lock and the profile restarts",f.process.poll() is None)
                f.shot("restart-after-crash")
            finally:
                if other:ui.close(*other[:3])
                f.close()
    except BaseException as error:
        report["error"]=repr(error);raise
    finally:
        (output/"report.json").write_text(json.dumps(report,indent=2)+"\n")

if __name__=="__main__":main()
