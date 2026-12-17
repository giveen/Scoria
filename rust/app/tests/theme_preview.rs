use scoria::theme_preview;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn original_theme_colors_and_arrow_selection_match() {
    let cases: Vec<_> = ["basalt", "dark", "light", "system", "invalid"]
        .into_iter()
        .flat_map(|choice| {
            [
                "ArrowRight",
                "ArrowDown",
                "ArrowLeft",
                "ArrowUp",
                "Home",
                "End",
                " ",
            ]
            .into_iter()
            .map(move |key| json!({"choice":choice,"key":key}))
        })
        .collect();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/theme_preview.cjs"))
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
        .write_all(serde_json::to_string(&cases).unwrap().as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let expected: Value = serde_json::from_slice(&result.stdout).unwrap();
    for name in ["basalt", "dark", "light"] {
        let mut actual = serde_json::to_value(theme_preview::colors(name).unwrap()).unwrap();
        let mut source = expected["colors"][name].clone();
        assert!(
            (actual["shadow"].as_f64().unwrap() - source["shadow"].as_f64().unwrap()).abs() < 1e-6
        );
        actual.as_object_mut().unwrap().remove("shadow");
        source.as_object_mut().unwrap().remove("shadow");
        assert_eq!(actual, source, "{name}");
    }
    for (case, expected) in cases.iter().zip(expected["keys"].as_array().unwrap()) {
        let next = theme_preview::arrow(
            case["choice"].as_str().unwrap(),
            case["key"].as_str().unwrap(),
        );
        assert_eq!(
            json!({"picked":next,"prevented":next.is_some()}),
            *expected,
            "{case}"
        );
    }
}

#[test]
fn preview_images_are_bounded_valid_svg_with_unique_nested_gradient_ids() {
    for choice in theme_preview::CHOICES {
        for width in [80., 125.5] {
            for scale in [1., 2.] {
                for bubble in [None, Some(0x2f4a3c)] {
                    for mark in [None, Some((0x151a1f, 0xff7a3d, 0x0e1114))] {
                        let svg = theme_preview::svg(choice, width, scale, bubble, mark).unwrap();
                        let mut reader = quick_xml::Reader::from_str(&svg);
                        let mut ids = BTreeSet::new();
                        let mut saw_ghost = false;
                        loop {
                            match reader.read_event().unwrap() {
                                quick_xml::events::Event::Start(element)
                                | quick_xml::events::Event::Empty(element) => {
                                    for attribute in element.attributes() {
                                        let attribute = attribute.unwrap();
                                        if attribute.key.as_ref() == b"id" {
                                            assert!(
                                                ids.insert(attribute.value.into_owned()),
                                                "duplicate gradient id"
                                            );
                                        }
                                    }
                                    if element.name().as_ref() == b"polygon" {
                                        saw_ghost = true;
                                    }
                                }
                                quick_xml::events::Event::Eof => break,
                                _ => {}
                            }
                        }
                        assert!(saw_ghost);
                        if choice == "system" {
                            assert!(svg.contains("clip-path=\"url(#diagonal)\""));
                        }
                    }
                }
            }
        }
    }
    for width in [f32::NAN, f32::INFINITY, -1., 0., 10000.] {
        assert!(theme_preview::svg("basalt", width, 1., None, None).is_none());
    }
    assert!(theme_preview::svg("invalid", 125., 1., None, None).is_none());
}
