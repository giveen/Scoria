use scoria::waiting_text;
use serde_json::Value;
use sha2::{Digest, Sha256};

fn source() -> Value {
    let value: Value = serde_json::from_str(include_str!("support/account-waiting.json")).unwrap();
    for (file, hash) in value["owners"].as_object().unwrap() {
        let bytes = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(file),
        )
        .unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(bytes)),
            hash.as_str().unwrap(),
            "Recapture actual browser styles after changing {file}"
        );
    }
    value
}
#[test]
fn actual_browser_background_positions_match_native_curve_and_repeat() {
    let source = source();
    let wave = &source["wave"];
    assert_eq!(wave["duration"], "1.9s");
    assert_eq!(waiting_text::DURATION_MS, 1900);
    assert_eq!(wave["easing"], "cubic-bezier(0.45, 0.05, 0.55, 0.95)");
    assert_eq!(wave["size"], "250% 100%");
    for sample in wave["samples"].as_array().unwrap() {
        let milliseconds = sample["milliseconds"].as_f64().unwrap();
        let phase = milliseconds.rem_euclid(waiting_text::DURATION_MS as f64)
            / waiting_text::DURATION_MS as f64;
        assert!(
            (waiting_text::position(phase) - sample["position"].as_f64().unwrap()).abs() < 0.000003,
            "{sample}"
        );
    }
    // These are the original computed gradient's alpha stops, not a whole-word
    // opacity pulse. At half-time the trough is at the middle of the text.
    let image = wave["image"].as_str().unwrap();
    assert!(
        image.contains("0.58) 34%") && image.contains("0.14) 50%") && image.contains("0.58) 66%")
    );
    assert!((waiting_text::alpha(0.5, 0.5) - 0.14).abs() < 0.000001);
    assert!((waiting_text::alpha(0., 0.5) - 0.58).abs() < 0.000001);
    assert!((waiting_text::alpha(1., 0.5) - 0.58).abs() < 0.000001);
    assert!(waiting_text::alpha(0.1, 0.25) < waiting_text::alpha(0.9, 0.25));
    assert!(waiting_text::alpha(0.9, 0.75) < waiting_text::alpha(0.1, 0.75));
    for x in [f64::NAN, f64::INFINITY, -1., 0., 0.5, 1., 2.] {
        for phase in [f64::NAN, -1., 0., 0.1, 0.5, 0.9, 1., 2.] {
            assert!((0.14..=0.58).contains(&waiting_text::alpha(x, phase)));
        }
    }
}
#[test]
fn actual_theme_tokens_and_stable_account_row_height_are_retained() {
    let source = source();
    let color = |value: &Value| {
        value
            .as_str()
            .unwrap()
            .split(',')
            .map(|part| part.trim().parse::<u32>().unwrap())
            .fold(0, |rgb, value| (rgb << 8) | value)
    };
    for theme in ["light", "dark", "basalt"] {
        let got = waiting_text::colors(theme, false);
        let want = &source["colors"][theme];
        assert_eq!(got.foreground, color(&want["foreground"]));
        assert_eq!(got.success, color(&want["success"]));
        assert_eq!(got.danger, color(&want["danger"]));
    }
    assert_eq!(
        waiting_text::colors("system", false),
        waiting_text::colors("light", false)
    );
    assert_eq!(
        waiting_text::colors("system", true),
        waiting_text::colors("dark", false)
    );
    let geometry = &source["geometry"];
    for state in ["idle", "waiting"] {
        assert_eq!(geometry[state]["row"]["height"], 36);
        assert_eq!(geometry[state]["row"]["minHeight"], "36px");
        assert_eq!(geometry[state]["keyRow"]["height"], 36);
    }
    assert_eq!(
        geometry["idle"]["keyRow"]["y"],
        geometry["waiting"]["keyRow"]["y"]
    );
}
