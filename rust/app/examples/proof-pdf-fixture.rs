//! Actual PDF IO gate fixture; judge only records facts and never calls a provider.
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    path::PathBuf,
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::{Duration, Instant},
};
fn main() -> Result<()> {
    let mut input = String::new();
    std::io::stdin().take(65537).read_to_string(&mut input)?;
    anyhow::ensure!(input.len() <= 65536, "fixture request too large");
    let args: Value = serde_json::from_str(&input)?;
    let root = std::fs::canonicalize(PathBuf::from(
        args["root"].as_str().context("owned root required")?,
    ))?;
    let workspace = root.join("project");
    let private = root.join("private");
    let file = std::fs::canonicalize(
        workspace.join(args["file"].as_str().context("fixture filename required")?),
    )?;
    anyhow::ensure!(
        file.starts_with(&workspace) && file.is_file(),
        "owned PDF required"
    );
    let cancel = Arc::new(AtomicBool::new(false));
    let observed = Arc::new(Mutex::new(vec![]));
    let captured = observed.clone();
    let callbacks = scoria::proof_io::Callbacks {
        judge: Some(Arc::new(move |docs, _| {
            captured.lock().unwrap().push(docs);
            Box::pin(async { Ok(json!({"unmet":[]})) })
        })),
        ..Default::default()
    };
    let handler = scoria::proof_io::handler(workspace, private, cancel.clone(), callbacks)?;
    let mut journal = scoria::plan::proof::Journal::default();
    journal.begin();
    journal.note(&[json!({"kind":"change","path":file,"shown":file.file_name().unwrap().to_string_lossy(),"how":"added","by":"tool","lines":3})]);
    let step = json!(1);
    let mut rounds = vec![];
    for _ in 0..2 {
        let result = handler(scoria::agent::ProofRequest {
            journal: &mut journal,
            step: &step,
            context: scoria::plan::proof::GateContext {
                last: true,
                texts: &[],
                given: &[],
                vision: true,
                cancel: &cancel,
                deadline: Instant::now() + Duration::from_secs(60),
            },
        });
        rounds.push(match result {
            Ok(value) => value,
            Err(error) => json!({"error":error.to_string()}),
        });
    }
    let result = json!({"rounds":rounds,"observed":*observed.lock().unwrap()});
    std::io::stdout().write_all(serde_json::to_string(&result)?.as_bytes())?;
    Ok(())
}
