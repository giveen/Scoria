use scoria::sidebar_model;

use serde_json::{Value, json};
use sidebar_model::{Age, age, collapsed, trim};
use std::{
    io::Write,
    process::{Command, Stdio},
};

fn reference(cases: &Value) -> Value {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let mut child = Command::new("node")
        .arg(root.join("rust/scripts/record-sidebar-model.cjs"))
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
        .write_all(cases.to_string().as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&result.stdout).unwrap()
}

#[test]
fn actual_source_trim_preserves_whole_families_and_the_first_visible_family() {
    let mut cases = Vec::new();
    for depths in [
        vec![],
        vec![0, 1, 2, 2, 0],
        vec![0, 1, 2, 0, 0, 1, 0, 0, 1, 0, 1, 2, 0, 0],
        vec![0; 12],
    ] {
        for opened in [false, true] {
            for searching in [false, true] {
                for shown in [vec![], vec![10], vec![11, 4]] {
                    cases.push(json!({"depths":depths,"shown":shown,"opened":opened,"searching":searching}));
                }
            }
        }
    }
    let expected = reference(&json!(cases));
    for (case, expected) in cases.iter().zip(expected.as_array().unwrap()) {
        let depths: Vec<_> = case["depths"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap() as usize)
            .collect();
        let shown: Vec<_> = case["shown"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap() as usize)
            .collect();
        let actual = trim(
            &depths,
            &shown,
            case["opened"].as_bool().unwrap(),
            case["searching"].as_bool().unwrap(),
        );
        assert_eq!(
            json!({"indices":actual.indices,"more":actual.more,"hidden":actual.hidden}),
            *expected,
            "{case}"
        );
    }
}

#[test]
fn actual_source_relative_time_boundaries_and_future_dates() {
    let now = 5_000_000_000i64;
    let elapsed = [
        -1,
        0,
        59_999,
        60_000,
        3_599_999,
        3_600_000,
        86_399_999,
        86_400_000,
        604_799_999,
        604_800_000,
        3_023_999_999,
        3_024_000_000,
    ];
    let cases: Vec<_> = elapsed
        .iter()
        .map(|elapsed| json!({"age":{"time":now-elapsed,"now":now}}))
        .collect();
    let expected = reference(&json!(cases));
    for (elapsed, expected) in elapsed.into_iter().zip(expected.as_array().unwrap()) {
        let actual = match age(now - elapsed, now) {
            Age::Now => json!({"key":"time.now"}),
            Age::Minutes(n) => json!({"key":"time.minutes","n":n}),
            Age::Hours(n) => json!({"key":"time.hours","n":n}),
            Age::Days(n) => json!({"key":"time.days","n":n}),
            Age::Weeks(n) => Value::String(format!("{n}w")),
            Age::Date => json!({"key":"date"}),
        };
        assert_eq!(actual, *expected, "elapsed={elapsed}");
    }
}

#[test]
fn search_and_draft_temporarily_expand_saved_collapse_without_mutating_it() {
    for saved in [false, true] {
        for searching in [false, true] {
            for draft in [false, true] {
                assert_eq!(
                    collapsed(saved, searching, draft),
                    !searching && saved && !draft
                );
            }
        }
    }
}

#[test]
fn actual_source_sections_routines_project_activity_and_search() {
    use sidebar_model::{SectionKind, sections};
    let chats = json!([
        {"id":"home","title":"Home words","space":"home-id","folder":"/private/home","updated":20},
        {"id":"home-fork","title":"Child","space":"child-id","folder":"/private/child","fork":"home","updated":25},
        {"id":"project-a","title":"Alpha words","folder":"/A","updated":30},
        {"id":"project-b","title":"Beta words","folder":"/B","updated":40},
        {"id":"case","title":"Case words","folder":"/a","updated":70},
        {"id":"routine-a","title":"Scheduled words","folder":"/A","routine":true,"updated":5},
        {"id":"routine-home","title":"Scheduled home","space":"r-home","folder":"/private/routine","routine":true,"updated":80},
        {"id":"pin","title":"Pinned","space":"pin-id","folder":"/private/pin","pinned":true,"updated":1},
        {"id":"plain","kind":"chat","title":"Plain words","space":"plain-id","folder":"/private/plain","updated":100},
        {"id":"plain-routine","kind":"chat","title":"Plain scheduled","routine":true,"folder":"/A","updated":110},
        {"id":"archived","kind":"chat","title":"Not active","folder":"/A","archived":true,"updated":999},
        {"id":"locked","title":"","lock":{},"folder":"/A","label":"label-search","updated":50}
    ]);
    let folders = json!([{"path":"/A","name":"Alpha project","added":0},{"path":"/B","name":"Beta project","added":120},{"path":"/empty","name":"Empty project","added":60}]);
    let runs = json!({"routine-a":[{"next":40,"live":true}],"routine-home":[{"next":20,"live":true}],"plain-routine":[{"next":90,"live":false}]});
    let mut cases = Vec::new();
    for platform in ["linux", "darwin", "win32"] {
        for plain in [false, true] {
            for query in [
                "",
                "words",
                "project",
                "label-search",
                "chats.home",
                "missing",
            ] {
                cases.push(json!({"platform":platform,"plain":plain,"query":query,"chats":chats,"folders":folders,"runs":runs}));
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let mut child = Command::new("node")
        .arg(root.join("rust/scripts/record-sidebar-sections.cjs"))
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
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    for (case, expected) in cases.iter().zip(expected) {
        let library: scoria::model::Library =
            serde_json::from_value(json!({"chats":case["chats"],"folders":case["folders"]}))
                .unwrap();
        let query = case["query"].as_str().unwrap();
        let found = sections(
            &library,
            case["plain"].as_bool().unwrap(),
            query,
            "chats.home",
            case["platform"] != "linux",
            |chat| {
                chat.title.to_lowercase().contains(query)
                    || chat
                        .extra
                        .get("label")
                        .and_then(Value::as_str)
                        .is_some_and(|label| label.to_lowercase().contains(query))
            },
            |id| {
                case["runs"][id]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|run| run["live"] == true)
                    .filter_map(|run| run["next"].as_i64())
                    .min()
            },
        );
        let actual:Vec<_>=found.iter().map(|section|{let (kind,path)=match section.kind{SectionKind::Routines=>("routines",None),SectionKind::Pinned=>("pinned",None),SectionKind::Loose=>("loose",None),SectionKind::Home=>("home",None),SectionKind::Project(index)=>("project",library.folders[index]["path"].as_str())};let mut value=json!({"kind":kind,"ids":section.indices.iter().map(|index|&library.chats[*index].id).collect::<Vec<_>>()});if let Some(path)=path{value["path"]=json!(path)}value}).collect();
        assert_eq!(json!(actual), expected, "{case}");
    }
}

#[test]
fn all_seven_source_locales_match_intl_dates_weekdays_and_every_clock_hour() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let output = Command::new("node")
        .arg(root.join("rust/scripts/record-sidebar-dates.cjs"))
        .arg("--samples")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let samples: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(samples.len(), 889);
    for sample in samples {
        let locale = sample["locale"].as_str().unwrap();
        let n = |key: &str| sample[key].as_u64().unwrap() as u32;
        let text = match sample["kind"].as_str().unwrap() {
            "date" => sidebar_model::month_day(locale, n("month"), n("day")),
            "weekday" => sidebar_model::weekday(locale, n("day")),
            _ => sidebar_model::clock(locale, n("hour"), n("minute")),
        };
        assert_eq!(text, sample["text"].as_str().unwrap(), "{sample}");
    }
}
