//! Model-facing resource/prompt adapters over connected, user-approved MCP clients.
use crate::{
    localization::{js_string, js_truthy},
    mcp::McpClient,
};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, atomic::AtomicBool},
};

#[derive(Default)]
pub struct Catalog {
    resources: Vec<Value>,
    prompts: Vec<Value>,
}

pub fn is_helper(name: &str) -> bool {
    matches!(
        name,
        "mcp_list_resources" | "mcp_read_resource" | "mcp_list_prompts" | "mcp_get_prompt"
    )
}

pub fn supports(client: &McpClient, capability: &str) -> Result<bool> {
    let snapshot = client.snapshot()?;
    Ok(snapshot["status"] == "connected" && snapshot["capabilities"].get(capability).is_some())
}

fn own(mut item: Value, id: &str, name: &Value) -> Result<Value> {
    let object = item
        .as_object_mut()
        .context("MCP catalogue item must be an object")?;
    object.insert("serverId".into(), json!(id));
    object.insert("serverName".into(), name.clone());
    Ok(item)
}

fn project(items: &[Value], fields: &[&str]) -> Value {
    json!(
        items
            .iter()
            .map(|item| {
                let mut row = serde_json::Map::new();
                for field in fields {
                    if let Some(value) = item.get(*field) {
                        row.insert((*field).to_owned(), value.clone());
                    }
                }
                Value::Object(row)
            })
            .collect::<Vec<_>>()
    )
}

pub fn resource_text(result: &Value) -> String {
    let parts = result["contents"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|content| {
            if js_truthy(&content["text"]) {
                js_string(&content["text"])
            } else {
                let mime = if js_truthy(&content["mimeType"]) {
                    js_string(&content["mimeType"])
                } else {
                    "binary".into()
                };
                format!("[{mime} blob]")
            }
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    if parts.is_empty() {
        "(empty resource)".into()
    } else {
        parts
    }
}

pub fn prompt_text(result: &Value) -> Result<String> {
    let empty = json!({});
    let value = if js_truthy(&result["messages"]) {
        &result["messages"]
    } else if js_truthy(result) {
        result
    } else {
        &empty
    };
    Ok(serde_json::to_string_pretty(value)?)
}

impl Catalog {
    pub fn discover(
        clients: &BTreeMap<String, Arc<McpClient>>,
        cancel: &AtomicBool,
    ) -> Result<Self> {
        let mut catalog = Self::default();
        for (id, client) in clients {
            let snapshot = client.snapshot()?;
            if supports(client, "resources")? {
                catalog.resources.extend(
                    client
                        .resources(cancel)?
                        .into_iter()
                        .map(|item| own(item, id, &snapshot["name"]))
                        .collect::<Result<Vec<_>>>()?,
                );
            }
            if supports(client, "prompts")? {
                catalog.prompts.extend(
                    client
                        .prompts(cancel)?
                        .into_iter()
                        .map(|item| own(item, id, &snapshot["name"]))
                        .collect::<Result<Vec<_>>>()?,
                );
            }
        }
        Ok(catalog)
    }

    pub fn schemas(&self) -> Vec<Value> {
        let mut schemas = Vec::new();
        let server = json!({"type":"string","description":"MCP server name or id"});
        if !self.resources.is_empty() {
            schemas.push(json!({"type":"function","function":{"name":"mcp_list_resources","description":"List readable resources exposed by connected MCP servers.","parameters":{"type":"object","properties":{},"required":[]}}}));
            schemas.push(json!({"type":"function","function":{"name":"mcp_read_resource","description":"Read an MCP resource by its server name or id and URI.","parameters":{"type":"object","properties":{"server":server,"uri":{"type":"string","description":"Resource URI"}},"required":["server","uri"]}}}));
        }
        if !self.prompts.is_empty() {
            schemas.push(json!({"type":"function","function":{"name":"mcp_list_prompts","description":"List reusable prompt templates exposed by connected MCP servers.","parameters":{"type":"object","properties":{},"required":[]}}}));
            schemas.push(json!({"type":"function","function":{"name":"mcp_get_prompt","description":"Fetch an MCP prompt template by server name or id and prompt name.","parameters":{"type":"object","properties":{"server":server,"name":{"type":"string","description":"Prompt name"},"arguments":{"type":"object","description":"Prompt arguments object"}},"required":["server","name"]}}}));
        }
        schemas
    }

    pub fn execute(
        &self,
        name: &str,
        args: &Value,
        clients: &BTreeMap<String, Arc<McpClient>>,
        cancel: &AtomicBool,
    ) -> Result<Value> {
        match name {
            "mcp_list_resources" => Ok(json!(serde_json::to_string_pretty(&project(
                &self.resources,
                &["serverId", "serverName", "uri", "name", "mimeType"]
            ))?)),
            "mcp_list_prompts" => Ok(json!(serde_json::to_string_pretty(&project(
                &self.prompts,
                &["serverId", "serverName", "name", "description", "arguments"]
            ))?)),
            "mcp_read_resource" | "mcp_get_prompt" => {
                let server = if js_truthy(&args["server"]) {
                    js_string(&args["server"])
                } else {
                    String::new()
                };
                let items = if name == "mcp_read_resource" {
                    &self.resources
                } else {
                    &self.prompts
                };
                let id = items
                    .iter()
                    .find(|item| item["serverId"] == server || item["serverName"] == server)
                    .and_then(|item| item["serverId"].as_str())
                    .unwrap_or(&server);
                let client = clients.get(id).context("MCP server is not connected.")?;
                let value = |key: &str| {
                    if js_truthy(&args[key]) {
                        js_string(&args[key])
                    } else {
                        String::new()
                    }
                };
                if name == "mcp_read_resource" {
                    Ok(json!(resource_text(
                        &client.read_resource(&value("uri"), cancel)?
                    )))
                } else {
                    let arguments = if js_truthy(&args["arguments"]) {
                        args["arguments"].clone()
                    } else {
                        json!({})
                    };
                    Ok(json!(prompt_text(&client.get_prompt(
                        &value("name"),
                        arguments,
                        cancel
                    )?)?))
                }
            }
            _ => bail!("Unknown MCP helper {name}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf, process::Command};

    #[test]
    fn actual_source_helper_schemas_lists_and_result_text_match() {
        let resources = json!([
            {"serverId":"fixture","serverName":"Fixture","uri":"fixture://notes","name":"Notes","mimeType":"text/plain","extra":"not listed"},
            {"serverId":"second","serverName":"Second","uri":"fixture://binary","name":"Bytes"}
        ]).as_array().unwrap().clone();
        let prompts = json!([
            {"serverId":"fixture","serverName":"Fixture","name":"greet","description":"Greet","arguments":[{"name":"name","required":true}],"extra":true},
            {"serverId":"second","serverName":"Second","name":"empty"}
        ]).as_array().unwrap().clone();
        let mut cases = vec![
            json!({"tool":"mcp_list_resources","args":{},"reply":null}),
            json!({"tool":"mcp_list_prompts","args":{},"reply":null}),
        ];
        for reply in [
            json!({}),
            json!({"contents":[]}),
            json!({"contents":[{"text":"火山 🦆"}]}),
            json!({"contents":[{"text":""}]}),
            json!({"contents":[{"text":"a"},{"text":"b"}]}),
            json!({"contents":[{"blob":"AAAA","mimeType":"image/png"}]}),
            json!({"contents":[{"text":"","mimeType":""},{"mimeType":"application/octet-stream"}]}),
        ] {
            cases.push(json!({"tool":"mcp_read_resource","args":{"server":"Fixture","uri":"fixture://notes"},"reply":reply}));
        }
        for reply in [
            json!({"messages":[{"role":"user","content":{"type":"text","text":"Hello 火山"}}]}),
            json!({"messages":[]}),
            json!({}),
            Value::Null,
            json!({"messages":null,"description":"fallback"}),
        ] {
            cases.push(json!({"tool":"mcp_get_prompt","args":{"server":"fixture","name":"greet"},"reply":reply}));
        }
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let input =
            std::env::temp_dir().join(format!("scoria-mcp-source-{}.json", uuid::Uuid::new_v4()));
        fs::write(
            &input,
            serde_json::to_vec(&json!({"resources":resources,"prompts":prompts,"cases":cases}))
                .unwrap(),
        )
        .unwrap();
        let result = Command::new("node")
            .arg(source.join("rust/app/tests/support/mcp_catalog.cjs"))
            .arg(&source)
            .arg(&input)
            .output()
            .unwrap();
        fs::remove_file(input).unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let original: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(original["approvals"], json!([true, false, false]));
        let catalog = Catalog { resources, prompts };
        assert_eq!(json!(catalog.schemas()), original["schemas"]);
        let native = cases
            .iter()
            .map(|case| match case["tool"].as_str().unwrap() {
                "mcp_read_resource" => json!(resource_text(&case["reply"])),
                "mcp_get_prompt" => json!(prompt_text(&case["reply"]).unwrap()),
                name => catalog
                    .execute(
                        name,
                        &case["args"],
                        &BTreeMap::new(),
                        &AtomicBool::new(false),
                    )
                    .unwrap(),
            })
            .collect::<Vec<_>>();
        assert_eq!(json!(native), original["results"]);
        assert_eq!(Catalog::default().schemas(), Vec::<Value>::new());
        assert!(own(json!(42), "fixture", &json!("Fixture")).is_err());
        assert_eq!(
            own(json!({"serverId":"spoof"}), "fixture", &json!("Fixture")).unwrap()["serverId"],
            "fixture"
        );
    }
}
