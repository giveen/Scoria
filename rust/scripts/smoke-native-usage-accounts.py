#!/usr/bin/env python3
"""Account widgets in the explicit disposable visual fixture; transport tests are separate."""
import importlib.util,json,time
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location("usage_accounts_controls",Path(__file__).with_name("smoke-native-controls.py"))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls)
state=controls.state
def main():
    output=ROOT/"rust/visual/native/usage-accounts-smoke";output.mkdir(parents=True,exist_ok=True)
    report={"checks":[],"error":None,"mode":"Public rust/fixtures/accounts.json via explicit --fixture; no real accounts, credentials or vendor requests. Native HTTP and stale-query controller tests are separate."}
    try:
        with state.capture.NativeCapture(ROOT/"rust/app/target/debug/scoria",output,software=True) as ui:
            report["binary_sha256"]=ui.binary_sha256
            f=state.Flow(ui,report,"usage-accounts").start("usage-accounts")
            def find(text):
                for _ in range(25):
                    if text.casefold() in f.ocr().casefold():return
                    state.capture.run(["xdotool","mousemove","--window",f.window,"950","650","click","--repeat","2","--delay","30","5"],ui.env);time.sleep(.2)
                raise AssertionError(f"Public account fixture not visible: {text}")
            try:
                f.expect_text("70%","ChatGPT account window is visible with its reported percentage")
                f.expect_text("Unlimited credits","ChatGPT unlimited-credit state renders")
                f.shot("top")
                for provider,text,name in [
                    ("openai","USD 7.50","OpenAI available grants"),
                    ("anthropic","USD 4.00","Anthropic thirty-day costs"),
                    ("deepseek","CNY 56.78","DeepSeek multiple-currency balance"),
                    ("openrouter","USD 9.25","OpenRouter remaining key allowance"),
                    ("opencode-go","12%","OpenCode Go allowance percentage"),
                    ("copilot","Premium requests","Copilot optional premium allowance"),
                    ("antigravity","Gemini Models","Antigravity CLI allowance rows"),
                ]:
                    find(text);f.check(name+" renders from the public provider result fixture",True);f.shot(provider)
                f.keys("Escape")
                f.check("Account widgets close with Escape","Tokens sent to the models" not in f.ocr("closed"))
                f.click(210,808)
                state.capture.run(["xdotool","mousemove","--window",f.window,"950","400","click","--repeat","40","--delay","20","4"],ui.env);time.sleep(.3)
                find("Refresh");controls.click_word(f,"Refresh")
                f.expect_text("70%","Manual refresh repaints the explicit fixture without starting a provider")
                f.shot("refreshed")
            finally:f.close()
    except BaseException as error:report["error"]=repr(error);raise
    finally:(output/"report.json").write_text(json.dumps(report,indent=2)+"\n")
if __name__=="__main__":main()
