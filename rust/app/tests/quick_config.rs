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
    ];
    let input = temp.join("cases.json");
    fs::write(
        &input,
        serde_json::to_vec(&json!({"shortcuts":shortcuts,"configs":configs})).unwrap(),
    )
    .unwrap();
    let script = temp.join("reference.cjs");
    fs::write(&script,r#"const fs=require('node:fs'),vm=require('node:vm');
const input=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));let saved={};const context={module:{exports:{}},require:n=>n==='electron'?{app:{getPath:()=>'/owned'}}:n==='./lang'?{}:n==='node:fs'?{readFileSync:()=>JSON.stringify(saved)}:require(n),process:{platform:'linux',argv:[]},setTimeout:()=>0,clearTimeout:()=>{}};vm.createContext(context);vm.runInContext(fs.readFileSync(process.argv[2]+'/desktop/quick.js','utf8')+'\nmodule.exports.test={valid,read};',context);
const quick=context.module.exports;console.log(JSON.stringify({shortcuts:input.shortcuts.map(s=>quick.test.valid(s)),configs:input.configs.map(c=>{saved=c;return quick.test.read()}),box:quick.geometry.boxAt({x:100,y:40,width:1280,height:840},{width:380,height:540},{fx:.5,fy:.46},1)}));"#).unwrap();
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
