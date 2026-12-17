use scoria::ask_user::{self, Answer};
use serde_json::{Value, json};
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};
fn oracle(cases: &[Value]) -> Vec<Value> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/ask-user.cjs"))
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(serde_json::to_string(cases).unwrap().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
fn question(options: Value) -> Value {
    json!({"question":"  Which\n result?  ","header":" Goal ","options":options})
}
#[test]
fn source_clean_questions_options_unicode_and_nullish_modes_match() {
    let mut cases = vec![];
    for raw in [
        Value::Null,
        json!(3),
        json!({"questions":[]}),
        json!([null, 1, "text", false]),
        json!([]),
    ] {
        cases.push(json!({"op":"clean","raw":raw}));
    }
    for label in [
        "First (Recommended)",
        "First（ recommended ）",
        "Річ (Рекомендовано)",
        "Выбор (рекомендуемый)",
        "Choix (recommandée)",
        "Scelta (consigliata)",
        "Recommandés (recommandées)",
        "Upper (RECOMMENDED)",
        "Other",
        "Other words",
        "OTHER!",
        "Others",
        "Otheré",
        "Other𐐀",
        "Other_thing",
        "Autre",
        "Autres choses",
        "Altri",
        "Altroché",
        "Другое",
        "Інші",
        "Другой-способ",
        "other😀",
        " first\u{85}word \u{feff}(recommended)",
        "(Recommended)",
    ] {
        cases.push(json!({"op":"clean","raw":[question(json!([label,"Second","Third"]))]}));
    }
    for multi in [
        Value::Null,
        json!(false),
        json!(true),
        json!(0),
        json!(1),
        json!(""),
        json!("false"),
        json!([]),
    ] {
        for multiple in [false, true] {
            let mut item = question(json!(["A", "B"]));
            item["multiSelect"] = multi.clone();
            item["multiple"] = json!(multiple);
            cases.push(json!({"op":"clean","raw":[item]}));
        }
    }
    for options in [
        Value::Null,
        json!(false),
        json!(["Only"]),
        json!([null, {}, 0, false, "A", "B"]),
        json!([{"label":3,"description":[1,2]},{"label":true,"description":{"x":1}}]),
        json!(["Other", "A", "B", "C", "D", "E"]),
    ] {
        cases.push(json!({"op":"clean","raw":[question(options)]}));
    }
    for header in [
        "x".repeat(24),
        "x".repeat(25),
        "😀".repeat(12),
        format!("aa{}", "😀".repeat(12)),
        "   \u{85} \u{feff}\tChoice\n title  ".into(),
    ] {
        cases.push(json!({"op":"clean","raw":[{"header":header,"options":["A","B"]}]}));
    }
    cases.push(json!({"op":"clean","raw":[null,null,null,null,question(json!(["A","B"]))]}));
    cases.push(json!({"op":"clean","raw":vec![question(json!(["A","B"]));6]}));
    let expected = oracle(&cases);
    for (case, expected) in cases.iter().zip(expected) {
        assert_eq!(json!(ask_user::clean(&case["raw"])), expected, "{case}");
    }
    assert_eq!(cases.len(), 59);
}
#[test]
fn source_report_phrase_records_and_schema_match() {
    let raw = json!([question(json!(["A (Recommended)","B"])),{"question":"Which others?","header":"More","options":["One","Two","Three"],"multiSelect":true}]);
    let answers = [
        json!({"picks":[],"text":""}),
        json!({"picks":[0],"text":""}),
        json!({"picks":[1],"text":""}),
        json!({"picks":[],"text":"Their own \"words\""}),
        json!({"picks":[0,1],"text":"and more"}),
    ];
    let mut cases = vec![];
    for first in &answers {
        for second in &answers {
            cases.push(json!({"op":"format","raw":raw,"answers":[first,second]}));
        }
    }
    cases.push(json!({"op":"schema"}));
    let expected = oracle(&cases);
    for (case, expected) in cases.iter().zip(expected) {
        let actual = if case["op"] == "schema" {
            json!({"schema":ask_user::schema(),"errors":{"bad":ask_user::error("bad"),"message":ask_user::error("message"),"side":ask_user::error("side"),"cancelled":ask_user::error("cancelled")}})
        } else {
            let questions = ask_user::clean(&case["raw"]);
            let answers: Vec<Answer> = serde_json::from_value(case["answers"].clone()).unwrap();
            json!({"questions":questions,"report":ask_user::report(&questions,&answers).unwrap(),"record":ask_user::record(&questions,&answers).unwrap(),"given":answers.iter().map(ask_user::given).collect::<Vec<_>>(),"phrases":questions.iter().zip(&answers).map(|(q,a)|ask_user::phrase(q,a).unwrap()).collect::<Vec<_>>()})
        };
        assert_eq!(actual, expected, "{case}");
    }
}
#[test]
fn malformed_app_answers_cannot_index_or_persist_the_wrong_question() {
    let questions = ask_user::clean(&json!([question(json!(["A", "B"]))]));
    for answers in [
        vec![],
        vec![Answer::default(), Answer::default()],
        vec![Answer {
            picks: vec![2],
            text: "".into(),
        }],
        vec![Answer {
            picks: vec![usize::MAX],
            text: "".into(),
        }],
    ] {
        assert!(ask_user::report(&questions, &answers).is_err());
        assert!(ask_user::record(&questions, &answers).is_err());
    }
    assert!(ask_user::error("unknown").is_none());
}
#[test]
fn split_surrogate_header_limit_is_explicit_without_replacement() {
    let raw =
        json!([{"question":"Which?","header":format!("x{}","😀".repeat(12)),"options":["A","B"]}]);
    let original = oracle(&[json!({"op":"headerUnits","raw":raw})]);
    let mut units = original[0]
        .as_array()
        .unwrap()
        .iter()
        .map(|unit| unit.as_u64().unwrap() as u16)
        .collect::<Vec<_>>();
    assert_eq!(units.len(), 24);
    assert!((0xd800..=0xdbff).contains(units.last().unwrap()));
    units.pop();
    let native = ask_user::clean(&raw);
    assert_eq!(native[0].header.encode_utf16().collect::<Vec<_>>(), units);
    assert!(!native[0].header.contains('\u{fffd}'));
}
