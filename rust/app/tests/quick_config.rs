use scoria::quick_config::{Area, Config, box_at, valid_shortcut};
use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn original_quick_shortcut_config_and_linux_geometry_differential() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let temp = std::env::temp_dir().join(format!("scoria-quick-diff-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&temp).unwrap();
    let shortcuts = [
        "Alt+Space",
        "Ctrl+Shift+K",
        "CommandOrControl+F24",
        "F1",
        "F24",
        "F0",
        "F25",
        "F01",
        "A",
        "Space",
        "Control+Control+A",
        "Ctrl+Control+A",
        "Alt++",
        "Alt+;",
        "Alt+\\",
        "Ctrl+é",
        "Super+PageDown",
        "Shift+Tab",
        "Meta+`",
    ];
    let configs = vec![
        json!({}),
        json!({"on":false,"startup":true,"shortcut":"bad","width":1,"height":9000,"fx":-2,"fy":2}),
        json!({"on":0,"startup":[],"shortcut":"Ctrl+K","width":"500.5","height":0,"fx":"0.4","fy":0.9}),
        json!({"width":true,"height":null,"fx":null,"fy":false}),
        json!({"width":[true],"height":[null]}),
        json!({"width":[[500.5]],"height":["600.5"]}),
    ];
    let geometry = vec![
        json!({"area":{"x":100,"y":40,"width":1280,"height":840},"bounds":{"x":550,"y":156,"width":380,"height":540},"size":{"width":900,"height":900},"zoom":1}),
        json!({"area":{"x":-1280,"y":-841,"width":1279,"height":841},"bounds":{"x":-900,"y":-700,"width":400,"height":500},"size":{"width":2000,"height":2000},"zoom":1}),
        json!({"area":{"x":0,"y":0,"width":2560,"height":1680},"bounds":{"x":40,"y":30,"width":760,"height":1080},"size":{"width":600,"height":800},"zoom":2}),
        json!({"area":{"x":0,"y":0,"width":300,"height":200},"bounds":{"x":0,"y":0,"width":380,"height":540},"size":{"width":1,"height":1},"zoom":1}),
    ];
    let input = temp.join("cases.json");
    fs::write(
        &input,
        serde_json::to_vec(&json!({"shortcuts":shortcuts,"configs":configs,"geometry":geometry}))
            .unwrap(),
    )
    .unwrap();
    let script = temp.join("reference.cjs");
    fs::write(&script,r#"const fs=require('node:fs'),vm=require('node:vm');
const input=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));let saved={};const context={module:{exports:{}},require:n=>n==='electron'?{app:{getPath:()=>'/owned'}}:n==='./lang'?{}:n==='node:fs'?{readFileSync:()=>JSON.stringify(saved)}:require(n),process:{platform:'linux',argv:[]},setTimeout:()=>0,clearTimeout:()=>{}};vm.createContext(context);vm.runInContext(fs.readFileSync(process.argv[2]+'/desktop/quick.js','utf8')+'\nmodule.exports.test={valid,read};',context);
const quick=context.module.exports;console.log(JSON.stringify({shortcuts:input.shortcuts.map(s=>quick.test.valid(s)),configs:input.configs.map(c=>{saved=c;return quick.test.read()}),box:quick.geometry.boxAt({x:100,y:40,width:1280,height:840},{width:380,height:540},{fx:.5,fy:.46},1),negativeBox:quick.geometry.boxAt({x:-1280,y:-841,width:1279,height:841},{width:380,height:540},{fx:.5,fy:.5},1),geometry:input.geometry.map(g=>({spot:quick.geometry.spotOf(g.area,g.bounds,g.zoom),card:quick.geometry.cardFor(g.area,g.bounds,g.size,g.zoom)}))}));"#).unwrap();
    let output = Command::new("node")
        .arg(&script)
        .arg(root)
        .arg(input)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let reference: Value = serde_json::from_slice(&output.stdout).unwrap();
    for (shortcut, expected) in shortcuts
        .iter()
        .zip(reference["shortcuts"].as_array().unwrap())
    {
        assert_eq!(
            valid_shortcut(shortcut),
            expected.as_bool().unwrap(),
            "{shortcut}"
        );
    }
    for (config, expected) in configs.iter().zip(reference["configs"].as_array().unwrap()) {
        let config = serde_json::to_value(Config::from_value(config).unwrap()).unwrap();
        for key in ["on", "shortcut", "startup"] {
            assert_eq!(config[key], expected[key]);
        }
        for key in ["width", "height", "fx", "fy"] {
            assert_eq!(config[key].as_f64(), expected[key].as_f64(), "{key}");
        }
    }
    let area = box_at(
        Area {
            x: 100.,
            y: 40.,
            width: 1280.,
            height: 840.,
        },
        &Config::default(),
        1.,
    );
    let actual = serde_json::to_value(area).unwrap();
    for key in ["x", "y", "width", "height"] {
        assert_eq!(actual[key].as_f64(), reference["box"][key].as_f64());
    }
    let negative = serde_json::to_value(box_at(
        Area {
            x: -1280.,
            y: -841.,
            width: 1279.,
            height: 841.,
        },
        &Config {
            fy: 0.5,
            ..Config::default()
        },
        1.,
    ))
    .unwrap();
    for key in ["x", "y", "width", "height"] {
        assert_eq!(
            negative[key].as_f64(),
            reference["negativeBox"][key].as_f64()
        );
    }
    for (case, expected) in geometry
        .iter()
        .zip(reference["geometry"].as_array().unwrap())
    {
        let area = serde_json::from_value::<Area>(case["area"].clone()).unwrap();
        let bounds = serde_json::from_value::<Area>(case["bounds"].clone()).unwrap();
        let (fx, fy) = scoria::quick_config::spot_of(area, bounds);
        assert!((fx - expected["spot"]["fx"].as_f64().unwrap()).abs() < 1e-12);
        assert!((fy - expected["spot"]["fy"].as_f64().unwrap()).abs() < 1e-12);
        let (width, height) = scoria::quick_config::card_for(
            area,
            bounds,
            case["size"]["width"].as_f64().unwrap(),
            case["size"]["height"].as_f64().unwrap(),
            case["zoom"].as_f64().unwrap(),
        );
        assert_eq!(width, expected["card"]["width"].as_f64().unwrap());
        assert_eq!(height, expected["card"]["height"].as_f64().unwrap());
    }
    fs::remove_dir_all(temp).unwrap();
}

#[test]
fn quick_json_roundtrip_and_clamps_do_not_touch_other_profile_files() {
    let temp = std::env::temp_dir().join(format!("scoria-quick-store-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&temp).unwrap();
    fs::write(temp.join("unchanged"), b"owned fixture").unwrap();
    assert_eq!(Config::load(&temp).unwrap(), Config::default());
    let config = Config::from_value(
        &json!({"width":100000,"height":2,"fx":-9,"fy":4,"shortcut":"Super+K","on":false}),
    )
    .unwrap();
    config.save(temp.clone()).unwrap();
    assert_eq!(Config::load(&temp).unwrap(), config);
    assert_eq!(
        (config.width, config.height, config.fx, config.fy),
        (2000., 380., 0., 1.)
    );
    assert_eq!(fs::read(temp.join("unchanged")).unwrap(), b"owned fixture");
    fs::remove_dir_all(temp).unwrap();
}

#[test]
fn original_quick_freshness_preserves_busy_and_unseen_answers() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut cases = Vec::new();
    for has in [false, true] {
        for busy in [false, true] {
            for unseen in [false, true] {
                for away in [0_u128, 599999, 600000, 600001, 86400000] {
                    cases.push(json!({"has":has,"busy":busy,"unseen":unseen,"away":away}));
                }
            }
        }
    }
    let script = r#"const fs=require('node:fs'),vm=require('node:vm');
const source=fs.readFileSync(process.argv[1]+'/src/chat/quick-chat.js','utf8');
const start=source.indexOf('onShown({ away = 0 } = {}) {');
if(start<0)throw Error('Missing original onShown');
const end=source.indexOf('\n }',start)+3;
const sandbox={FRESH:10*60*1000,window:{},settings:{},Theme:{},library:{},queueMicrotask:()=>{},clearTimeout:()=>{}};
vm.createContext(sandbox);const method=vm.runInContext('({'+source.slice(start,end)+'}).onShown',sandbox);
console.log(JSON.stringify(JSON.parse(process.argv[2]).map(c=>{let renewed=false;
const subject={has:c.has,unseen:c.unseen,open:true,chat:{busy:c.busy,newChat:()=>renewed=true},effort:{},input:{focus:()=>{}},sync:()=>{}};
method.call(subject,{away:c.away});return renewed;})));"#;
    let output = Command::new("node")
        .args(["-e", script])
        .arg(root)
        .arg(serde_json::to_string(&cases).unwrap())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Vec<bool> = serde_json::from_slice(&output.stdout).unwrap();
    for (case, expected) in cases.iter().zip(expected) {
        assert_eq!(
            scoria::quick_config::renew_after_absence(
                case["has"].as_bool().unwrap(),
                case["busy"].as_bool().unwrap(),
                case["unseen"].as_bool().unwrap(),
                case["away"].as_u64().unwrap().into(),
            ),
            expected,
            "{case}"
        );
    }
}
