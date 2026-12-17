#[path = "../src/antigravity/helpers.rs"]
mod helpers;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("scoria-agy-helpers-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn actual_original_acp_helpers_and_live_permission_policy_match_native() {
    let fixture = Fixture::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let input = json!({
        "models":[{"reply":{},"context":0},{"reply":{"models":{"availableModels":[{"modelId":"gemini-fixture","name":"Gemini fixture"},{"id":"fallback","name":""},null,{}]}},"context":999888},{"reply":{"availableModels":[{"id":12,"name":"Numeric fixture"}]},"context":-5},{"reply":{"models":{"availableModels":[]},"configOptions":[{"id":"model-choice","options":[{"value":"one","name":"One"},{"value":"two"},{"name":"skip"}]}]},"context":64000}],
        "mcps":[null,[],[null,{"name":"","command":"skip"},{"name":"stdio","command":"fixture-bin","args":["-y",null,12,true],"env":[{"name":"A","value":1},{"name":"B","value":null},{"name":"C","value":{"x":1}},{"name":"D","value":[1,null,2]},{"name":"","value":"skip"}]},{"name":"http","url":"https://example.invalid/mcp","headers":[{"name":"X-Test","value":false}]},{"name":"empty"}]],
        "dirs":[null,["/owned/one","relative","",null,12,"/owned/two"],(0..20).map(|at|format!("/owned/{at}")).collect::<Vec<_>>()],
        "commands":[{}, {"availableCommands":[null,{}, {"name":"plan","description":"Make a plan"},{"name":"long".repeat(30),"description":"x".repeat(210)},{"name":"count","description":12}]}],
        "usage":["Name\tWindow\tRemaining\tReset\nGemini\tDaily\t75.5%\t2026-12-16T12:00:00Z\nUnstarted\tDaily\t100%\t1970-01-01T00:00:00Z\nMalformed\tD\t-1%\t2026-12-16T12:00:00Z\nInvalid\tD\t.%\t2026-12-16T12:00:00Z\nBad date\tD\t12%\tnot a date",(0..12).map(|at|format!("Model{at}\tDaily\t10%\t2026-12-17T15:00:00+03:00")).collect::<Vec<_>>().join("\n")],
        "prompts":[[],[{"role":"system","content":"Be precise"},{"role":"user","content":"Hello"}],[{"role":"user","content":"Earlier"},{"role":"assistant","content":"Working","tool_calls":[{"id":"call-a","function":{"name":"read_file","arguments":"{}"}}]},{"role":"tool","tool_call_id":"call-a","content":"File result"}],[{"role":"system","content":[{"type":"text","text":"Rules"}]},{"role":"user","content":[{"type":"text","text":"Earlier picture"},{"type":"image_url","image_url":{"url":"data:image/png;base64,aGk="}}]},{"role":"assistant","content":"Seen"},{"role":"user","content":[{"type":"text","text":"Compare"},{"type":"image_url","image_url":{"url":"data:image/webp;base64,aGk="}},{"type":"image_url","image_url":{"url":"https://example.invalid/not-fetched.png"}}]},{"role":"user","content":"Then finish"}]],
        "permissions":[{"live":false,"options":[{"optionId":"allow","kind":"allow_once"}]},{"live":true,"options":[]},{"live":true,"options":[{"optionId":"Disallow","name":"Disallow"}]},{"live":true,"options":[{"optionId":"allow-always","name":"Allow always"},{"optionId":"once","kind":"allow_once"}]},{"live":true,"options":[{"optionId":"allow-always","name":"Allow always"}]},{"live":true,"options":[{"optionId":"allow-disallow","name":"Disallow"}]},{"live":true,"options":[{"optionId":"legacy","name":"Allow this action"}]},{"live":true,"options":[{"optionId":"legacy","name":"Allowance"}]},{"live":true,"options":[{"optionId":"legacy","name":"Allowé"}]}],
        "levels":["none","minimal","low","medium","high","xhigh","max","unknown"],"modes":["ask","auto","full","unknown"],
        "chunks":[{}, {"content":"plain"},{"content":{"text":"object"}},{"content":[{"text":"one"},{"text":"two"},{}]}],
        "listings":["Available models\nModel Description\ngemini-fixture Main model\nclaude-fixture\ngemini-fixture duplicate\nBad@name skip\n-é invalid\nA_b.2-3 valid", "", "\u{feff}gemini-bom Included\ngemini\u{0085}invalid ignored"],
        "images":[null,{"type":"image","data":"aGk="}, {"content":[{"type":"resource","resource":{"name":"Fixture image","blob":"aGk=","mimeType":"image/jpeg"}},{"type":"image","data":""}]},(0..6).map(|at|json!({"type":"image","mime":"image/webp","data":format!("encoded{at}")})).collect::<Vec<_>>()],
        "imageTypes":["picture.PNG","picture.jpeg","picture.jpg","picture.webp","picture.gif","picture.bmp","picture.",""]
    });
    let path = fixture.0.join("cases.json");
    fs::write(&path, input.to_string()).unwrap();
    let output = Command::new("node")
        .arg(root.join("rust/app/tests/support/antigravity_helpers.cjs"))
        .arg(root.join("desktop/antigravity.js"))
        .arg(path)
        .env("TZ", "UTC")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Value = serde_json::from_slice(&output.stdout).unwrap();
    let prompts=input["prompts"].as_array().unwrap().iter().flat_map(|messages|[true,false].map(|vision|{let built=helpers::build_prompt(messages.as_array().unwrap(),vision);json!({"system":built.system,"history":built.history,"blocks":built.blocks,"turns":built.turns,"toolNames":built.tool_names,"formatted":helpers::format_prompt(messages.as_array().unwrap(),vision),"hash":helpers::hash_turns(&built.turns)})})).collect::<Vec<_>>();
    let actual = json!({
        "models":input["models"].as_array().unwrap().iter().map(|item|helpers::offered_models(&item["reply"],item["context"].as_f64().unwrap())).collect::<Vec<_>>(),
        "mcps":input["mcps"].as_array().unwrap().iter().map(helpers::mcp_servers).collect::<Vec<_>>(),"dirs":input["dirs"].as_array().unwrap().iter().map(helpers::additional_directories).collect::<Vec<_>>(),"commands":input["commands"].as_array().unwrap().iter().map(helpers::commands).collect::<Vec<_>>(),"usage":input["usage"].as_array().unwrap().iter().map(|text|helpers::parse_usage(text.as_str().unwrap())).collect::<Vec<_>>(),"prompts":prompts,
        "permissions":input["permissions"].as_array().unwrap().iter().map(|params|helpers::permission(params,params["live"]==true)).collect::<Vec<_>>(),"thinking":input["levels"].as_array().unwrap().iter().map(|level|helpers::thinking(level.as_str().unwrap())).collect::<Vec<_>>(),"modes":input["modes"].as_array().unwrap().iter().map(|mode|helpers::mode(mode.as_str().unwrap())).collect::<Vec<_>>(),"chunks":input["chunks"].as_array().unwrap().iter().map(helpers::chunk_text).collect::<Vec<_>>(),
        "listings":input["listings"].as_array().unwrap().iter().map(|text|helpers::listed_models(text.as_str().unwrap())).collect::<Vec<_>>(),"images":input["images"].as_array().unwrap().iter().map(helpers::image_blocks).collect::<Vec<_>>(),"imageTypes":input["imageTypes"].as_array().unwrap().iter().map(|file|helpers::image_type(file.as_str().unwrap()).unwrap_or("")).collect::<Vec<_>>()
    });
    assert_eq!(actual, expected);
}
