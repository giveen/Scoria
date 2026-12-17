//! Source-compatible pure plan state. No process, provider or filesystem effects.
use crate::js_value::{self, string, truthy};
use serde_json::{Value, json};
use std::sync::LazyLock;
pub mod proof;
static SOURCE: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/plan.json")).expect("recorded plan constants")
});
pub(crate) fn js_regex(pattern: &str, icase: bool, multi: bool) -> regex::Regex {
    let pattern=pattern.replace(r"\s",r"[\t\n\x0b\x0c\r \u{a0}\u{1680}\u{2000}-\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{feff}]").replace(r"\S",r"[^\t\n\x0b\x0c\r \u{a0}\u{1680}\u{2000}-\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{feff}]").replace(r"\b",r"(?-u:\b)").replace(r"\w",r"[A-Za-z0-9_]").replace(r"\d",r"[0-9]");
    regex::RegexBuilder::new(&pattern)
        .case_insensitive(icase)
        .multi_line(multi)
        .build()
        .expect("fixed Source expression")
}
pub fn is_check(command: &str) -> bool {
    static CHECK: LazyLock<regress::Regex> = LazyLock::new(|| {
        regress::Regex::from_unicode(
            SOURCE["check"]
                .as_str()
                .unwrap()
                .encode_utf16()
                .map(u32::from),
            regress::Flags::from("im"),
        )
        .expect("Source check expression")
    });
    CHECK
        .find_from_ucs2(&command.encode_utf16().collect::<Vec<_>>(), 0)
        .next()
        .is_some()
}
pub fn saw(conv: &mut Value, call: &Value) -> bool {
    let name = call["name"].as_str().unwrap_or_default();
    if matches!(
        name,
        "plan" | "record" | "memory" | "notepad" | "routine" | "calendar" | "skill"
    ) || !truthy(&call["worked"])
    {
        return false;
    }
    let previous = conv
        .get("planWork")
        .filter(|value| truthy(value))
        .cloned()
        .unwrap_or(json!(0));
    conv["planWork"] = if matches!(
        previous,
        Value::String(_) | Value::Array(_) | Value::Object(_)
    ) {
        json!(format!("{}1", string(&previous)))
    } else {
        js_value::number(js_value::numeric(Some(&previous)).unwrap_or(0.) + 1.)
    };
    if !truthy(&call["shell"]) {
        return true;
    }
    let args: Value =
        serde_json::from_str(call["args"].as_str().unwrap_or("{}")).unwrap_or(Value::Null);
    let command = args
        .get("command")
        .filter(|v| truthy(v))
        .map(string)
        .unwrap_or_default();
    if is_check(&command) {
        let output = call["output"].as_str().unwrap_or_default();
        let code = proof::exit_code(output);
        conv["planCheck"] = json!({"command":prefix(&clean(&json!(command)),120),"code":code});
    }
    true
}
pub fn open(plan: &Value) -> Vec<Value> {
    plan.get("steps")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|step| step["state"] == "open")
        .cloned()
        .collect()
}
pub fn finished(plan: &Value) -> bool {
    plan["steps"]
        .as_array()
        .is_some_and(|steps| !steps.is_empty())
        && open(plan).is_empty()
}
pub fn current(plan: &Value) -> Value {
    open(plan).into_iter().next().unwrap_or(Value::Null)
}
pub fn tally(plan: &Value) -> Value {
    let steps = plan["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|step| step["state"] != "dropped")
        .collect::<Vec<_>>();
    json!({"done":steps.iter().filter(|step|step["state"]=="done").count(),"total":steps.len()})
}
pub fn lines(plan: &Value) -> String {
    let mut underway = false;
    plan["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(index, step)| {
            let text = format!(
                "{}. {}",
                index + 1,
                step.get("text").map(string).unwrap_or("undefined".into())
            );
            match step["state"].as_str() {
                Some("done") => format!(
                    "✓ {text} — {}",
                    step.get("proof").map(string).unwrap_or("undefined".into())
                ),
                Some("dropped") => format!(
                    "✗ {text} — dropped: {}",
                    step.get("reason").map(string).unwrap_or("undefined".into())
                ),
                _ => {
                    if !underway && step["state"] == "open" {
                        underway = true;
                        format!("→ {text} (under way)")
                    } else {
                        format!("○ {text}")
                    }
                }
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}
pub fn seen(content: &Value) -> String {
    content
        .as_str()
        .and_then(|text| {
            text.rsplit_once("\nThe plan now:\n")
                .map(|(_, tail)| tail.to_owned())
        })
        .unwrap_or_default()
}
pub(crate) fn clean(value: &Value) -> String {
    let text = if value.is_null() {
        String::new()
    } else {
        string(value)
    };
    static SPACE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"[\t\n\x0b\x0c\r \u{a0}\u{1680}\u{2000}-\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{feff}]+").unwrap()
    });
    SPACE.replace_all(&text, " ").trim_matches(' ').to_owned()
}
pub(crate) fn prefix(text: &str, limit: usize) -> String {
    let mut units = 0;
    text.chars()
        .take_while(|ch| {
            units += ch.len_utf16();
            units <= limit
        })
        .collect()
}
pub fn answer(text: &Value) -> bool {
    let text = if truthy(text) {
        string(text)
    } else {
        String::new()
    };
    static MEDIA: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"```(?:widget|mermaid)\b|!\[[^\]]*\]\(|ogpic://").unwrap()
    });
    static CODE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?s)```.*?```").unwrap());
    MEDIA.is_match(&text)
        || clean(&json!(CODE.replace_all(&text, " ").as_ref()))
            .encode_utf16()
            .count()
            >= 240
}
fn text(key: &str, values: &[(&str, String)]) -> String {
    static TOKEN: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\{(n|list|command|code)\}").unwrap());
    TOKEN
        .replace_all(
            SOURCE["text"][key].as_str().expect("plan text"),
            |capture: &regex::Captures<'_>| {
                values
                    .iter()
                    .find(|(key, _)| *key == &capture[1])
                    .map(|(_, value)| value.clone())
                    .unwrap_or_else(|| capture[0].into())
            },
        )
        .into_owned()
}
pub fn apply(plan: &Value, args: &Value, context: &Value, now: u64) -> anyhow::Result<Value> {
    let refuse = |text: String| json!({"plan":null,"text":text});
    let reply = |next: Value, text: String| json!({"text":format!("{text}\n\nThe plan now:\n{}",lines(&next)),"plan":next});
    let action = args
        .get("action")
        .filter(|value| truthy(value))
        .map(string)
        .unwrap_or_default();
    let action = action.as_str();
    let names = || {
        let values = match &args["steps"] {
            Value::Array(values) => values.clone(),
            Value::String(value) => value.split('\n').map(|part| json!(part)).collect(),
            _ => vec![],
        };
        values
            .iter()
            .map(clean)
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
    };
    if action == "start" {
        let steps = names();
        if !(2..=10).contains(&steps.len()) {
            return Ok(refuse(text("count", &[])));
        }
        if let Some(index) = steps
            .iter()
            .position(|step| step.encode_utf16().count() > 90)
        {
            return Ok(refuse(text("long", &[("n", (index + 1).to_string())])));
        }
        anyhow::ensure!(
            !truthy(plan) || plan.get("steps").is_some_and(Value::is_array),
            "Plan steps must be an array"
        );
        let left = open(plan);
        if !left.is_empty() && clean(&args["reason"]).is_empty() {
            let all = plan["steps"]
                .as_array()
                .ok_or_else(|| anyhow::anyhow!("Plan steps must be an array"))?;
            let list = all
                .iter()
                .enumerate()
                .filter(|(_, step)| step["state"] == "open")
                .map(|(index, step)| format!("{}. {}", index + 1, string(&step["text"])))
                .collect::<Vec<_>>()
                .join("; ");
            return Ok(refuse(text("replace", &[("list", list)])));
        }
        let mut number = now;
        let mut digits = vec![];
        loop {
            digits.push(char::from_digit((number % 36) as u32, 36).unwrap());
            number /= 36;
            if number == 0 {
                break;
            }
        }
        return Ok(reply(
            json!({"id":format!("p{}",digits.into_iter().rev().collect::<String>()),"made":now,"steps":steps.into_iter().map(|text|json!({"text":text,"state":"open"})).collect::<Vec<_>>(),"wait":""}),
            text("started", &[]),
        ));
    }
    if !matches!(action, "done" | "drop" | "add" | "wait") {
        return Ok(refuse(text("action", &[])));
    }
    if !truthy(plan) {
        return Ok(refuse(text("none", &[])));
    }
    anyhow::ensure!(plan.is_object(), "Plan must be an object");
    let mut next = plan.clone();
    next["wait"] = json!("");
    let count = next["steps"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("Plan steps must be an array"))?
        .len();
    if matches!(action, "done" | "drop") {
        let n = js_value::numeric(args.get("step")).unwrap_or(f64::NAN);
        if !n.is_finite() || n.fract() != 0. || n < 1. || n > count as f64 {
            return Ok(refuse(text(
                "step",
                &[(
                    "n",
                    args.get("step")
                        .filter(|value| !value.is_null())
                        .map(string)
                        .unwrap_or_default(),
                )],
            )));
        }
        let index = n as usize - 1;
        let number = (index + 1).to_string();
        if next["steps"][index]["state"] != "open" {
            return Ok(refuse(text("closed", &[("n", number)])));
        }
        if action == "done" {
            let proof = clean(&args["proof"]);
            static HOLLOW: LazyLock<regress::Regex> = LazyLock::new(|| {
                regress::Regex::from_unicode(
                    SOURCE["hollow"]
                        .as_str()
                        .unwrap()
                        .encode_utf16()
                        .map(u32::from),
                    regress::Flags::from("i"),
                )
                .expect("Source hollow expression")
            });
            if proof.encode_utf16().count() < 12
                || HOLLOW
                    .find_from_ucs2(&proof.encode_utf16().collect::<Vec<_>>(), 0)
                    .next()
                    .is_some()
            {
                return Ok(refuse(text("proof", &[])));
            }
            if !truthy(&context["work"]) && !truthy(&context["answered"]) {
                return Ok(refuse(text("idle", &[("n", number)])));
            }
            let code = context["check"].get("code");
            if truthy(&context["check"])
                && code.is_none_or(|value| !value.is_null() && value.as_f64() != Some(0.))
            {
                return Ok(refuse(text(
                    "failed",
                    &[
                        (
                            "command",
                            context["check"]
                                .get("command")
                                .map(string)
                                .unwrap_or("undefined".into()),
                        ),
                        ("code", code.map(string).unwrap_or("undefined".into())),
                    ],
                )));
            }
            next["steps"][index]["state"] = json!("done");
            next["steps"][index]["proof"] = json!(prefix(&proof, 400));
        } else {
            let reason = clean(&args["reason"]);
            if reason.is_empty() {
                return Ok(refuse(text("reason", &[])));
            }
            next["steps"][index]["state"] = json!("dropped");
            next["steps"][index]["reason"] = json!(prefix(&reason, 400));
        }
        let mut said = text(
            if action == "done" {
                "closedStep"
            } else {
                "dropped"
            },
            &[("n", number)],
        );
        if finished(&next) {
            said.push(' ');
            said.push_str(&text(
                if truthy(&context["answered"]) {
                    "lastAnswered"
                } else {
                    "last"
                },
                &[],
            ));
        }
        return Ok(reply(next, said));
    }
    if action == "add" {
        let steps = names();
        if steps.is_empty() {
            return Ok(refuse(text("empty", &[])));
        }
        if let Some(index) = steps
            .iter()
            .position(|step| step.encode_utf16().count() > 90)
        {
            return Ok(refuse(text(
                "long",
                &[("n", (count + index + 1).to_string())],
            )));
        }
        if count + steps.len() > 14 {
            return Ok(refuse(text("most", &[])));
        }
        let after = js_value::numeric(args.get("after")).unwrap_or(f64::NAN);
        let at = if after.is_finite() && after.fract() == 0. && after >= 0. && after <= count as f64
        {
            after as usize
        } else {
            count
        };
        next["steps"].as_array_mut().unwrap().splice(
            at..at,
            steps
                .into_iter()
                .map(|text| json!({"text":text,"state":"open"})),
        );
        return Ok(reply(next, text("added", &[])));
    }
    let reason = clean(&args["reason"]);
    if reason.is_empty() {
        return Ok(refuse(text("reason", &[])));
    }
    next["wait"] = json!(prefix(&reason, 400));
    Ok(reply(next, text("waits", &[])))
}
