//! ChatGPT OAuth with an owned loopback callback and namespaced OS credentials.
//! Starting an attempt returns a URL; opening the user's browser belongs to the UI.
use aes_gcm::aead::{OsRng, rand_core::RngCore};
use anyhow::{Context, Result};
use base64::{
    Engine,
    engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fmt,
    future::Future,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Mutex, TryLockError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use zeroize::{Zeroize, Zeroizing};

pub const CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";
pub const ORIGINATOR: &str = "openghost";

#[derive(Clone, Debug)]
pub struct OAuthOptions {
    pub issuer: String,
    pub usage_url: String,
    pub client_id: String,
    pub callback_port: u16,
    pub login_timeout: Duration,
    pub http_timeout: Duration,
    pub linger_timeout: Duration,
    pub allow_http_loopback_for_tests: bool,
}
impl Default for OAuthOptions {
    fn default() -> Self {
        Self {
            issuer: "https://auth.openai.com".into(),
            usage_url: "https://chatgpt.com/backend-api/wham/usage".into(),
            client_id: CLIENT_ID.into(),
            callback_port: 1455,
            login_timeout: Duration::from_secs(300),
            http_timeout: Duration::from_secs(30),
            linger_timeout: Duration::from_secs(120),
            allow_http_loopback_for_tests: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthError {
    pub message: String,
    pub status: u16,
    pub code: String,
    pub aborted: bool,
}
impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for AuthError {}
impl AuthError {
    fn new(message: impl Into<String>, status: u16, code: &str) -> Self {
        Self {
            message: message.into(),
            status,
            code: code.into(),
            aborted: false,
        }
    }
    fn cancelled() -> Self {
        Self {
            message: "Sign-in cancelled".into(),
            status: 0,
            code: "cancelled".into(),
            aborted: true,
        }
    }
    pub fn metadata(&self) -> Value {
        json!({"message":self.message,"status":self.status,"code":self.code,"aborted":self.aborted})
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ChatGptAccount {
    pub access: String,
    pub refresh: String,
    pub expires: i64,
    pub account: String,
    pub email: String,
    pub plan: String,
    pub residency: String,
}
impl fmt::Debug for ChatGptAccount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChatGptAccount")
            .field("expires", &self.expires)
            .field("tokens", &"[redacted]")
            .finish_non_exhaustive()
    }
}
impl Drop for ChatGptAccount {
    fn drop(&mut self) {
        self.access.zeroize();
        self.refresh.zeroize();
    }
}
impl ChatGptAccount {
    pub fn responses_credentials(&self) -> crate::responses::ChatGptCredentials {
        crate::responses::ChatGptCredentials {
            access: self.access.clone(),
            account: self.account.clone(),
            residency: self.residency.clone(),
        }
    }
}

/// Test stores implement this trait in memory. Production stores never fall back
/// to a plaintext file when the operating system keyring is unavailable.
pub trait SecretStore: Send + Sync {
    fn load(&self, namespace: &str) -> Result<Option<String>>;
    fn save(&self, namespace: &str, value: Option<&str>) -> Result<()>;
}
pub struct KeyringStore;
impl SecretStore for KeyringStore {
    fn load(&self, namespace: &str) -> Result<Option<String>> {
        let entry = keyring::Entry::new("com.scoria.app.chatgpt", namespace)
            .context("Operating system credential store is unavailable")?;
        match entry.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(error).context("Could not read ChatGPT credentials"),
        }
    }
    fn save(&self, namespace: &str, value: Option<&str>) -> Result<()> {
        let entry = keyring::Entry::new("com.scoria.app.chatgpt", namespace)
            .context("Operating system credential store is unavailable")?;
        match value {
            Some(value) => entry
                .set_password(value)
                .context("Could not save ChatGPT credentials"),
            None => match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(error) => Err(error).context("Could not remove ChatGPT credentials"),
            },
        }
    }
}

#[derive(Clone, Debug)]
pub struct LoginRequest {
    pub authorization_url: String,
    pub redirect_uri: String,
}
struct Attempt {
    id: String,
    generation: u64,
    verifier: Mutex<Zeroizing<String>>,
    state: String,
    redirect: String,
    listeners: Mutex<Vec<TcpListener>>,
    cancel: Arc<AtomicBool>,
    created: Instant,
    waiting: AtomicBool,
    callback_answered: AtomicBool,
}
impl Attempt {
    fn close(&self) {
        self.cancel.store(true, Ordering::Release);
        if let Ok(mut listeners) = self.listeners.lock() {
            listeners.clear();
        }
        if let Ok(mut verifier) = self.verifier.lock() {
            verifier.zeroize();
        }
    }
    fn accept(&self) -> Result<Option<TcpStream>> {
        let listeners = self
            .listeners
            .lock()
            .map_err(|_| anyhow::anyhow!("OAuth callback lock poisoned"))?;
        for listener in listeners.iter() {
            match listener.accept() {
                Ok((stream, address)) if address.ip().is_loopback() => return Ok(Some(stream)),
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(None)
    }
}
#[derive(Default)]
struct State {
    loaded: bool,
    account: Option<ChatGptAccount>,
    attempt: Option<Arc<Attempt>>,
    linger: Option<Arc<Attempt>>,
    generation: u64,
    refresh_cancel: Option<Arc<AtomicBool>>,
    phase: String,
    error: Option<AuthError>,
}
pub struct ChatGptAuth {
    namespace: String,
    options: OAuthOptions,
    store: Arc<dyn SecretStore>,
    state: Mutex<State>,
    refresh: Mutex<()>,
    open_requested: Arc<AtomicBool>,
}

fn checked_url(value: &str, options: &OAuthOptions) -> Result<reqwest::Url> {
    let url = reqwest::Url::parse(value).context("Invalid OAuth service URL")?;
    let loopback = matches!(
        url.host_str(),
        Some("localhost" | "127.0.0.1" | "::1" | "[::1]")
    );
    if (url.scheme() != "https"
        && !(url.scheme() == "http" && loopback && options.allow_http_loopback_for_tests))
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_some()
    {
        return Err(AuthError::new(
            "OAuth endpoints require HTTPS; HTTP loopback is allowed only by explicit test options",
            0,
            "invalid_endpoint",
        )
        .into());
    }
    Ok(url)
}
fn issuer_url(options: &OAuthOptions, route: &str) -> Result<reqwest::Url> {
    checked_url(
        &format!("{}/{}", options.issuer.trim_end_matches('/'), route),
        options,
    )
}
fn random(bytes: usize) -> Result<String> {
    let mut raw = Zeroizing::new(vec![0u8; bytes]);
    OsRng
        .try_fill_bytes(&mut raw)
        .map_err(|_| AuthError::new("Secure randomness is unavailable", 0, "randomness"))?;
    Ok(URL_SAFE_NO_PAD.encode(raw.as_slice()))
}
fn claims(token: &str) -> Value {
    token
        .split('.')
        .nth(1)
        .and_then(|part| {
            URL_SAFE_NO_PAD
                .decode(part)
                .or_else(|_| URL_SAFE.decode(part))
                .ok()
        })
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_else(|| json!({}))
}
fn nonempty(value: &Value) -> Option<&str> {
    value.as_str().filter(|value| !value.is_empty())
}

/// JWT payloads provide display/routing metadata, not token authenticity. The
/// bearer credential itself always comes from the configured token endpoint.
pub fn describe_tokens(
    tokens: &Value,
    previous: Option<&ChatGptAccount>,
    now_ms: i64,
) -> Result<ChatGptAccount> {
    let access = nonempty(&tokens["access_token"]).ok_or_else(|| {
        AuthError::new(
            "ChatGPT token response did not contain an access token",
            0,
            "invalid_token_response",
        )
    })?;
    let id = claims(tokens["id_token"].as_str().unwrap_or(""));
    let access_claims = claims(access);
    let auth = id
        .get("https://api.openai.com/auth")
        .or_else(|| access_claims.get("https://api.openai.com/auth"))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let expires = tokens
        .get("expires_in")
        .filter(|value| !value.is_null())
        .and_then(|value| {
            value
                .as_f64()
                .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
        })
        .unwrap_or(3600.0);
    if !expires.is_finite() {
        return Err(AuthError::new(
            "ChatGPT token expiry is invalid",
            0,
            "invalid_token_response",
        )
        .into());
    }
    let residency = nonempty(&auth["chatgpt_compute_residency"])
        .or_else(|| nonempty(&access_claims["chatgpt_compute_residency"]))
        .filter(|value| *value != "no_constraint")
        .unwrap_or("");
    Ok(ChatGptAccount {
        access: access.into(),
        refresh: nonempty(&tokens["refresh_token"])
            .map(str::to_owned)
            .or_else(|| previous.map(|account| account.refresh.clone()))
            .unwrap_or_default(),
        expires: now_ms.saturating_add((expires * 1000.0) as i64),
        account: nonempty(&id["chatgpt_account_id"])
            .or_else(|| nonempty(&auth["chatgpt_account_id"]))
            .or_else(|| id.pointer("/organizations/0/id").and_then(nonempty))
            .map(str::to_owned)
            .or_else(|| previous.map(|account| account.account.clone()))
            .unwrap_or_default(),
        email: nonempty(&id["email"])
            .map(str::to_owned)
            .or_else(|| previous.map(|account| account.email.clone()))
            .unwrap_or_default(),
        plan: nonempty(&auth["chatgpt_plan_type"])
            .map(str::to_owned)
            .or_else(|| previous.map(|account| account.plan.clone()))
            .unwrap_or_default(),
        residency: residency.into(),
    })
}

impl ChatGptAuth {
    pub fn new(
        namespace: &str,
        options: OAuthOptions,
        store: Arc<dyn SecretStore>,
    ) -> Result<Self> {
        if namespace.is_empty()
            || namespace.len() > 200
            || !namespace
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._/-".contains(&c))
        {
            return Err(AuthError::new(
                "Invalid ChatGPT credential namespace",
                0,
                "invalid_namespace",
            )
            .into());
        }
        checked_url(&options.issuer, &options)?;
        checked_url(&options.usage_url, &options)?;
        if options.client_id.is_empty() {
            return Err(
                AuthError::new("OAuth client identifier is empty", 0, "invalid_client").into(),
            );
        }
        Ok(Self {
            namespace: namespace.into(),
            options,
            store,
            state: Mutex::new(State::default()),
            refresh: Mutex::new(()),
            open_requested: Arc::new(AtomicBool::new(false)),
        })
    }
    pub fn native(namespace: &str) -> Result<Self> {
        Self::new(namespace, OAuthOptions::default(), Arc::new(KeyringStore))
    }
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, State>> {
        self.state
            .lock()
            .map_err(|_| anyhow::anyhow!("ChatGPT account lock poisoned"))
    }
    fn load(&self) -> Result<Option<ChatGptAccount>> {
        let mut state = self.lock()?;
        if !state.loaded {
            let saved = self.store.load(&self.namespace)?;
            state.account = match saved {
                Some(saved) => {
                    let saved = Zeroizing::new(saved);
                    Some(serde_json::from_str(&saved).map_err(|_| {
                        AuthError::new(
                            "Stored ChatGPT credentials could not be read; sign in again",
                            0,
                            "invalid_stored_credentials",
                        )
                    })?)
                }
                None => None,
            };
            state.loaded = true;
        }
        Ok(state.account.clone())
    }
    pub fn status(&self) -> Result<Value> {
        Ok(match self.load()? {
            Some(account) => json!({"connected":true,"email":account.email,"plan":account.plan}),
            None => json!({"connected":false}),
        })
    }
    pub fn view(&self) -> Result<Value> {
        let mut status = self.status()?;
        let state = self.lock()?;
        status["phase"] = json!(if state.phase.is_empty() {
            "idle"
        } else {
            &state.phase
        });
        status["signingIn"] = json!(state.attempt.is_some());
        if let Some(error) = &state.error {
            status["error"] = error.metadata();
        }
        Ok(status)
    }
    pub fn take_open_request(&self) -> bool {
        self.open_requested.swap(false, Ordering::AcqRel)
    }
    pub fn cancel(&self) -> Result<()> {
        let mut state = self.lock()?;
        if let Some(attempt) = state.attempt.take() {
            attempt.close();
            state.phase = "cancelled".into();
            state.error = Some(AuthError::cancelled());
        }
        if let Some(linger) = state.linger.take() {
            linger.close();
        }
        Ok(())
    }
    pub fn begin_login(&self) -> Result<LoginRequest> {
        self.cancel()?;
        let verifier = Zeroizing::new(random(48)?);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let csrf = random(32)?;
        let (listeners, port) = bind_callbacks(self.options.callback_port)?;
        let redirect = format!("http://localhost:{port}/auth/callback");
        let mut url = issuer_url(&self.options, "oauth/authorize")?;
        url.query_pairs_mut().extend_pairs([
            ("response_type", "code"),
            ("client_id", self.options.client_id.as_str()),
            ("redirect_uri", &redirect),
            ("scope", "openid profile email offline_access"),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("id_token_add_organizations", "true"),
            ("codex_cli_simplified_flow", "true"),
            ("state", &csrf),
            ("originator", ORIGINATOR),
        ]);
        let mut state = self.lock()?;
        state.generation = state.generation.wrapping_add(1);
        let attempt = Arc::new(Attempt {
            id: uuid::Uuid::new_v4().to_string(),
            generation: state.generation,
            verifier: Mutex::new(verifier),
            state: csrf,
            redirect: redirect.clone(),
            listeners: Mutex::new(listeners),
            cancel: Arc::new(AtomicBool::new(false)),
            created: Instant::now(),
            waiting: AtomicBool::new(false),
            callback_answered: AtomicBool::new(false),
        });
        state.attempt = Some(attempt);
        state.phase = "awaiting_callback".into();
        state.error = None;
        Ok(LoginRequest {
            authorization_url: url.into(),
            redirect_uri: redirect,
        })
    }
    pub fn wait_login(&self, cancel: &AtomicBool) -> Result<Value> {
        let attempt = self
            .lock()?
            .attempt
            .clone()
            .ok_or_else(|| AuthError::new("No ChatGPT sign-in is pending", 0, "no_attempt"))?;
        if attempt.waiting.swap(true, Ordering::AcqRel) {
            return Err(AuthError::new(
                "This ChatGPT sign-in is already waiting for its callback",
                0,
                "already_waiting",
            )
            .into());
        }
        let result = (|| -> Result<ChatGptAccount> {
            loop {
                if cancel.load(Ordering::Acquire) || attempt.cancel.load(Ordering::Acquire) {
                    return Err(AuthError::cancelled().into());
                }
                if attempt.created.elapsed() >= self.options.login_timeout {
                    return Err(AuthError::new(
                        "Sign-in took too long, try again",
                        0,
                        "login_timeout",
                    )
                    .into());
                }
                let Some(mut stream) = attempt.accept()? else {
                    thread::sleep(Duration::from_millis(15));
                    continue;
                };
                let request = match read_callback(&mut stream, cancel, &attempt.cancel) {
                    Ok(request) => request,
                    Err(error) => {
                        respond(
                            &mut stream,
                            400,
                            "Sign-in failed",
                            "The callback request could not be read.",
                            false,
                        );
                        if cancel.load(Ordering::Acquire) || attempt.cancel.load(Ordering::Acquire)
                        {
                            return Err(error);
                        }
                        continue;
                    }
                };
                let target = request.split_whitespace().nth(1).unwrap_or("");
                if !request.starts_with("GET ") || !target.starts_with('/') {
                    respond(
                        &mut stream,
                        400,
                        "Sign-in failed",
                        "Invalid callback request.",
                        false,
                    );
                    continue;
                }
                let parsed = reqwest::Url::parse(&format!(
                    "http://localhost:{port}{target}",
                    port = reqwest::Url::parse(&attempt.redirect)?
                        .port()
                        .unwrap_or(1455)
                ))?;
                if parsed.path() != "/auth/callback" {
                    respond(
                        &mut stream,
                        404,
                        "Not found",
                        "This address handles the ChatGPT sign-in callback.",
                        false,
                    );
                    continue;
                }
                let port = parsed.port().unwrap_or(1455);
                let host = request
                    .lines()
                    .filter_map(|line| line.split_once(':'))
                    .find(|(name, _)| name.eq_ignore_ascii_case("host"))
                    .map(|(_, value)| value.trim());
                if ![
                    format!("localhost:{port}"),
                    format!("127.0.0.1:{port}"),
                    format!("[::1]:{port}"),
                ]
                .iter()
                .any(|allowed| host == Some(allowed.as_str()))
                {
                    respond(
                        &mut stream,
                        400,
                        "Sign-in failed",
                        "Invalid callback host.",
                        false,
                    );
                    continue;
                }
                attempt.callback_answered.store(true, Ordering::Release);
                let mut params = BTreeMap::new();
                for (name, value) in parsed.query_pairs() {
                    params
                        .entry(name.into_owned())
                        .or_insert(value.into_owned());
                }
                let matched = params
                    .get("state")
                    .is_some_and(|state| same_state(state, &attempt.state));
                if !matched {
                    respond(
                        &mut stream,
                        400,
                        "Sign-in failed",
                        "The answer did not match this sign-in. Try again from Scoria.",
                        true,
                    );
                    return Err(AuthError::new(
                        "Sign-in did not match, try again",
                        0,
                        "state_mismatch",
                    )
                    .into());
                }
                if let Some(error) = params
                    .get("error_description")
                    .or_else(|| params.get("error"))
                {
                    respond(&mut stream, 400, "Sign-in failed", error, true);
                    return Err(AuthError::new(error.clone(), 0, "oauth_denied").into());
                }
                let code = params
                    .get("code")
                    .filter(|value| !value.is_empty())
                    .ok_or_else(|| {
                        AuthError::new("Sign-in did not match, try again", 0, "missing_code")
                    });
                let code = match code {
                    Ok(code) => code,
                    Err(error) => {
                        respond(&mut stream, 400, "Sign-in failed", &error.message, true);
                        return Err(error.into());
                    }
                };
                {
                    let mut state = self.lock()?;
                    if state.generation != attempt.generation {
                        return Err(AuthError::cancelled().into());
                    }
                    state.phase = "exchanging_code".into();
                }
                let verifier = attempt
                    .verifier
                    .lock()
                    .map_err(|_| anyhow::anyhow!("OAuth verifier lock poisoned"))?
                    .clone();
                let tokens = self.token(
                    &[
                        ("grant_type", "authorization_code"),
                        ("code", code),
                        ("redirect_uri", &attempt.redirect),
                        ("code_verifier", verifier.as_str()),
                    ],
                    cancel,
                    &attempt.cancel,
                );
                if let Ok(mut verifier) = attempt.verifier.lock() {
                    verifier.zeroize();
                }
                let account = match tokens.and_then(|tokens| {
                    describe_tokens(&tokens, None, chrono::Utc::now().timestamp_millis())
                }) {
                    Ok(account) => account,
                    Err(error) => {
                        respond(
                            &mut stream,
                            400,
                            "Sign-in failed",
                            &public_error(&error).message,
                            true,
                        );
                        return Err(error);
                    }
                };
                if let Err(error) = self.commit(&account, attempt.generation) {
                    respond(
                        &mut stream,
                        500,
                        "Sign-in failed",
                        "The account could not be saved securely. Return to Scoria to try again.",
                        true,
                    );
                    return Err(error);
                }
                respond(
                    &mut stream,
                    200,
                    "You’re signed in",
                    "Your ChatGPT account is connected. You can close this tab and go back to the app.",
                    true,
                );
                return Ok(account);
            }
        })();
        match result {
            Ok(_) => {
                let mut state = self.lock()?;
                if state
                    .attempt
                    .as_ref()
                    .is_some_and(|current| current.id == attempt.id)
                {
                    state.attempt = None;
                    state.linger = Some(attempt.clone());
                    state.phase = "connected".into();
                    state.error = None;
                    spawn_linger(
                        attempt,
                        self.open_requested.clone(),
                        self.options.linger_timeout,
                    );
                }
                drop(state);
                self.status()
            }
            Err(error) => {
                if let Ok(mut verifier) = attempt.verifier.lock() {
                    verifier.zeroize();
                }
                let mut state = self.lock()?;
                if state
                    .attempt
                    .as_ref()
                    .is_some_and(|current| current.id == attempt.id)
                {
                    state.attempt = None;
                    state.phase = "error".into();
                    state.error = Some(public_error(&error));
                    if attempt.callback_answered.load(Ordering::Acquire)
                        && !public_error(&error).aborted
                    {
                        state.linger = Some(attempt.clone());
                        spawn_linger(
                            attempt.clone(),
                            self.open_requested.clone(),
                            self.options.linger_timeout,
                        );
                    } else {
                        attempt.close();
                    }
                } else {
                    attempt.close();
                }
                Err(error)
            }
        }
    }
    fn commit(&self, account: &ChatGptAccount, generation: u64) -> Result<()> {
        let mut state = self.lock()?;
        if state.generation != generation {
            return Err(AuthError::cancelled().into());
        }
        let serialized = Zeroizing::new(serde_json::to_string(account)?);
        self.store
            .save(&self.namespace, Some(serialized.as_str()))?;
        state.account = Some(account.clone());
        state.loaded = true;
        Ok(())
    }
    pub fn logout(&self) -> Result<Value> {
        self.cancel()?;
        let mut state = self.lock()?;
        state.generation = state.generation.wrapping_add(1);
        if let Some(cancel) = state.refresh_cancel.take() {
            cancel.store(true, Ordering::Release);
        }
        self.store.save(&self.namespace, None)?;
        state.account = None;
        state.loaded = true;
        state.phase = "idle".into();
        state.error = None;
        drop(state);
        self.status()
    }
    pub fn credentials(&self, cancel: &AtomicBool) -> Result<ChatGptAccount> {
        let valid = |account: &ChatGptAccount| {
            !account.access.is_empty()
                && account.expires.saturating_sub(60000) > chrono::Utc::now().timestamp_millis()
        };
        let account = self.load()?.ok_or_else(|| {
            AuthError::new("Sign in to ChatGPT in settings first", 401, "auth_required")
        })?;
        if valid(&account) {
            return Ok(account);
        }
        let _refresh = loop {
            if cancel.load(Ordering::Acquire) {
                return Err(AuthError::cancelled().into());
            }
            match self.refresh.try_lock() {
                Ok(lock) => break lock,
                Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(15)),
                Err(TryLockError::Poisoned(_)) => {
                    return Err(anyhow::anyhow!("ChatGPT refresh lock poisoned"));
                }
            }
        };
        let account = self.load()?.ok_or_else(|| {
            AuthError::new("Sign in to ChatGPT in settings first", 401, "auth_required")
        })?;
        if valid(&account) {
            return Ok(account);
        }
        let internal = Arc::new(AtomicBool::new(false));
        let generation = {
            let mut state = self.lock()?;
            state.refresh_cancel = Some(internal.clone());
            state.phase = "refreshing".into();
            state.generation
        };
        let tokens = self.token(
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", &account.refresh),
            ],
            cancel,
            &internal,
        );
        let result = match tokens {
            Ok(tokens) => describe_tokens(
                &tokens,
                Some(&account),
                chrono::Utc::now().timestamp_millis(),
            )
            .and_then(|next| {
                self.commit(&next, generation)?;
                Ok(next)
            }),
            Err(error) => {
                if public_error(&error).aborted {
                    Err(error)
                } else {
                    let invalid = matches!(
                        error.downcast_ref::<AuthError>().map(|error| error.status),
                        Some(400 | 401)
                    );
                    if invalid {
                        let mut state = self.lock()?;
                        if state.generation == generation {
                            self.store.save(&self.namespace, None)?;
                            state.account = None;
                            state.loaded = true;
                        }
                    }
                    Err(AuthError::new(
                        "The ChatGPT sign-in has expired, sign in again in settings",
                        401,
                        "refresh_failed",
                    )
                    .into())
                }
            }
        };
        let mut state = self.lock()?;
        if state.generation == generation {
            state.refresh_cancel = None;
            match &result {
                Ok(_) => {
                    state.phase = "connected".into();
                    state.error = None;
                }
                Err(error) => {
                    state.phase = "error".into();
                    state.error = Some(public_error(error));
                }
            }
        }
        result
    }
    fn token(
        &self,
        params: &[(&str, &str)],
        cancel: &AtomicBool,
        internal: &AtomicBool,
    ) -> Result<Value> {
        let mut encoded = reqwest::Url::parse("http://localhost/")?;
        {
            let mut query = encoded.query_pairs_mut();
            query.append_pair("client_id", &self.options.client_id);
            query.extend_pairs(params.iter().copied());
        }
        let body = Zeroizing::new(encoded.query().unwrap_or("").to_owned());
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            let client = reqwest::Client::builder()
                .connect_timeout(self.options.http_timeout.min(Duration::from_secs(15)))
                .redirect(reqwest::redirect::Policy::none())
                .build()?;
            let response = wait(
                client
                    .post(issuer_url(&self.options, "oauth/token")?)
                    .header("Content-Type", "application/x-www-form-urlencoded")
                    .body(body.as_str().to_owned())
                    .send(),
                self.options.http_timeout,
                cancel,
                internal,
            )
            .await?
            .map_err(|_| {
                AuthError::new(
                    "ChatGPT sign-in could not reach the authentication service",
                    0,
                    "network",
                )
            })?;
            let status = response.status().as_u16();
            let value = read_json(response, self.options.http_timeout, cancel, internal).await?;
            if !(200..300).contains(&status) {
                return Err(AuthError::new(
                    format!("ChatGPT sign-in failed ({status})"),
                    status,
                    "token_failed",
                )
                .into());
            }
            if !value.is_object() {
                return Err(AuthError::new(
                    "ChatGPT authentication service returned an invalid token response",
                    0,
                    "protocol",
                )
                .into());
            }
            Ok(value)
        })
    }
    pub fn limits(&self, cancel: &AtomicBool) -> Result<Value> {
        let account = self.credentials(cancel)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            let client = reqwest::Client::builder()
                .connect_timeout(self.options.http_timeout.min(Duration::from_secs(15)))
                .redirect(reqwest::redirect::Policy::none())
                .build()?;
            let mut request = client
                .get(checked_url(&self.options.usage_url, &self.options)?)
                .bearer_auth(&account.access)
                .header("originator", ORIGINATOR)
                .header(
                    "User-Agent",
                    format!(
                        "OpenGhost/{} ({}; {})",
                        env!("CARGO_PKG_VERSION"),
                        std::env::consts::OS,
                        std::env::consts::ARCH
                    ),
                );
            if !account.account.is_empty() {
                request = request.header("ChatGPT-Account-Id", &account.account);
            }
            let internal = AtomicBool::new(false);
            let response = wait(request.send(), self.options.http_timeout, cancel, &internal)
                .await?
                .map_err(|_| AuthError::new("ChatGPT limits could not be reached", 0, "network"))?;
            let status = response.status().as_u16();
            let value = read_json(response, self.options.http_timeout, cancel, &internal).await?;
            if !(200..300).contains(&status) {
                return Err(AuthError::new(
                    format!("ChatGPT limits are unavailable ({status})"),
                    status,
                    "limits_failed",
                )
                .into());
            }
            Ok(normalize_limits(
                &value,
                &account,
                chrono::Utc::now().timestamp_millis(),
            ))
        })
    }
}
impl Drop for ChatGptAuth {
    fn drop(&mut self) {
        let _ = self.cancel();
        if let Ok(mut state) = self.state.lock()
            && let Some(cancel) = state.refresh_cancel.take()
        {
            cancel.store(true, Ordering::Release);
        }
    }
}

fn public_error(error: &anyhow::Error) -> AuthError {
    error
        .downcast_ref::<AuthError>()
        .cloned()
        .unwrap_or_else(|| AuthError::new(error.to_string(), 0, "auth_failed"))
}
fn bind_callbacks(requested: u16) -> Result<(Vec<TcpListener>, u16)> {
    let mut listeners = Vec::new();
    let mut port = requested;
    for host in ["127.0.0.1", "::1"] {
        if let Ok(listener) = TcpListener::bind((host, port)) {
            if port == 0 {
                port = listener.local_addr()?.port();
            }
            listener.set_nonblocking(true)?;
            listeners.push(listener);
        }
    }
    if listeners.is_empty() {
        return Err(AuthError::new(
            format!(
                "Port {requested} is busy: close Codex or another app that is signing in to ChatGPT"
            ),
            0,
            "callback_port_busy",
        )
        .into());
    }
    Ok((listeners, port))
}
fn same_state(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |difference, (a, b)| difference | (a ^ b))
            == 0
}
fn read_callback(
    stream: &mut TcpStream,
    cancel: &AtomicBool,
    internal: &AtomicBool,
) -> Result<String> {
    stream.set_read_timeout(Some(Duration::from_millis(100)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut bytes = Vec::new();
    let mut buffer = [0; 2048];
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if cancel.load(Ordering::Acquire) || internal.load(Ordering::Acquire) {
            return Err(AuthError::cancelled().into());
        }
        if bytes.len() > 16 * 1024 || Instant::now() >= deadline {
            return Err(AuthError::new(
                "OAuth callback request is too large or incomplete",
                0,
                "invalid_callback",
            )
            .into());
        }
        match stream.read(&mut buffer) {
            Ok(0) => {
                return Err(
                    AuthError::new("OAuth callback disconnected", 0, "invalid_callback").into(),
                );
            }
            Ok(n) => {
                bytes.extend_from_slice(&buffer[..n]);
                if bytes.windows(4).any(|part| part == b"\r\n\r\n") {
                    return String::from_utf8(bytes).context("OAuth callback is not UTF-8");
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) => {}
            Err(error) => return Err(error.into()),
        }
    }
}
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
fn respond(stream: &mut TcpStream, status: u16, title: &str, text: &str, button: bool) {
    let body = format!(
        "<!doctype html><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{}</title><style>html{{color-scheme:dark;background:#000}}body{{margin:0;min-height:100vh;display:grid;place-items:center;font:500 15px/1.5 system-ui}}main{{max-width:400px;margin:24px;padding:32px;border-radius:28px;background:#fff;color:#101010;text-align:center}}a{{display:block;margin-top:28px;padding:13px;border-radius:999px;background:#111;color:white;text-decoration:none}}</style><main><strong>Scoria</strong><h1>{}</h1><p>{}</p>{}</main>",
        escape(title),
        escape(title),
        escape(text),
        if button {
            "<a href=\"/open\">Open Scoria</a>"
        } else {
            ""
        }
    );
    let headers = format!(
        "HTTP/1.1 {status} Callback\r\nContent-Type: text/html; charset=utf-8\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(headers.as_bytes());
    let _ = stream.write_all(body.as_bytes());
}
fn spawn_linger(attempt: Arc<Attempt>, open: Arc<AtomicBool>, timeout: Duration) {
    thread::spawn(move || {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline && !attempt.cancel.load(Ordering::Acquire) {
            if let Ok(Some(mut stream)) = attempt.accept() {
                let cancel = AtomicBool::new(false);
                if let Ok(request) = read_callback(&mut stream, &cancel, &attempt.cancel) {
                    if request.split_whitespace().nth(1) == Some("/open") {
                        open.store(true, Ordering::Release);
                        respond(
                            &mut stream,
                            200,
                            "Scoria is open",
                            "You can close this tab.",
                            false,
                        );
                        break;
                    }
                    respond(&mut stream, 404, "Not found", "Return to Scoria.", false);
                }
            }
            thread::sleep(Duration::from_millis(15));
        }
        attempt.close();
    });
}
async fn wait<T>(
    future: impl Future<Output = T>,
    timeout: Duration,
    cancel: &AtomicBool,
    internal: &AtomicBool,
) -> Result<T> {
    if cancel.load(Ordering::Acquire) || internal.load(Ordering::Acquire) {
        return Err(AuthError::cancelled().into());
    }
    tokio::select! {result=tokio::time::timeout(timeout,future)=>result.map_err(|_|AuthError::new("ChatGPT authentication request timed out",0,"network").into()),_=async{loop{if cancel.load(Ordering::Acquire)||internal.load(Ordering::Acquire){return;}tokio::time::sleep(Duration::from_millis(15)).await;}}=>Err(AuthError::cancelled().into())}
}
async fn read_json(
    mut response: reqwest::Response,
    timeout: Duration,
    cancel: &AtomicBool,
    internal: &AtomicBool,
) -> Result<Value> {
    let mut bytes = Zeroizing::new(Vec::new());
    while let Some(chunk) = wait(response.chunk(), timeout, cancel, internal)
        .await?
        .map_err(|_| {
            AuthError::new(
                "ChatGPT authentication response was interrupted",
                0,
                "network",
            )
        })?
    {
        if bytes.len() + chunk.len() > 2 * 1024 * 1024 {
            return Err(AuthError::new(
                "ChatGPT authentication response exceeds 2 MiB",
                0,
                "protocol",
            )
            .into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(serde_json::from_slice(bytes.as_slice()).unwrap_or(Value::Null))
}
fn number(value: &Value) -> f64 {
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
        .filter(|value| value.is_finite())
        .unwrap_or(0.0)
}
pub fn normalize_limits(body: &Value, account: &ChatGptAccount, now_ms: i64) -> Value {
    fn windows(limit: &Value, now_ms: i64) -> Vec<Value> {
        ["primary_window","secondary_window"].iter().filter_map(|key|limit.get(key).filter(|value|!value.is_null())).map(|raw|{let reset=number(&raw["reset_at"])*1000.0;let resets=if reset!=0.0{reset}else if raw.get("reset_after_seconds").is_some_and(|value|!value.is_null()){now_ms as f64+number(&raw["reset_after_seconds"])*1000.0}else{0.0};json!({"seconds":number(&raw["limit_window_seconds"]),"used":number(&raw["used_percent"]).clamp(0.0,100.0),"resets":resets})}).collect()
    }
    let models = body["additional_rate_limits"]
        .as_array()
        .map(|models| {
            models
                .iter()
                .filter_map(|model| {
                    let name = nonempty(&model["limit_name"])
                        .or_else(|| nonempty(&model["metered_feature"]))?;
                    let windows = windows(&model["rate_limit"], now_ms);
                    if windows.is_empty() {
                        None
                    } else {
                        Some(json!({"name":name,"windows":windows}))
                    }
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let credits = &body["credits"];
    let credits = if credits["unlimited"] == true {
        json!({"unlimited":true})
    } else if credits["has_credits"] == true {
        let balance = credits
            .get("balance")
            .filter(|value| !value.is_null())
            .map(|value| {
                value
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| value.to_string())
            })
            .unwrap_or_default();
        json!({"balance":balance})
    } else {
        Value::Null
    };
    json!({"plan":nonempty(&body["plan_type"]).unwrap_or(&account.plan),"windows":windows(&body["rate_limit"],now_ms),"reached":body["rate_limit"]["limit_reached"]==true,"models":models,"credits":credits})
}
