//! App-owned helper foundation. The agent loop advertises these tools only when
//! the application supplies a helper runtime and conversation handle.
pub mod runner;
pub mod runtime;
pub mod state;
pub mod store;
use serde_json::Value;
use std::sync::LazyLock;
static SOURCE: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/helpers.json"))
        .expect("Recorded Source helpers")
});
pub fn schemas() -> Vec<Value> {
    SOURCE["schemas"]
        .as_array()
        .expect("Source helper schemas")
        .clone()
}
pub fn is_tool(name: &str) -> bool {
    [
        "spawn_agent",
        "wait_agent",
        "send_message",
        "interrupt_agent",
        "list_agents",
    ]
    .contains(&name)
}
/// Source `# Helpers` prompt section, used only when helpers are enabled.
pub fn prompt() -> &'static str {
    r#"# Helpers
- When you have the spawn_agent tool, you can hand parts of a task to helpers: agents like you, on your model, that work at the same time as you in the same folder. Decide it yourself, whatever the effort: no one has to ask for it.
- Hand a part out when the task has parts that can go on at the same time without waiting for each other, each with files of its own: several pages or sections of a site, several sources to research or compare, tests to write while you build, a check of the result at several widths or in several browsers. Or when a part is a long read or search whose details would crowd your own conversation: the helper reads it all and reports the gist.
- Keep it yourself when the task is small, a single change, a question or a quick fact; when each part needs the one before; or when two parts would change the same files. One helper for a part you would finish in a few steps costs more than it saves.
- At most four helpers at once. Give each a part with files of its own and a message that holds everything, since it knows nothing else: the goal, the files and places, what done looks like and how to check it, what is not its part. Name the part in a few words of the user's language: the user sees that name.
- While they work, do your own part, not theirs. Helpers go on after your turn ends, and the user can talk to you meanwhile: when your own part is done and nothing else is left before their results, end your turn with a line on what is under way. Their reports come to you by themselves, at your next step or in a new turn the app starts for you once they have all finished; then go on from there. Wait for them with wait_agent only when your next step needs a result now.
- Read every report, and look at what they made yourself before you build on it or tell the user: their work is yours to answer for. Send a helper a correction with send_message, stop one with interrupt_agent.
- A helper the user stopped (End, or its own Stop) keeps its conversation. When the user wants the work to go on, send it on with send_message and it goes on from where it stopped; don't start a new one for the same part. Leave it stopped when the user moved on.
- Tell the user in a line which parts you handed to helpers. They see the helpers at work at the top of the chat, and may write to one or stop one."#
}
pub fn kept(name: &str) -> bool {
    SOURCE["kept"]
        .as_array()
        .unwrap()
        .iter()
        .any(|value| value == name)
}
pub fn limit(name: &str) -> f64 {
    SOURCE["limits"][name]
        .as_f64()
        .expect("Source helper limit")
}
pub fn note(name: &str, values: &[(&str, &str)]) -> String {
    let mut source = SOURCE["notes"][name].as_str().unwrap_or_default();
    let mut out = String::new();
    while !source.is_empty() {
        let next = values
            .iter()
            .filter_map(|(key, value)| {
                let marker = SOURCE["markers"][*key].as_str()?;
                source.find(marker).map(|at| (at, marker, *value))
            })
            .min_by_key(|(at, _, _)| *at);
        let Some((at, marker, value)) = next else {
            out.push_str(source);
            break;
        };
        out.push_str(&source[..at]);
        out.push_str(value);
        source = &source[at + marker.len()..];
    }
    out
}
