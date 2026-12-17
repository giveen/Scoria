use serde_json::Value;
use std::sync::LazyLock;
static SCHEMA: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../assets/rules-schema.json"))
        .expect("recorded original Rules schema")
});
pub fn schema() -> &'static Value {
    &SCHEMA
}
pub(crate) fn event(event: &str) -> Option<&'static Value> {
    SCHEMA["events"].get(event)
}
pub(crate) fn operator(op: &str) -> bool {
    SCHEMA["ops"].as_array().unwrap().iter().any(|v| v == op)
}
