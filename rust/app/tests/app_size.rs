#[path = "../src/app_size.rs"]
mod app_size;
use app_size::{Choice, Rect, Room};
use scoria::store;
use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

fn numbers(value: Value) -> Value {
    match value {
        Value::Number(value) => Value::from(value.as_f64().unwrap()),
        Value::Array(values) => Value::Array(values.into_iter().map(numbers).collect()),
        Value::Object(values) => Value::Object(
            values
                .into_iter()
                .map(|(key, value)| (key, numbers(value)))
                .collect(),
        ),
        value => value,
    }
}

#[test]
fn original_whole_app_size_arithmetic_and_saved_choices_match() {
    let mut cases = Vec::new();
    for (width, height) in [
        (1920., 1080.),
        (3840., 2160.),
        (3440., 1440.),
        (1280., 720.),
        (5120., 2880.),
        (800., 600.),
        (2016., 1134.),
        (1968., 1107.),
        (2064., 1161.),
        (10000., 6000.),
    ] {
        for choice in [
            json!("auto"),
            json!(0.8),
            json!(1.25),
            json!(3),
            json!("1.5"),
            json!(1.2),
            Value::Null,
        ] {
            for now in [0.8, 1., 1.025, 1.25, 2.5, 3.] {
                for direction in [-1., 0., 1.] {
                    for split in [false, true] {
                        cases.push(json!({"room":{"width":width,"height":height},"choice":choice,"now":now,"direction":direction,"split":split,"width":1280,"height":840}));
                    }
                }
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/app_size.cjs"))
        .arg(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Feed concurrently: the source fixture's output may exceed a pipe's buffer.
    let mut stdin = child.stdin.take().unwrap();
    let bytes = serde_json::to_vec(&cases).unwrap();
    let writer = std::thread::spawn(move || stdin.write_all(&bytes).unwrap());
    let output = child.wait_with_output().unwrap();
    writer.join().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let original: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(original.len(), cases.len());
    for (case, expected) in cases.iter().zip(original) {
        let room = Room {
            width: case["room"]["width"].as_f64().unwrap(),
            height: case["room"]["height"].as_f64().unwrap(),
        };
        let picked = Choice::from_value(&case["choice"]);
        let choice = picked.unwrap_or_default();
        assert_eq!(Choice::from_value(&choice.value()), Some(choice));
        let now = case["now"].as_f64().unwrap();
        let minimum = app_size::minimum(now, room, case["split"].as_bool().unwrap());
        let (zoom, initial) = app_size::initial(choice, room, 1280., 840.);
        let after = app_size::step(now, case["direction"].as_f64().unwrap())
            .unwrap_or(choice)
            .zoom(room);
        let adjusted = app_size::adjusted_bounds(
            Rect {
                x: room.width - 300.,
                y: room.height - 200.,
                width: 600.,
                height: 400.,
            },
            Rect {
                x: -100.,
                y: 20.,
                width: room.width,
                height: room.height,
            },
            app_size::minimum(after, room, case["split"].as_bool().unwrap()),
            case["split"].as_bool().unwrap(),
        )
        .map(|rect| json!({"x":rect.x,"y":rect.y,"width":rect.width,"height":rect.height}));
        let native = json!({"valid":picked.is_some(),"before":choice.zoom(room),"fit":app_size::fit(room),"minimum":{"width":minimum.width,"height":minimum.height},"initial":{"zoom":zoom,"width":initial.width,"height":initial.height},"after":after,"titleBar":(36.*now).round(),"adjusted":adjusted});
        assert_eq!(numbers(native), numbers(expected), "{case}");
    }
    println!("{} original whole-app size cases matched", cases.len());
}

#[test]
fn profile_choice_is_checked_and_failed_saves_preserve_the_old_choice() {
    let profile = std::env::temp_dir().join(format!("scoria-size-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&profile).unwrap();
    let store = store::Store::new(profile.clone());
    assert_eq!(Choice::load(&store), Choice::Auto);
    Choice::Manual(1.5).save(&store).unwrap();
    assert_eq!(Choice::load(&store), Choice::Manual(1.5));
    assert_eq!(store.read("size").unwrap(), Some(json!({"choice":1.5})));
    assert!(Choice::Manual(1.2).save(&store).is_err());
    assert_eq!(Choice::load(&store), Choice::Manual(1.5));
    std::fs::write(profile.join("size.json"), b"broken JSON").unwrap();
    assert_eq!(Choice::load(&store), Choice::Auto);
    std::fs::remove_file(profile.join("size.json")).unwrap();
    std::fs::create_dir(profile.join("size.json")).unwrap();
    assert!(Choice::Manual(2.).save(&store).is_err());
    assert!(profile.join("size.json").is_dir());
    std::fs::remove_dir_all(profile).unwrap();
}
