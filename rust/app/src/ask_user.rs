//! Pure Source ask_user normalization and answer formatting; no UI or inference.
use crate::js_value::{string, truthy};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::LazyLock;
static SOURCE: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/ask-user.json"))
        .expect("recorded Source ask_user constants")
});
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub label: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub recommended: bool,
}
fn is_false(value: &bool) -> bool {
    !*value
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub question: String,
    pub header: String,
    pub options: Vec<Choice>,
    pub multi: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub picks: Vec<usize>,
    pub text: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub header: String,
    pub question: String,
    pub answer: String,
}
pub fn words(value: &Value) -> String {
    let text = if value.is_null() {
        String::new()
    } else {
        string(value)
    };
    text.split(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
pub fn normalize_text(text: &str) -> String {
    words(&Value::String(text.into()))
}
pub fn clean(raw: &Value) -> Vec<Question> {
    static RECOMMENDED: LazyLock<regress::Regex> = LazyLock::new(|| {
        regress::Regex::from_unicode(
            SOURCE["recommended"]
                .as_str()
                .unwrap()
                .encode_utf16()
                .map(u32::from),
            regress::Flags::from("i"),
        )
        .expect("Source recommendation regex")
    });
    static OTHER: LazyLock<regress::Regex> = LazyLock::new(|| {
        regress::Regex::from_unicode(
            SOURCE["other"].as_str().unwrap().chars().map(u32::from),
            regress::Flags::from("iu"),
        )
        .expect("Source Other regex")
    });
    raw.as_array()
        .into_iter()
        .flatten()
        .take(4)
        .filter_map(|item| {
            let question = words(&item["question"]);
            let header = words(&item["header"]);
            let mut count = 0;
            let header = header
                .chars()
                .take_while(|c| {
                    count += c.len_utf16();
                    count <= 24
                })
                .collect::<String>();
            let options = item["options"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|option| {
                    let (label, description) = if option.is_string() {
                        (words(option), String::new())
                    } else {
                        (words(&option["label"]), words(&option["description"]))
                    };
                    let units: Vec<_> = label.encode_utf16().collect();
                    let found = RECOMMENDED.find_from_ucs2(&units, 0).next();
                    let recommended = found.is_some();
                    let label = found
                        .map(|found| {
                            String::from_utf16(&units[..found.range.start])
                                .expect("suffix boundary")
                        })
                        .unwrap_or(label);
                    if label.is_empty() || OTHER.find(&label).is_some() {
                        return None;
                    }
                    Some(Choice {
                        label,
                        description,
                        recommended,
                    })
                })
                .take(4)
                .collect::<Vec<_>>();
            let question = if question.is_empty() {
                header.clone()
            } else {
                question
            };
            (!question.is_empty() && options.len() >= 2).then(|| Question {
                question,
                header,
                options,
                multi: truthy(
                    item.get("multiSelect")
                        .filter(|value| !value.is_null())
                        .unwrap_or(&item["multiple"]),
                ),
            })
        })
        .collect()
}
pub fn given(answer: &Answer) -> bool {
    !answer.picks.is_empty() || !answer.text.is_empty()
}
pub fn validate_answers(questions: &[Question], answers: &[Answer]) -> anyhow::Result<()> {
    anyhow::ensure!(
        questions.len() == answers.len(),
        "Answer count does not match the question deck"
    );
    for (question, answer) in questions.iter().zip(answers) {
        anyhow::ensure!(
            answer
                .picks
                .iter()
                .all(|index| *index < question.options.len()),
            "Answer choice is outside the question"
        );
    }
    Ok(())
}
pub fn phrase(question: &Question, answer: &Answer) -> anyhow::Result<String> {
    validate_answers(std::slice::from_ref(question), std::slice::from_ref(answer))?;
    Ok(answer
        .picks
        .iter()
        .map(|index| question.options[*index].label.clone())
        .chain(std::iter::once(answer.text.clone()))
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join(", "))
}
pub fn report(questions: &[Question], answers: &[Answer]) -> anyhow::Result<String> {
    validate_answers(questions, answers)?;
    if !answers.iter().any(given) {
        return Ok(SOURCE["skipped"].as_str().unwrap().into());
    }
    let lines=questions.iter().zip(answers).enumerate().map(|(index,(question,answer))|{
        let head=format!("{}. {}\n   ",index+1,question.question);
        if !given(answer){return format!("{head}Skipped: the user left this one to you. Choose what is most sensible and say what you chose.");}
        let picked=answer.picks.iter().map(|index|format!("\"{}\"",question.options[*index].label)).collect::<Vec<_>>().join(", ");
        format!("{head}{}{}{}",if picked.is_empty(){String::new()}else{format!("Chose: {picked}")},if !picked.is_empty()&&!answer.text.is_empty(){"; and wrote"}else if !answer.text.is_empty(){"Wrote in their own words"}else{""},if answer.text.is_empty(){String::new()}else{format!(": \"{}\"",answer.text)})
    }).collect::<Vec<_>>().join("\n");
    Ok(format!(
        "The user answered in the app:\n{lines}\n\nThe user sees their answers in the chat, so don't repeat them back. Go on with the task with these answers."
    ))
}
pub fn record(questions: &[Question], answers: &[Answer]) -> anyhow::Result<Vec<Record>> {
    validate_answers(questions, answers)?;
    questions
        .iter()
        .zip(answers)
        .map(|(question, answer)| {
            Ok(Record {
                header: question.header.clone(),
                question: question.question.clone(),
                answer: if given(answer) {
                    phrase(question, answer)?
                } else {
                    String::new()
                },
            })
        })
        .collect()
}
pub fn schema() -> Value {
    SOURCE["schema"].clone()
}
pub fn error(kind: &str) -> Option<&'static str> {
    SOURCE["errors"][kind].as_str()
}
