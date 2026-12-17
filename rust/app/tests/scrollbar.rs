#[path = "../src/scrollbar.rs"]
mod scrollbar;

use scrollbar::Scrollbar;
use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn css_ease_transitions_keep_the_visible_value_when_interrupted() {
    let mut transition = scrollbar::Transition::new(0., 200.);
    transition.set(1., 100.);
    close(transition.value(100.), 0., "start");
    close(
        transition.value(200.),
        0.802_403_387_584_857,
        "CSS ease midpoint",
    );
    let report: Value = serde_json::from_str(include_str!(
        "../../visual/settings-scroll-original/report.json"
    ))
    .unwrap();
    let source = report["scrollbarCssMidpoint"]["width"].as_f64().unwrap();
    assert!(
        (4. + 2. * transition.value(200.) - source).abs() < 1. / 64.,
        "actual Source CSS midpoint"
    );
    assert_eq!(report["scrollbarReducedPaging"]["reduced"], true);
    let reduced_position = report["scrollbarReducedPaging"]["at100"].as_f64().unwrap();
    assert!(
        reduced_position > 0.
            && reduced_position
                < report["scrollbarReducedPaging"]["requested"]
                    .as_f64()
                    .unwrap(),
        "Source explicit smooth paging still animates with reduced motion"
    );
    let current = transition.value(225.);
    transition.set(0., 225.);
    close(transition.value(225.), current, "interrupt");
    assert!(transition.moving(300.));
    close(transition.value(425.), 0., "end");
    assert!(!transition.moving(425.));
    let mut reverse = scrollbar::Transition::new(0., 200.);
    reverse.set(1., 100.);
    reverse.set(0., 200.);
    close(
        reverse.active_duration(),
        report["scrollbarCssMidpoint"]["reverseDuration"]
            .as_f64()
            .unwrap(),
        "actual Source CSS reverse-shortening duration",
    );
}

#[test]
fn desktop_programmatic_paging_matches_real_electron_frame_samples() {
    let report: Value = serde_json::from_str(include_str!(
        "../../visual/settings-scroll-original/report.json"
    ))
    .unwrap();
    let distance = report["scrollbarSmooth"]["requested"].as_f64().unwrap();
    let samples = report["scrollbarSmooth"]["samples"].as_array().unwrap();
    // Compositor presentation starts on a subsequent frame, not at the JS call.
    // Fit only that bounded epoch; curve and distance-derived duration are fixed.
    let best = (0..=320)
        .map(|step| {
            let epoch = f64::from(step) / 4.;
            samples
                .iter()
                .map(|sample| {
                    let actual = sample["scrollTop"].as_f64().unwrap();
                    let elapsed = sample["milliseconds"].as_f64().unwrap() - epoch;
                    (scrollbar::page_progress(elapsed, distance) * distance - actual).abs()
                })
                .fold(0., f64::max)
        })
        .fold(f64::INFINITY, f64::min);
    assert!(
        best <= 1.5,
        "actual Chromium paging differs by {best} design points"
    );
}

#[test]
fn rapid_paging_restarts_from_presented_position_like_actual_electron() {
    let report: Value = serde_json::from_str(include_str!(
        "../../visual/settings-scroll-original/report.json"
    ))
    .unwrap();
    let commands = report["scrollbarRetarget"]["commands"].as_array().unwrap();
    let samples = report["scrollbarRetarget"]["samples"].as_array().unwrap();
    for i in 1..commands.len() {
        let start = commands[i]["milliseconds"].as_f64().unwrap();
        let end = commands.get(i + 1).map_or(f64::INFINITY, |command| {
            command["milliseconds"].as_f64().unwrap()
        });
        let from = commands[i]["before"].as_f64().unwrap();
        let to = commands[i]["target"].as_f64().unwrap();
        let frames: Vec<_> = samples
            .iter()
            .filter(|sample| {
                let time = sample["milliseconds"].as_f64().unwrap();
                time >= start && time < end
            })
            .collect();
        assert!(frames.len() >= 3);
        close(
            frames[0]["scrollTop"].as_f64().unwrap(),
            from,
            "Source cancels previous velocity at a new CSSOM request",
        );
        let first_move = frames
            .iter()
            .find(|sample| sample["scrollTop"].as_f64().unwrap() != from)
            .unwrap()["milliseconds"]
            .as_f64()
            .unwrap();
        let best = (0..=((first_move - start) * 4.).ceil() as usize)
            .map(|step| {
                let epoch = start + step as f64 / 4.;
                let mut page = scrollbar::PageMotion::new(from, to);
                close(page.advance(epoch), from, "first presented frame");
                let error = frames
                    .iter()
                    .map(|sample| {
                        (page.value(sample["milliseconds"].as_f64().unwrap())
                            - sample["scrollTop"].as_f64().unwrap())
                        .abs()
                    })
                    .fold(0., f64::max);
                close(page.advance(10000.), to, "completed target");
                assert!(page.finished(10000.));
                error
            })
            .fold(f64::INFINITY, f64::min);
        assert!(
            best <= 1.5,
            "actual repeated/reversed Chromium paging differs by {best} points"
        );
    }
}

fn close(actual: f64, expected: f64, label: &str) {
    assert!(
        (actual - expected).abs() < 0.000_001,
        "{label}: {actual} != {expected}"
    );
}

fn compare(auto_hide: bool, actions: Vec<Value>) {
    let fixture = json!({"autoHide":auto_hide,"actions":actions});
    let mut child = Command::new("node")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/support/scrollbar.cjs"
        ))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(serde_json::to_string(&fixture).unwrap().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    let mut bar = Scrollbar::new(auto_hide, 0.);
    // The Source constructor's initial inert viewport.
    bar.update(200., 1000., 200., 0.);
    let mut pending = false;
    let mut now = 0.;
    let mut reduced = false;
    let mut scroll = 0.;
    for (i, (action, expected)) in actions.iter().zip(expected).enumerate() {
        now = action["now"].as_f64().unwrap_or(now);
        reduced = action["reduced"].as_bool().unwrap_or(reduced);
        if bar.expire(now) {
            // Source's hide timer also refreshes viewport geometry.
            let track = bar.target.unwrap().track_height + 4.;
            bar.update(bar.viewport_height, bar.content_height, track, scroll);
        }
        let mut effect = None;
        match action["type"].as_str().unwrap() {
            "update" => {
                scroll = action["scroll"].as_f64().unwrap();
                bar.update(
                    action["viewport"].as_f64().unwrap(),
                    action["content"].as_f64().unwrap(),
                    action["track"].as_f64().unwrap(),
                    scroll,
                );
            }
            "scroll" => {
                scroll = action["scroll"].as_f64().unwrap();
                bar.on_scroll(scroll, now, reduced);
            }
            "wheel" => bar.on_wheel(
                action["delta"].as_f64().unwrap(),
                action["mode"].as_u64().unwrap_or(0) as u8,
                now,
                reduced,
            ),
            "trackWheel" => {
                effect = bar.on_track_wheel(
                    action["delta"].as_f64().unwrap(),
                    action["mode"].as_u64().unwrap_or(0) as u8,
                    now,
                    reduced,
                )
            }
            "down" => {
                effect = bar.pointer_down(
                    action["y"].as_f64().unwrap(),
                    0.,
                    action["thumb"].as_bool().unwrap_or(false),
                    !action["right"].as_bool().unwrap_or(false),
                    now,
                )
            }
            "move" => {
                if let Some(position) = bar.pointer_move(action["y"].as_f64().unwrap()) {
                    scroll = position;
                }
            }
            "up" => bar.pointer_up(now),
            "tick" => {
                if pending {
                    pending = bar.tick(now, reduced);
                }
            }
            "time" => {}
            _ => unreachable!(),
        }
        if !pending && bar.animation_pending(now) {
            bar.wake(now);
            pending = true;
        }
        let target = bar.target.unwrap();
        for (field, actual) in [
            ("h", target.height),
            ("trackH", target.track_height),
            ("max", target.max),
            ("ratio", target.ratio),
        ] {
            close(
                actual,
                expected["target"][field].as_f64().unwrap(),
                &format!("case {i} target.{field}"),
            );
        }
        let geometry = bar.geometry(now).unwrap();
        for (index, actual) in [geometry.0, geometry.1].into_iter().enumerate() {
            close(
                actual,
                expected["geometry"][index].as_f64().unwrap(),
                &format!("case {i} geometry.{index}"),
            );
        }
        for index in 0..2 {
            close(
                bar.size[index],
                expected["size"][index].as_f64().unwrap(),
                &format!("case {i} size.{index}"),
            );
        }
        close(
            scroll,
            expected["scroll"].as_f64().unwrap(),
            &format!("case {i} scroll"),
        );
        assert_eq!(
            bar.visible,
            expected["visible"].as_bool().unwrap(),
            "case {i} visible"
        );
        assert_eq!(
            bar.active,
            expected["active"].as_bool().unwrap(),
            "case {i} active"
        );
        assert_eq!(
            bar.drag.is_some(),
            expected["drag"].is_object(),
            "case {i} drag"
        );
        if let Some(effect) = effect {
            close(
                effect,
                expected["effect"]["top"].as_f64().unwrap(),
                &format!("case {i} effect"),
            );
        } else {
            assert!(expected["effect"].is_null(), "case {i} unexpected effect");
        }
    }
}

#[test]
fn geometry_minimum_ratio_visibility_and_size_spring_match_unchanged_source() {
    let mut actions = vec![
        json!({"type":"update","viewport":500,"content":1000,"track":400,"scroll":0}),
        json!({"type":"scroll","scroll":250,"now":10}),
    ];
    for i in 1..=40 {
        actions.push(json!({"type":"tick","now":i*16}));
    }
    actions.extend([
        json!({"type":"update","viewport":500,"content":100000,"track":400,"scroll":99500,"now":650}),
        json!({"type":"tick","now":666}), json!({"type":"tick","now":5000,"reduced":true}),
        json!({"type":"update","viewport":500,"content":501,"track":400,"scroll":0,"now":5010}),
        json!({"type":"tick","now":5026}),
        json!({"type":"update","viewport":500,"content":502,"track":400,"scroll":20,"now":5040}),
    ]);
    compare(false, actions);
}

#[test]
fn wheel_arrival_force_squish_and_reduced_motion_match_unchanged_source() {
    compare(
        true,
        vec![
            json!({"type":"wheel","delta":-1,"mode":1,"now":100}),
            json!({"type":"tick","now":140}),
            json!({"type":"wheel","delta":-6,"mode":1,"now":160}),
            json!({"type":"tick","now":200}),
            json!({"type":"tick","now":300}),
            json!({"type":"wheel","delta":50,"now":500}),
            json!({"type":"scroll","scroll":800,"now":520}),
            json!({"type":"tick","now":570}),
            json!({"type":"wheel","delta":15,"now":600}),
            json!({"type":"tick","now":660}),
            json!({"type":"wheel","delta":100,"now":900,"reduced":true}),
            json!({"type":"tick","now":970}),
            json!({"type":"time","now":2000}),
        ],
    );
}

#[test]
fn paging_drag_wheel_conversion_and_hide_lifetime_match_unchanged_source() {
    compare(
        true,
        vec![
            json!({"type":"down","y":190,"now":10}),
            json!({"type":"down","thumb":true,"y":10,"now":20}),
            json!({"type":"time","now":1500}),
            json!({"type":"move","y":50,"now":1510}),
            json!({"type":"up","now":1520}),
            json!({"type":"time","now":2519}),
            json!({"type":"time","now":2520}),
            json!({"type":"scroll","scroll":400,"now":2600}),
            json!({"type":"down","y":0,"now":2610}),
            json!({"type":"trackWheel","delta":2,"mode":1,"now":2620}),
            json!({"type":"trackWheel","delta":-1,"mode":2,"now":2630}),
            json!({"type":"down","right":true,"thumb":true,"y":10,"now":2640}),
        ],
    );
    compare(
        false,
        vec![
            json!({"type":"trackWheel","delta":2,"now":10}),
            json!({"type":"wheel","delta":0,"now":20}),
        ],
    );
}
