use scoria::header_chrome::{Icon, Motion, Target, sidebar_width, unfinished_notes};
use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn icon_motion_matches_unchanged_source_across_hover_press_disable_state_and_reduction() {
    let icons = [
        Icon::Search,
        Icon::Add,
        Icon::Temporary,
        Icon::Sidebar,
        Icon::Browser,
        Icon::Close,
        Icon::Settings,
        Icon::Usage,
    ];
    let steps = json!([
        {"dt":0.016,"hover":true}, {"dt":0.016,"hover":true,"down":true},
        {"dt":0.080,"hover":true,"down":true}, {"dt":0.008,"hover":true},
        {"dt":0.032,"active":true}, {"dt":0.016,"hover":true,"disabled":true},
        {"dt":0.016,"hover":true,"down":true,"reduced":true},
        {"dt":0.016,"hover":true,"active":false}, {"dt":0.016},
        {"dt":0.5}, {"dt":0.0}, {"dt":0.032}
    ]);
    let cases: Vec<_> = icons
        .iter()
        .map(|icon| json!({"icon":icon,"steps":steps}))
        .collect();
    let mut child = Command::new("node")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/support/header-chrome.cjs"
        ))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(
            serde_json::to_string(&json!({"cases":cases}))
                .unwrap()
                .as_bytes(),
        )
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let source: Value = serde_json::from_slice(&output.stdout).unwrap();
    for (i, icon) in icons.into_iter().enumerate() {
        let mut motion = Motion::default();
        let mut active = false;
        for (j, step) in steps.as_array().unwrap().iter().enumerate() {
            if let Some(next) = step["active"].as_bool() {
                active = next;
            }
            let target = Target {
                hover: step["hover"] == true,
                down: step["down"] == true,
                disabled: step["disabled"] == true,
                active,
            };
            motion.tick(
                icon,
                target,
                step["dt"].as_f64().unwrap(),
                step["reduced"] == true,
            );
            let name = match icon {
                Icon::Search => Some("tilt"),
                Icon::Add | Icon::Close | Icon::Settings => Some("turn"),
                Icon::Sidebar => Some("nudge"),
                Icon::Browser => Some("spin"),
                Icon::Usage => Some("swing"),
                _ => None,
            };
            for (field, spring) in std::iter::once(("press", motion.press))
                .chain(name.map(|name| (name, motion.effect)))
                .chain(match icon {
                    Icon::Sidebar => Some(("split", motion.state)),
                    Icon::Browser => Some(("open", motion.state)),
                    _ => None,
                })
            {
                let expected = &source[i][j]["s"][field];
                assert!(
                    (spring.position - expected[0].as_f64().unwrap()).abs() < 1e-10,
                    "{icon:?} {j} {field} position"
                );
                assert!(
                    (spring.velocity - expected[1].as_f64().unwrap()).abs() < 1e-10,
                    "{icon:?} {j} {field} velocity"
                );
            }
        }
    }
}

#[test]
fn sidebar_defaults_and_override_follow_source_without_erasing_large_display_default() {
    assert_eq!(sidebar_width(1000., None), 240.);
    assert_eq!(sidebar_width(1920., None), 332.);
    assert_eq!(sidebar_width(3000., None), 519.);
    assert_eq!(sidebar_width(1920., Some(0.)), 332.);
    assert_eq!(sidebar_width(1920., Some(100.)), 200.);
    assert_eq!(sidebar_width(1920., Some(500.)), 420.);
    assert_eq!(sidebar_width(1920., Some(f32::NAN)), 332.);
}

#[test]
fn note_count_uses_source_javascript_truthiness_string_and_whitespace() {
    assert_eq!(
        unfinished_notes(&json!({"items":[
            {"text":"one"},{"text":" done ","done":true},{"text":"\u{feff} \n"},
            {"text":0},{"text":12},{"text":[]},{"text":{}},{"text":"x","done":[]},
            {"text":["a","b"]},{"text":false},{"text":"x","done":0}
        ]})),
        5
    );
}

#[test]
fn workspace_indicator_matches_original_class_for_retarget_press_magnet_and_reduced_motion() {
    let steps = json!([
        {"dt":0.016,"active":true,"hover":true}, {"dt":0.016,"active":true,"down":true},
        {"dt":0.016,"active":true,"hover":false,"down":true}, {"dt":0.08},
        {"dt":0.001,"active":true}, {"dt":0.032,"active":true},
        {"dt":0.016,"active":true,"reduced":true}, {"dt":0.016,"active":true,"hover":false},
        {"dt":0.016},{"dt":0.016,"down":true},{"dt":0.016}
    ]);
    let mut child = Command::new("node")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/support/header-chrome.cjs"
        ))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(
            serde_json::to_string(&json!({"workspace":true,"steps":steps}))
                .unwrap()
                .as_bytes(),
        )
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let expected: Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut motion = scoria::header_chrome::WorkspaceMotion::new(0., 30.);
    for (i, step) in steps.as_array().unwrap().iter().enumerate() {
        motion.tick(
            if step["active"] == true {
                (46., 44.)
            } else {
                (0., 30.)
            },
            step["hover"].as_bool(),
            step["down"] == true,
            step["dt"].as_f64().unwrap(),
            step["reduced"] == true,
        );
        for (name, spring) in [
            ("x", motion.x),
            ("width", motion.width),
            ("magnet", motion.magnet),
            ("press", motion.press),
        ] {
            assert!(
                (spring.position - expected[i][name][0].as_f64().unwrap()).abs() < 1e-9,
                "{i} {name}"
            );
            assert!(
                (spring.velocity - expected[i][name][1].as_f64().unwrap()).abs() < 1e-9,
                "{i} {name} velocity"
            );
        }
        let (left, width, scale) = motion.bar(step["reduced"] == true);
        assert_eq!(
            format!("{width:.2}px"),
            expected[i]["style"]["width"].as_str().unwrap()
        );
        assert_eq!(
            format!("translate3d({left:.2}px, 0, 0) scaleX({scale:.4})"),
            expected[i]["style"]["transform"].as_str().unwrap()
        );
    }
}

#[test]
fn extracted_svg_templates_still_equal_original_constructors_and_shared_split_glyph() {
    let output = Command::new("node")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/support/header-chrome.cjs"
        ))
        .arg("--templates")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        serde_json::from_str::<Value>(include_str!("../../assets/header-icons.json")).unwrap()
    );
}
