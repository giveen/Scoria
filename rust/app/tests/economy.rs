use scoria::{economy::Economy, store::Store};
use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn budgets_ghost_levels_and_saving_estimates_match_actual_original_javascript() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let temp = std::env::temp_dir().join(format!("scoria-economy-test-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&temp).unwrap();
    let mut cases = Vec::new();
    for share in [0., 0.75, 0.9, 0.95] {
        for (provider, window, base, value) in [
            ("anthropic", 1_000_000, 18_000, 500_000),
            ("openai", 400_000, 200_000, 100_000),
            ("chatgpt", 400_000, 0, 200_000),
            ("custom", 128_000, 0, 100_000),
            ("deepseek", 1_000_000, 95_000, 300_000),
            ("local", 16_000, 0, 0),
            ("openrouter", 800_000, 300_000, 150_000),
        ] {
            cases.push(json!({"share":share,"model":{"provider":provider,"steps":[100_000,272_000],"price":{"in":2.,"hit":0.15,"write":2.5,"out":6.,"over":[{"at":272_000,"in":4.,"out":12.}]}},"window":window,"base":base,"value":value}));
        }
    }
    let input = temp.join("cases.json");
    fs::write(&input, serde_json::to_vec(&cases).unwrap()).unwrap();
    let script = temp.join("reference.cjs");
    fs::write(&script,r#"const fs=require('node:fs'),vm=require('node:vm');
const scope={window:{},setTimeout:()=>1,clearTimeout:()=>{}};vm.createContext(scope);
vm.runInContext(fs.readFileSync(process.argv[2]+'/src/ui/economy.js','utf8'),scope);
const economy=scope.window.Economy;
const cases=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));
console.log(JSON.stringify(cases.map(c=>{economy.compactAt=c.share;return {
plan:economy.limit(c.model,c.value,c.window,c.base),saving:economy.saving(c.model,c.value,c.window,c.base),
ghost:[0,1,2,3].map(level=>({level,fits:economy.ghostFits(level,c.window,c.base,30000),extra:economy.ghostExtra(level),summary:economy.summaryTokens(level)}))};})));"#).unwrap();
    let output = Command::new("node")
        .arg(&script)
        .arg(root)
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let original: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    for (case, expected) in cases.iter().zip(original) {
        let economy = Economy {
            compact_at: case["share"].as_f64().unwrap(),
            ..Default::default()
        };
        let window = case["window"].as_u64().unwrap();
        let base = case["base"].as_u64().unwrap();
        let value = case["value"].as_u64().unwrap();
        let plan = economy.limit(&case["model"], value, window, base, &Value::Null);
        assert_eq!(
            serde_json::to_value(plan).unwrap(),
            expected["plan"],
            "{case}"
        );
        let mut saving = economy
            .saving(&case["model"], value, window, base, &Value::Null)
            .unwrap_or(Value::Null);
        let mut expected_saving = expected["saving"].clone();
        if let (Some(actual), Some(reference)) =
            (saving["times"].as_f64(), expected_saving["times"].as_f64())
        {
            assert!(
                (actual - reference).abs() < 1e-12,
                "{case}: {actual} != {reference}"
            );
            saving.as_object_mut().unwrap().remove("times");
            expected_saving.as_object_mut().unwrap().remove("times");
        }
        assert_eq!(saving, expected_saving, "{case}");
        for ghost in expected["ghost"].as_array().unwrap() {
            let level = ghost["level"].as_u64().unwrap() as u8;
            assert_eq!(
                Economy::ghost_fits(level, window, base, 30_000),
                ghost["fits"].as_bool().unwrap(),
                "{case}"
            );
            assert_eq!(
                Economy::ghost_extra(level),
                ghost["extra"].as_u64().unwrap()
            );
            assert_eq!(
                Economy::summary_tokens(level),
                ghost["summary"].as_u64().unwrap()
            );
        }
    }
    fs::remove_dir_all(temp).unwrap();
}

#[test]
fn settings_are_versioned_and_persist_without_silently_enabling_ghost() {
    let temp = std::env::temp_dir().join(format!("scoria-economy-store-{}", uuid::Uuid::new_v4()));
    let store = Store::new(temp.clone());
    assert_eq!(Economy::load(&store).unwrap().compact_at, 0.9);
    store
        .write("economy", &json!({"version":1,"value":100_000,"ghost":2}))
        .unwrap();
    assert_eq!(Economy::load(&store).unwrap().value, 0);
    let mut economy = Economy::default();
    economy.set(100_000, 2);
    economy.compact_at = 0.;
    economy.save(&store).unwrap();
    let restored = Economy::load(&store).unwrap();
    assert_eq!(restored.value, 0);
    assert_eq!(restored.ghost, 2);
    assert_eq!(restored.compact_at, 0.);
    economy.set(100_000, 3);
    assert_eq!(economy.value, 100_000);
    assert_eq!(economy.ghost, 0);
    assert_eq!(
        Economy::from_value(&json!({"version":2,"compactAt":0.123})).compact_at,
        0.9
    );
    fs::remove_dir_all(temp).unwrap();
}
