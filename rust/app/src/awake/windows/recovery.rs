use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn js_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::Object(_) => "[object Object]".into(),
        Value::Array(items) => items
            .iter()
            .map(|v| {
                if v.is_null() {
                    String::new()
                } else {
                    js_string(v)
                }
            })
            .collect::<Vec<_>>()
            .join(","),
    }
}
fn uint32(value: &Value) -> u32 {
    let number = match value {
        Value::Null => 0.,
        Value::Bool(b) => u8::from(*b) as f64,
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        value => {
            let text = js_string(value);
            let text =
                text.trim_matches(|c: char| c == '\u{feff}' || c.is_whitespace() && c != '\u{85}');
            if text.is_empty() {
                0.
            } else if let Some(digits) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X"))
            {
                u128::from_str_radix(digits, 16)
                    .map(|n| n as f64)
                    .unwrap_or(f64::NAN)
            } else if let Some(digits) = text.strip_prefix("0b").or_else(|| text.strip_prefix("0B"))
            {
                u128::from_str_radix(digits, 2)
                    .map(|n| n as f64)
                    .unwrap_or(f64::NAN)
            } else if let Some(digits) = text.strip_prefix("0o").or_else(|| text.strip_prefix("0O"))
            {
                u128::from_str_radix(digits, 8)
                    .map(|n| n as f64)
                    .unwrap_or(f64::NAN)
            } else {
                text.parse().unwrap_or(f64::NAN)
            }
        }
    };
    if number.is_finite() {
        number.trunc().rem_euclid(4294967296.) as u32
    } else {
        0
    }
}

/// Original recovery-file validation and argv projection without contacting a power service.
pub fn restoration_commands(state: &Value) -> Option<Vec<Vec<String>>> {
    let scheme = js_string(&state["scheme"]);
    if scheme.len() != 36 || !scheme.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
        return None;
    }
    let mut commands = Vec::new();
    let values = state["values"]
        .as_array()
        .cloned()
        .unwrap_or_else(|| vec![state["values"].clone()]);
    for value in values {
        let sub = js_string(&value["sub"]);
        let setting = js_string(&value["setting"]);
        if [&sub, &setting]
            .iter()
            .any(|s| s.is_empty() || !s.bytes().all(|b| b.is_ascii_uppercase() || b == b'_'))
        {
            continue;
        }
        for (mode, field) in [("/setacvalueindex", "ac"), ("/setdcvalueindex", "dc")] {
            commands.push(vec![
                mode.into(),
                scheme.clone(),
                sub.clone(),
                setting.clone(),
                uint32(&value[field]).to_string(),
            ]);
        }
    }
    commands.push(vec!["/setactive".into(), scheme]);
    Some(commands)
}

pub(super) fn restore_left(path: &Path) -> Result<()> {
    let text = fs::read_to_string(path).context("Read interrupted power-plan restoration")?;
    let state = serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(&text))
        .context("Invalid power-plan restoration record")?;
    let commands = restoration_commands(&state).context("Invalid power-plan restoration scheme")?;
    for args in commands {
        let mut command = Command::new("powercfg");
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let mut child = command
            .spawn()
            .context("Restore interrupted Windows power settings")?;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(status) = child.try_wait()? {
                if !status.success() {
                    bail!(
                        "Windows refused power-plan recovery ({status}); its recovery file was kept"
                    );
                }
                break;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                bail!("Power-plan recovery timed out; its recovery file was kept");
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }
    fs::remove_file(path)?;
    Ok(())
}
