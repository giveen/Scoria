//! One warm official ACP process, multiplexed without holding a chat lock over
//! another chat's prompt. The IO actor owns all JSON-RPC writes and replies.
use super::{find_cli, helpers};
use crate::{
    cli_rpc::{Connection, Framing, RpcError},
    providers::ProviderConfig,
};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc, LazyLock, Mutex, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[derive(Debug, Clone)]
pub struct Failure {
    pub code: Option<i64>,
    pub message: String,
}
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for Failure {}
impl Failure {
    fn message(message: impl Into<String>) -> Self {
        Self {
            code: None,
            message: message.into(),
        }
    }
    fn rpc(message: &Value, secret: &str) -> Result<Value> {
        if let Some(error) = message.get("error") {
            let text = error["message"].as_str().unwrap_or("Antigravity RPC error");
            return Err(Self {
                code: error["code"].as_i64(),
                message: if secret.is_empty() {
                    text.into()
                } else {
                    text.replace(secret, "[redacted]")
                },
            }
            .into());
        }
        Ok(message["result"].clone())
    }
}
type Reply = mpsc::SyncSender<std::result::Result<Value, Failure>>;
enum Command {
    Request {
        id: u64,
        method: String,
        params: Value,
        deadline: Option<Instant>,
        secret: String,
        reply: Reply,
    },
    Cancel(u64),
    Notify(String, Value),
    Subscribe {
        id: String,
        events: mpsc::SyncSender<Value>,
        life: Weak<Life>,
        reply: mpsc::SyncSender<()>,
    },
    Unsubscribe(String),
    Stop,
}
struct Pending {
    deadline: Option<Instant>,
    secret: String,
    reply: Reply,
}
struct Life {
    active: AtomicBool,
    error: Mutex<Option<String>>,
}
struct Route {
    events: mpsc::SyncSender<Value>,
    life: Weak<Life>,
}
pub struct Subscription {
    pub id: String,
    events: mpsc::Receiver<Value>,
    life: Arc<Life>,
    client: Arc<Client>,
}
impl Subscription {
    pub fn drain(&mut self, handler: &mut impl FnMut(Value) -> Result<()>) -> Result<()> {
        if let Some(error) = self
            .life
            .error
            .lock()
            .map_err(|_| anyhow::anyhow!("Antigravity event state is unavailable"))?
            .clone()
        {
            bail!("{error}");
        }
        for _ in 0..256 {
            match self.events.try_recv() {
                Ok(event) => handler(event)?,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => bail!("Antigravity CLI disconnected"),
            }
        }
        Ok(())
    }
}
impl Drop for Subscription {
    fn drop(&mut self) {
        self.life.active.store(false, Ordering::Release);
        let _ = self
            .client
            .commands
            .try_send(Command::Unsubscribe(self.id.clone()));
    }
}

pub struct Call<'a> {
    pub timeout: Option<Duration>,
    pub cancel: &'a AtomicBool,
    pub secret: &'a str,
}
pub struct Client {
    pub cli_path: PathBuf,
    pub generation: String,
    commands: mpsc::SyncSender<Command>,
    next: AtomicU64,
    ready: Mutex<Option<std::result::Result<Value, Failure>>>,
    pub closed: AtomicBool,
    exited: AtomicBool,
}
static CURRENT: LazyLock<Mutex<Option<Arc<Client>>>> = LazyLock::new(|| Mutex::new(None));
impl Client {
    pub fn acquire(config: &ProviderConfig, cancel: &AtomicBool) -> Result<Arc<Self>> {
        if cancel.load(Ordering::Acquire) {
            bail!("Request cancelled");
        }
        let path = find_cli(&config.base_url).context("Antigravity CLI was not found.")?;
        let client = loop {
            if cancel.load(Ordering::Acquire) {
                bail!("Request cancelled");
            }
            match CURRENT.try_lock() {
                Ok(mut current) => {
                    if let Some(client) = current.as_ref().filter(|client| {
                        client.cli_path == path && !client.closed.load(Ordering::Acquire)
                    }) {
                        break client.clone();
                    }
                    if let Some(old) = current.take() {
                        old.stop();
                    }
                    let client = Self::spawn(path.clone(), &config.api_key, cancel)?;
                    *current = Some(client.clone());
                    break client;
                }
                Err(std::sync::TryLockError::WouldBlock) => {
                    std::thread::sleep(Duration::from_millis(10))
                }
                Err(std::sync::TryLockError::Poisoned(_)) => {
                    bail!("Antigravity runtime registry is unavailable")
                }
            }
        };
        client.agent(cancel)?;
        Ok(client)
    }
    fn spawn(path: PathBuf, secret: &str, cancel: &AtomicBool) -> Result<Arc<Self>> {
        let connection = Connection::spawn(&path, &["acp"], &[], secret, Framing::Lines, cancel)?;
        let (commands, receiver) = mpsc::sync_channel(64);
        let client = Arc::new(Self {
            cli_path: path,
            generation: uuid::Uuid::new_v4().to_string(),
            commands,
            next: AtomicU64::new(2),
            ready: Mutex::new(None),
            closed: AtomicBool::new(false),
            exited: AtomicBool::new(false),
        });
        let weak = Arc::downgrade(&client);
        std::thread::spawn(move || actor(connection, receiver, weak));
        Ok(client)
    }
    pub fn agent(&self, cancel: &AtomicBool) -> Result<Value> {
        loop {
            if cancel.load(Ordering::Acquire) {
                bail!("Request cancelled");
            }
            if let Some(result) = self
                .ready
                .lock()
                .map_err(|_| anyhow::anyhow!("Antigravity initialization state is unavailable"))?
                .clone()
            {
                return result.map_err(Into::into);
            }
            if self.closed.load(Ordering::Acquire) {
                bail!("Antigravity CLI disconnected");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    pub fn subscribe(self: &Arc<Self>, id: &str, cancel: &AtomicBool) -> Result<Subscription> {
        let (events, receiver) = mpsc::sync_channel(128);
        let life = Arc::new(Life {
            active: AtomicBool::new(true),
            error: Mutex::new(None),
        });
        let (reply, ack) = mpsc::sync_channel(1);
        self.commands
            .try_send(Command::Subscribe {
                id: id.into(),
                events,
                life: Arc::downgrade(&life),
                reply,
            })
            .map_err(|_| {
                anyhow::anyhow!("Antigravity runtime command queue is blocked or closed")
            })?;
        loop {
            if cancel.load(Ordering::Acquire) {
                life.active.store(false, Ordering::Release);
                bail!("Request cancelled");
            }
            match ack.recv_timeout(Duration::from_millis(25)) {
                Ok(()) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => bail!("Antigravity CLI disconnected"),
            }
        }
        Ok(Subscription {
            id: id.into(),
            events: receiver,
            life,
            client: self.clone(),
        })
    }
    pub fn notify(&self, method: &str, params: Value) -> Result<()> {
        self.commands
            .try_send(Command::Notify(method.into(), params))
            .map_err(|_| anyhow::anyhow!("Antigravity runtime command queue is blocked or closed"))
    }
    pub fn call(
        &self,
        method: &str,
        params: Value,
        options: Call<'_>,
        mut subscription: Option<&mut Subscription>,
        mut handler: impl FnMut(Value) -> Result<()>,
    ) -> Result<Value> {
        if options.cancel.load(Ordering::Acquire) {
            bail!("Request cancelled");
        }
        if self.closed.load(Ordering::Acquire) {
            bail!("Antigravity CLI disconnected");
        }
        let id = self
            .next
            .try_update(Ordering::AcqRel, Ordering::Acquire, |id| id.checked_add(1))
            .map_err(|_| anyhow::anyhow!("Antigravity request identifier limit reached"))?;
        let (reply, receiver) = mpsc::sync_channel(1);
        self.commands
            .try_send(Command::Request {
                id,
                method: method.into(),
                params,
                deadline: options.timeout.map(|timeout| Instant::now() + timeout),
                secret: options.secret.into(),
                reply,
            })
            .map_err(|_| {
                anyhow::anyhow!("Antigravity runtime command queue is blocked or closed")
            })?;
        loop {
            if options.cancel.load(Ordering::Acquire) {
                if let Some(subscription) = &subscription {
                    let _ = self.notify("session/cancel", json!({"sessionId":subscription.id}));
                }
                let _ = self.commands.try_send(Command::Cancel(id));
                bail!("Request cancelled");
            }
            if let Some(subscription) = &mut subscription
                && let Err(error) = subscription.drain(&mut handler)
            {
                let _ = self.notify("session/cancel", json!({"sessionId":subscription.id}));
                let _ = self.commands.try_send(Command::Cancel(id));
                return Err(error);
            }
            match receiver.recv_timeout(Duration::from_millis(10)) {
                Ok(result) => {
                    if let Some(subscription) = &mut subscription {
                        subscription.drain(&mut handler)?;
                    }
                    return result.map_err(Into::into);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => bail!("Antigravity CLI disconnected"),
            }
        }
    }
    pub fn stop(&self) {
        self.closed.store(true, Ordering::Release);
        let _ = self.commands.try_send(Command::Stop);
        let until = Instant::now() + Duration::from_secs(2);
        while !self.exited.load(Ordering::Acquire) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
pub fn stop() {
    if let Ok(mut current) = CURRENT.lock()
        && let Some(client) = current.take()
    {
        client.stop();
    }
}
pub fn disconnect() {
    if let Ok(mut current) = CURRENT.lock()
        && let Some(client) = current.take()
    {
        client.closed.store(true, Ordering::Release);
        std::thread::spawn(move || client.stop());
    }
}
fn actor(mut connection: Connection, commands: mpsc::Receiver<Command>, client: Weak<Client>) {
    let mut pending = BTreeMap::<u64, Pending>::new();
    let mut routes = BTreeMap::<String, Route>::new();
    let mut initialized = false;
    let mut fail = Failure::message("Antigravity CLI disconnected");
    let outcome = (|| -> Result<()> {
        connection.write(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientInfo":{"name":"Scoria","version":env!("CARGO_PKG_VERSION")},"clientCapabilities":{"fs":{"readTextFile":false,"writeTextFile":false},"terminal":false}}}))?;
        let init_until = Instant::now() + Duration::from_secs(30);
        'running: loop {
            if client
                .upgrade()
                .is_none_or(|client| client.closed.load(Ordering::Acquire))
            {
                break;
            }
            for _ in 0..64 {
                match commands.try_recv() {
                    Ok(Command::Request {
                        id,
                        method,
                        params,
                        deadline,
                        secret,
                        reply,
                    }) => {
                        match connection.write(
                            &json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}),
                        ) {
                            Ok(()) => {
                                pending.insert(
                                    id,
                                    Pending {
                                        deadline,
                                        secret,
                                        reply,
                                    },
                                );
                            }
                            Err(error) => {
                                let _ = reply.send(Err(Failure::message(error.to_string())));
                            }
                        }
                    }
                    Ok(Command::Cancel(id)) => {
                        pending.remove(&id);
                    }
                    Ok(Command::Notify(method, params)) => {
                        connection.notify(&method, params)?;
                    }
                    Ok(Command::Subscribe {
                        id,
                        events,
                        life,
                        reply,
                    }) => {
                        routes.insert(id, Route { events, life });
                        let _ = reply.send(());
                    }
                    Ok(Command::Unsubscribe(id)) => {
                        routes.remove(&id);
                    }
                    Ok(Command::Stop) => break 'running,
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => break 'running,
                }
            }
            if !initialized && Instant::now() >= init_until {
                bail!("Antigravity initialize request timed out");
            }
            let expired = pending
                .iter()
                .filter(|(_, request)| {
                    request
                        .deadline
                        .is_some_and(|until| Instant::now() >= until)
                })
                .map(|(id, _)| *id)
                .collect::<Vec<_>>();
            for id in expired {
                if let Some(request) = pending.remove(&id) {
                    let _ = request
                        .reply
                        .send(Err(Failure::message("Antigravity CLI request timed out")));
                }
            }
            routes.retain(|_, route| {
                route
                    .life
                    .upgrade()
                    .is_some_and(|life| life.active.load(Ordering::Acquire))
            });
            let Some(message) = connection.next_message(Duration::from_millis(10))? else {
                continue;
            };
            if message.get("method").is_none() {
                if message["id"] == 1 && !initialized {
                    let result = connection.result(&message).map_err(|error| Failure {
                        code: error.downcast_ref::<RpcError>().map(|error| error.code),
                        message: error.to_string(),
                    });
                    let success = result.is_ok();
                    if let Some(client) = client.upgrade()
                        && let Ok(mut ready) = client.ready.lock()
                    {
                        *ready = Some(result);
                    }
                    if !success {
                        bail!("Antigravity initialize was refused");
                    }
                    initialized = true;
                } else if let Some(request) =
                    message["id"].as_u64().and_then(|id| pending.remove(&id))
                {
                    let result = Failure::rpc(&message, &request.secret).map_err(|error| {
                        error
                            .downcast_ref::<Failure>()
                            .cloned()
                            .unwrap_or_else(|| Failure::message(error.to_string()))
                    });
                    let _ = request.reply.send(result);
                }
                continue;
            }
            if message["method"] == "session/request_permission" && message.get("id").is_some() {
                let live = message["params"]["sessionId"]
                    .as_str()
                    .and_then(|id| routes.get(id))
                    .and_then(|route| route.life.upgrade())
                    .is_some_and(|life| life.active.load(Ordering::Acquire));
                connection.answer(
                    message["id"].clone(),
                    helpers::permission(&message["params"], live),
                )?;
            } else if message["method"] == "session/update" {
                if let Some(route) = message["params"]["sessionId"]
                    .as_str()
                    .and_then(|id| routes.get(id))
                    && route.events.try_send(message.clone()).is_err()
                    && let Some(life) = route.life.upgrade()
                {
                    life.active.store(false, Ordering::Release);
                    if let Ok(mut error) = life.error.lock() {
                        *error =
                            Some("Antigravity event queue exceeded its limit or closed".into());
                    }
                }
            } else if message.get("id").is_some() {
                connection.write(&json!({"jsonrpc":"2.0","id":message["id"],"error":{"code":-32601,"message":format!("Method not found: {}",message["method"].as_str().unwrap_or(""))}}))?;
            }
        }
        Ok(())
    })();
    if let Err(error) = outcome {
        fail = Failure::message(error.to_string());
    }
    if let Some(client) = client.upgrade() {
        client.closed.store(true, Ordering::Release);
        if let Ok(mut ready) = client.ready.lock()
            && ready.is_none()
        {
            *ready = Some(Err(fail.clone()));
        }
    }
    for (_, request) in pending {
        let _ = request.reply.send(Err(fail.clone()));
    }
    drop(routes);
    drop(connection);
    if let Some(client) = client.upgrade() {
        client.exited.store(true, Ordering::Release);
    }
}
