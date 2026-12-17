//! App-owned read-only observations for plan completion. Invoked on the model worker.
use crate::{
    agent::{ProofHandler, ProofRequest},
    plan::proof::{self, ProofIo},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};
mod documents;
mod pdf;
#[cfg(test)]
mod tests;

pub type ReadFuture = Pin<Box<dyn Future<Output = Result<Value>> + Send>>;
/// Trusted native callbacks only. Dropping their future must cancel/reap their owned work.
pub type ReadCallback = Arc<dyn Fn(Value, Control) -> ReadFuture + Send + Sync>;
#[derive(Clone, Default)]
pub struct Callbacks {
    /// Observe only servers owned by this conversation, never scan the host.
    pub servers: Option<ReadCallback>,
    /// Render a separate owned browser page, including console/screens when requested.
    pub glimpse: Option<ReadCallback>,
    /// Tool-free completion using the resolved current model; errors remain best effort.
    pub judge: Option<ReadCallback>,
}
#[derive(Clone)]
pub struct Control {
    pub cancel: Arc<AtomicBool>,
    pub deadline: Instant,
}
#[derive(Debug)]
struct ReadLimit(&'static str);
impl std::fmt::Display for ReadLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for ReadLimit {}
impl Control {
    pub fn check(&self) -> Result<()> {
        ensure!(!self.cancel.load(Ordering::Acquire), "Plan proof cancelled");
        ensure!(Instant::now() < self.deadline, "Plan proof timed out");
        Ok(())
    }
    /// Bridge an existing cancellation-aware blocking native reader on this worker.
    /// A scoped relay is joined on success, error, cancellation and unwinding.
    pub fn blocking<T>(&self, work: impl FnOnce(&AtomicBool) -> Result<T>) -> Result<T> {
        self.check()?;
        let cancel = AtomicBool::new(false);
        let done = AtomicBool::new(false);
        struct Finished<'a>(&'a AtomicBool);
        impl Drop for Finished<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
            }
        }
        let result = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !done.load(Ordering::Acquire) {
                    if self.check().is_err() {
                        cancel.store(true, Ordering::Release);
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            });
            let finished = Finished(&done);
            let result = work(&cancel);
            drop(finished);
            result
        });
        self.check()?;
        result
    }
}
struct Host<'a> {
    workspace: PathBuf,
    private: PathBuf,
    control: Control,
    callbacks: Callbacks,
    failure: Mutex<Option<String>>,
    request_cancel: &'a AtomicBool,
    bytes: std::sync::atomic::AtomicU64,
    pdf_tools: pdf::Programs,
}
impl Host<'_> {
    fn check(&self) -> Result<()> {
        self.control.check()?;
        ensure!(
            !self.request_cancel.load(Ordering::Acquire),
            "Plan proof cancelled"
        );
        Ok(())
    }
    fn budget(&self, bytes: usize) -> Result<()> {
        self.check()?;
        let previous = self.bytes.fetch_add(bytes as u64, Ordering::Relaxed);
        if previous.saturating_add(bytes as u64) > 256 * 1024 * 1024 {
            return Err(ReadLimit("Plan proof exceeds its total read limit").into());
        }
        Ok(())
    }
    fn checked(&self, path: &Path) -> Result<PathBuf> {
        self.check()?;
        ensure!(path.is_absolute(), "Proof document path must be absolute");
        crate::tools::resolve(&self.workspace, &self.private, &path.to_string_lossy())
    }
    async fn observe(&self, kind: &str, args: Value) -> Result<Value> {
        self.check()?;
        match kind {
            "project" => documents::project(self),
            "facts" => documents::facts(self, &args).await,
            "pdf" => pdf::pictures(self, &args).await,
            "servers" => match &self.callbacks.servers {
                Some(callback) => callback(args, self.control.clone()).await,
                None => Ok(json!([])), // No app-owned server registry supplied: no owned servers.
            },
            "glimpse" => {
                let address = args["url"].as_str().unwrap_or("");
                ensure!(
                    allowed(address, &self.workspace, &self.private)?,
                    "not a page of the project"
                );
                match &self.callbacks.glimpse {
                    Some(callback) => callback(args, self.control.clone()).await,
                    None => Ok(json!({"ok":false,"error":"No owned page renderer is available"})),
                }
            }
            "judge" => match &self.callbacks.judge {
                Some(callback) => callback(args, self.control.clone()).await,
                None => Ok(Value::Null),
            },
            _ => anyhow::bail!("Unknown proof observation"),
        }
    }
}
impl ProofIo for Host<'_> {
    fn has(&self, kind: &str) -> bool {
        matches!(kind, "project" | "facts" | "pdf" | "servers" | "glimpse")
            || kind == "judge" && self.callbacks.judge.is_some()
    }
    async fn call(&self, kind: &str, args: Value) -> Result<Value> {
        let future = self.observe(kind, args);
        tokio::pin!(future);
        let mut tick = tokio::time::interval(std::time::Duration::from_millis(10));
        let result = loop {
            self.check()?;
            tokio::select! {
                result = &mut future => break result,
                _ = tick.tick() => self.check()?,
            }
        };
        if let Err(error) = &result
            && matches!(kind, "project" | "facts" | "pdf")
        {
            *self
                .failure
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(format!("{error:#}"));
        }
        self.check()?;
        result
    }
}
/// Read-only preview admission, with physical aliases checked against project/private roots.
pub fn allowed(address: &str, workspace: &Path, private: &Path) -> Result<bool> {
    let Ok(url) = reqwest::Url::parse(address) else {
        return Ok(false);
    };
    if matches!(url.scheme(), "http" | "https") {
        return Ok(matches!(
            url.host_str(),
            Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
        ));
    }
    if url.scheme() != "file" {
        return Ok(false);
    }
    let Ok(file) = url.to_file_path() else {
        return Ok(false);
    };
    if !file.extension().is_some_and(|s| {
        matches!(
            s.to_string_lossy().to_ascii_lowercase().as_str(),
            "htm" | "html"
        )
    }) {
        return Ok(false);
    }
    let checked = crate::tools::resolve(workspace, private, &file.to_string_lossy())?;
    Ok(checked != workspace && checked.is_file())
}
pub fn handler(
    workspace: PathBuf,
    private_root: PathBuf,
    turn_cancel: Arc<AtomicBool>,
    callbacks: Callbacks,
) -> Result<ProofHandler> {
    let workspace =
        std::fs::canonicalize(workspace).context("Plan proof project does not exist")?;
    ensure!(workspace.is_dir(), "Plan proof project is not a folder");
    let private = crate::tools::physical(&private_root)?;
    ensure!(
        !workspace.starts_with(&private),
        "Application data is private"
    );
    Ok(Arc::new(move |request: ProofRequest<'_>| {
        let host = Host {
            workspace: workspace.clone(),
            private: private.clone(),
            control: Control {
                cancel: turn_cancel.clone(),
                deadline: request.context.deadline,
            },
            callbacks: callbacks.clone(),
            failure: Mutex::new(None),
            request_cancel: request.context.cancel,
            bytes: std::sync::atomic::AtomicU64::new(0),
            pdf_tools: pdf::Programs::default(),
        };
        host.check()?;
        let before = request.journal.clone();
        let result = (|| {
            let result = crate::commands::runtime().block_on(proof::gate(
                &mut *request.journal,
                request.step,
                request.context,
                &host,
            ));
            host.check()?;
            if let Some(error) = host
                .failure
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take()
            {
                anyhow::bail!("Plan proof could not read the work: {error}");
            }
            result
        })();
        if result.is_err() {
            *request.journal = before;
        }
        result
    }))
}
