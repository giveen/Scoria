use scoria::look;
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn original_look_colors_aliases_order_and_keyboard_match() {
    let mut cases = vec![];
    for theme in ["dark", "light"] {
        for bubble in look::options("bubble", theme) {
            for ground in look::options("ground", theme) {
                for part in ["bubble", "ground"] {
                    let key = ["ArrowRight", "ArrowLeft", "ArrowDown", "ArrowUp", "Home"]
                        [cases.len() % 5];
                    cases.push(json!({"theme":theme,"part":part,"key":key,"saved":{theme:{"bubble":bubble.id,"ground":ground.id}}}));
                }
            }
        }
    }
    for theme in ["dark", "light"] {
        for part in ["bubble", "ground"] {
            for id in ["midnight", "rose", "forest", "pearl", "snow", "invalid"] {
                cases.push(
                    json!({"theme":theme,"part":part,"key":"ArrowRight","saved":{theme:{part:id}}}),
                );
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/look.cjs"))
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
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(expected.len(), cases.len());
    for (case, expected) in cases.iter().zip(expected) {
        let theme = case["theme"].as_str().unwrap();
        let part = case["part"].as_str().unwrap();
        let key = case["key"].as_str().unwrap();
        let saved = &case["saved"];
        let actual: Vec<Value> = look::options(part, theme)
            .iter()
            .map(|item| {
                let mut value = json!({"id":item.id});
                if let Some(bg) = item.bg {
                    value["bg"] = json!(bg)
                }
                if let Some(fg) = item.fg {
                    value["fg"] = json!(fg)
                }
                value
            })
            .collect();
        assert_eq!(json!(actual), expected["options"], "{case}");
        let (order, forward) = look::order(saved, theme, part);
        assert_eq!(
            json!(
                order
                    .iter()
                    .map(|item| item.id.as_str())
                    .collect::<Vec<_>>()
            ),
            expected["order"],
            "{case}"
        );
        assert_eq!(json!(forward), expected["forward"], "{case}");
        let picked = look::pick(saved, theme, part);
        assert_eq!(json!(picked), expected["picked"], "{case}");
        let next = look::arrow(saved, theme, part, key);
        assert_eq!(json!(next.is_some()), expected["prevented"], "{case}");
        assert_eq!(json!(next.unwrap_or(picked)), expected["next"], "{case}");
    }
}
