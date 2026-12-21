use scoria::{
    localization::{LANGUAGES, Localizer},
    routine_words,
    routines::RoutineRule,
};
use serde_json::json;
use std::{
    io::Write,
    process::{Command, Stdio},
};
#[test]
fn source_routine_phrases_match_all_locales_and_schedule_kinds() {
    let now = 1_800_000_000_000i64;
    let mut rules = vec![
        json!({"kind":"daily","time":"09:00"}),
        json!({"kind":"weekly","days":[1,2,3,4,5],"time":"15:07"}),
        json!({"kind":"weekly","days":[0,2,4],"time":"00:00"}),
        json!({"kind":"weekly","days":[0,1,2,3,4,5,6],"time":"12:59"}),
        json!({"kind":"monthly","day":31,"time":"23:59"}),
        json!({"kind":"every","minutes":60,"days":[0,1,2,3,4,5,6]}),
        json!({"kind":"every","minutes":180,"days":[0,6],"from":"09:00","to":"18:07"}),
        json!({"kind":"every","minutes":15,"days":[1,2,3,4,5]}),
    ];
    for days in [-2, -1, 0, 1, 3, 8] {
        rules.push(json!({"kind":"once","at":now+days*86_400_000}));
    }
    let cases:Vec<_>=LANGUAGES.iter().flat_map(|locale|{let dictionary=Localizer::new(locale.code).unwrap().merged_dictionary();rules.iter().map(move|rule|json!({"locale":locale.code,"dictionary":dictionary,"rule":rule,"now":now}))}).collect();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let mut child = Command::new("node")
        .arg(root.join("rust/scripts/record-routine-words.cjs"))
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
        .write_all(json!(cases).to_string().as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let expected: Vec<String> = serde_json::from_slice(&result.stdout).unwrap();
    for (case, expected) in cases.iter().zip(expected) {
        let rule: RoutineRule = serde_json::from_value(case["rule"].clone()).unwrap();
        assert_eq!(
            routine_words::say(&rule, case["locale"].as_str().unwrap(), now).unwrap(),
            expected,
            "{case}"
        );
    }
}

#[test]
fn routine_pill_say_and_when_use_locale_words_and_today() {
    let rule: RoutineRule = serde_json::from_value(json!({"kind":"daily","time":"09:00"})).unwrap();
    assert_eq!(
        routine_words::pill_say(&rule, "en", 1_800_000_000_000),
        "Every day at 9:00 AM"
    );
    let now = chrono::Local::now();
    let stamp = now.timestamp_millis();
    let clock = scoria::sidebar_model::clock(
        "en",
        chrono::Timelike::hour(&now),
        chrono::Timelike::minute(&now),
    );
    let when = routine_words::when(stamp, "en", stamp, true).unwrap();
    assert_eq!(when, format!("today {clock}"));
    assert_eq!(
        routine_words::when(stamp, "en", stamp, false).unwrap(),
        clock
    );
    assert_eq!(routine_words::when(0, "en", stamp, true).unwrap(), "");
}
