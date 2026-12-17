//! Source-compatible fork persistence. Publish the index last; roll back only the
//! fresh fork's owned stores/media on failure. Call with the Store transaction held.
use crate as app;
use anyhow::{Context, Result, bail, ensure};
use app::{
    crypto::{Sealed, SecretKey},
    model::{Chat, Conversation},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

pub trait Repository {
    fn read(&self, key: &str) -> Result<Option<Value>>;
    fn write(&self, key: &str, value: &Value) -> Result<()>;
    fn remove(&self, key: &str) -> Result<()>;
}
impl Repository for app::store::Transaction<'_> {
    fn read(&self, key: &str) -> Result<Option<Value>> {
        self.read(key)
    }
    fn write(&self, key: &str, value: &Value) -> Result<()> {
        self.write(key, value)
    }
    fn remove(&self, key: &str) -> Result<()> {
        self.remove(key)
    }
}

pub struct ForkRequest<'a> {
    pub profile: &'a Path,
    pub source: &'a Chat,
    pub conversation: &'a Conversation,
    pub title: &'a str,
    pub key: Option<&'a SecretKey>,
    pub id: &'a str,
    pub selected: usize,
    pub now: i64,
}
pub struct Forked {
    pub chat: Chat,
    pub title: String,
    pub conversation: Conversation,
    pub prompt: Option<Value>,
}

pub struct PendingPrompt {
    pub text: String,
    pub entry: Value,
    before: Value,
    body: Value,
}

pub fn load_prompt(
    repo: &impl Repository,
    id: &str,
    key: Option<&SecretKey>,
) -> Result<Option<PendingPrompt>> {
    ensure!(safe_id(id), "Invalid draft identity");
    let Some(before) = repo.read(&format!("drafts/{id}"))? else {
        return Ok(None);
    };
    let body = open(&before, key)?;
    let Some(entry) = body.get("nativeForkPrompt").cloned() else {
        return Ok(None);
    };
    ensure!(
        entry.is_object() && entry["role"] == "user",
        "Saved fork prompt is malformed"
    );
    let text = body["text"]
        .as_str()
        .context("Saved fork draft text is malformed")?
        .to_owned();
    Ok(Some(PendingPrompt {
        text,
        entry,
        before,
        body,
    }))
}

/// Call only after the owning UI has successfully opened/restored this exact
/// prompt. Preserve every other draft field and restore the old snapshot if a
/// write reports an error after committing.
pub fn ack_prompt(
    repo: &impl Repository,
    id: &str,
    pending: &PendingPrompt,
    key: Option<&SecretKey>,
) -> Result<()> {
    ensure!(safe_id(id), "Invalid draft identity");
    let name = format!("drafts/{id}");
    ensure!(
        repo.read(&name)?.as_ref() == Some(&pending.before),
        "Fork draft changed before it could be restored"
    );
    let mut body = pending.body.clone();
    body.as_object_mut()
        .context("Fork draft is malformed")?
        .remove("nativeForkPrompt");
    let next = seal(&body, key)?;
    if let Err(error) = repo.write(&name, &next) {
        if repo.read(&name)?.as_ref() != Some(&pending.before)
            && let Err(restore) = repo.write(&name, &pending.before)
        {
            bail!("Cannot save restored fork draft: {error}; snapshot rollback failed: {restore}")
        }
        return Err(error);
    }
    Ok(())
}

pub fn load_pending_prompt(
    store: &app::store::Store,
    id: &str,
    key: Option<&SecretKey>,
) -> Result<Option<PendingPrompt>> {
    store.transaction(|tx| load_prompt(tx, id, key))
}
pub fn acknowledge_prompt(
    store: &app::store::Store,
    id: &str,
    pending: &PendingPrompt,
    key: Option<&SecretKey>,
) -> Result<()> {
    store.transaction(|tx| ack_prompt(tx, id, pending, key))
}

pub fn update_pending_prompt(
    store: &app::store::Store,
    id: &str,
    expected: &Value,
    next: &Value,
    key: Option<&SecretKey>,
) -> Result<()> {
    ensure!(next["role"] == "user", "Fork prompt is malformed");
    store.transaction(|tx| {
        let pending = load_prompt(tx, id, key)?.context("Saved fork prompt disappeared")?;
        ensure!(&pending.entry == expected, "Saved fork prompt changed");
        let mut body = pending.body.clone();
        body["nativeForkPrompt"] = next.clone();
        let name = format!("drafts/{id}");
        if let Err(error) = tx.write(&name, &seal(&body, key)?) {
            if tx.read(&name)?.as_ref() != Some(&pending.before) {
                tx.write(&name, &pending.before)
                    .context("Fork prompt rollback failed")?;
            }
            return Err(error);
        }
        Ok(())
    })
}

pub fn fork(store: &app::store::Store, request: ForkRequest<'_>) -> Result<Forked> {
    store.transaction(|tx| execute(tx, request))
}

pub fn execute(repo: &impl Repository, request: ForkRequest<'_>) -> Result<Forked> {
    let ForkRequest {
        profile,
        source,
        conversation,
        title,
        key,
        id,
        selected,
        now,
    } = request;
    ensure!(
        safe_id(&source.id) && safe_id(id) && source.id != id,
        "Invalid fork identity"
    );
    ensure!(
        !source.temporary,
        "Temporary chats cannot publish a persistent fork"
    );
    let protected = source.extra.contains_key("lock");
    ensure!(
        !protected || key.is_some(),
        "Unlock the chat before forking it"
    );
    if protected {
        let key = key.unwrap();
        let clear_title = key.open(&serde_json::from_value::<Sealed>(
            source.extra["lock"]["title"].clone(),
        )?)?;
        ensure!(
            clear_title["title"].is_string(),
            "Protected source title is malformed"
        );
        ensure!(
            clear_title["title"].as_str() == Some(title),
            "Protected source title changed; reload before forking"
        );
        if let Some(pictures) = source.extra["lock"]
            .get("pictures")
            .filter(|value| truthy(value))
        {
            let envelope = key.open(&serde_json::from_value::<Sealed>(pictures.clone())?)?;
            SecretKey::from_base64(
                envelope["key"]
                    .as_str()
                    .context("Protected picture key is malformed")?,
            )?;
        }
    }
    let mut index = repo.read("index")?.context("Chat library is unavailable")?;
    let chats = index["chats"]
        .as_array_mut()
        .context("Chat library is malformed")?;
    let current = chats
        .iter()
        .find(|chat| chat["id"] == source.id)
        .context("Source chat no longer exists")?;
    ensure!(
        current.get("lock") == source.extra.get("lock"),
        "Source chat protection changed; reload before forking"
    );
    ensure!(
        serde_json::to_value(serde_json::from_value::<Chat>(current.clone())?)?
            == serde_json::to_value(source)?,
        "Source chat changed; reload before forking"
    );
    ensure!(
        !chats.iter().any(|chat| chat["id"] == id),
        "Fork identity already exists"
    );
    let (mut messages, mut prompt, full) =
        take(&conversation.messages, selected, &source.id, title, now)?;
    let from = format!("ogpic://chat/{}/", source.id);
    let to = format!("ogpic://chat/{id}/");
    let copies = messages
        .iter()
        .chain(prompt.iter())
        .any(|entry| has_picture(entry, &from));
    let mut required = picture_names(&messages, &from);
    if let Some(prompt) = &prompt {
        required.extend(picture_names(std::slice::from_ref(prompt), &from));
    }
    if copies {
        for entry in &mut messages {
            rewrite_picture(entry, &from, &to)
        }
        if let Some(prompt) = &mut prompt {
            rewrite_picture(prompt, &from, &to);
        }
    }
    let tokens = if full && conversation.tokens != 0 {
        conversation.tokens
    } else {
        app::compaction::estimate(&app::compaction::history(&messages))
    };
    let body = Conversation {
        version: 1,
        messages,
        tokens,
        extra: conversation.extra.clone(),
    };
    let mut extra = BTreeMap::new();
    for field in ["kind", "model", "effort", "nativeProvider", "mode"] {
        if let Some(value) = source.extra.get(field).filter(|value| truthy(value)) {
            extra.insert(field.into(), value.clone());
        }
    }
    if let Some(models) = source
        .extra
        .get("models")
        .and_then(Value::as_array)
        .filter(|models| models.len() >= 2)
    {
        ensure!(
            models.iter().all(Value::is_object),
            "Source comparison models are malformed"
        );
        extra.insert("models".into(), json!(models));
    }
    if source
        .extra
        .get("speed")
        .is_some_and(|speed| speed == "standard" || speed == "fast")
    {
        extra.insert("speed".into(), source.extra["speed"].clone());
    }
    extra.insert("named".into(), json!(false));
    extra.insert("fork".into(), json!(source.id));
    extra.insert(
        "session".into(),
        source
            .extra
            .get("session")
            .filter(|session| session.as_str().is_some_and(|id| !id.is_empty()))
            .cloned()
            .unwrap_or(json!(source.id)),
    );
    let copied_title = if title.is_empty() {
        let preferences = repo.read("native-preferences")?.unwrap_or(Value::Null);
        app::localization::Localizer::new(preferences["language"].as_str().unwrap_or("en"))?
            .t("chat.new")
    } else {
        title.to_owned()
    };
    let mut chat = Chat {
        id: id.into(),
        title: copied_title.clone(),
        folder: source.folder.clone(),
        space: source.space.clone(),
        created: now,
        updated: now,
        extra,
        ..Chat::default()
    };
    if protected {
        let mut lock = source.extra["lock"].clone();
        ensure!(lock.is_object(), "Source lock is malformed");
        lock["title"] = serde_json::to_value(key.unwrap().seal(&json!({"title":copied_title}))?)?;
        chat.extra.insert("lock".into(), lock);
        chat.title.clear();
    }
    let mut documents = vec![(
        format!("chats/{id}"),
        seal(&serde_json::to_value(&body)?, key.filter(|_| protected))?,
    )];
    for kind in ["notes", "mini", "record"] {
        let Some(stored) = repo.read(&format!("{kind}/{}", source.id))? else {
            continue;
        };
        let mut value = open(&stored, key.filter(|_| protected))?;
        ensure!(value.is_object(), "Source {kind} is malformed");
        match kind {
            "notes" => {
                ensure!(value["items"].is_array(), "Source notes are malformed");
                if value["items"].as_array().unwrap().is_empty() {
                    continue;
                }
            }
            "mini" => {
                let entries = value["messages"]
                    .as_array_mut()
                    .context("Source mini chat is malformed")?;
                for entry in entries.iter_mut() {
                    ensure!(entry.is_object(), "Source mini message is malformed");
                    entry["forked"] = json!(true);
                }
                if entries.is_empty() && value.get("speed").is_none() {
                    continue;
                }
            }
            "record" => {
                if value["text"].as_str().is_none_or(|text| text.is_empty()) {
                    continue;
                }
            }
            _ => unreachable!(),
        }
        documents.push((
            format!("{kind}/{id}"),
            seal(&value, key.filter(|_| protected))?,
        ));
    }
    if let Some(prompt) = &prompt {
        let text = prompt["text"].as_str().unwrap_or_default();
        documents.push((
            format!("drafts/{id}"),
            seal(
                &json!({"version":1,"text":text,"nativeForkPrompt":prompt}),
                key.filter(|_| protected),
            )?,
        ));
    }
    for (key, _) in &documents {
        ensure!(
            repo.read(key)?.is_none(),
            "Fork destination already contains data"
        );
    }
    let media = if copies {
        Some(copy_pictures(profile, &source.id, id, &required)?)
    } else {
        None
    };
    let mut publication_attempted = false;
    let result = (|| {
        for (key, value) in &documents {
            repo.write(key, value)?;
        }
        index["chats"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::to_value(&chat)?);
        publication_attempted = true;
        repo.write("index", &index)?;
        Ok(Forked {
            chat,
            title: copied_title,
            conversation: body,
            prompt,
        })
    })();
    if let Err(error) = result {
        let mut failures = Vec::new();
        // A repository may report an error after a durable rename. Remove a
        // possibly published fresh index entry before removing its backing data.
        if publication_attempted {
            match repo.read("index") {
                Ok(Some(mut current)) => {
                    if let Some(chats) = current["chats"].as_array_mut() {
                        let count = chats.len();
                        chats.retain(|chat| chat["id"] != id);
                        if chats.len() != count
                            && let Err(cleanup) = repo.write("index", &current)
                        {
                            bail!(
                                "Fork failed: {error}; index rollback failed: {cleanup}; fork backing data retained to preserve the published conversation"
                            );
                        }
                    } else {
                        bail!(
                            "Fork failed: {error}; index became malformed; fork backing data retained"
                        );
                    }
                }
                Ok(None) => {
                    bail!("Fork failed: {error}; index disappeared; fork backing data retained")
                }
                Err(cleanup) => bail!(
                    "Fork failed: {error}; cannot inspect index: {cleanup}; fork backing data retained"
                ),
            }
        }
        for (key, _) in &documents {
            if let Err(cleanup) = repo.remove(key) {
                failures.push(format!("{key}: {cleanup}"));
            }
        }
        if let Some(media) = media
            && let Err(cleanup) = fs::remove_dir_all(&media)
        {
            failures.push(format!("media: {cleanup}"));
        }
        if !failures.is_empty() {
            bail!(
                "Fork failed: {error}; incomplete cleanup: {}",
                failures.join("; ")
            )
        }
        return Err(error);
    }
    result
}

fn open(value: &Value, key: Option<&SecretKey>) -> Result<Value> {
    if let Some(sealed) = value.get("sealed") {
        return key
            .context("Source side data is encrypted; no key is available")?
            .open(&serde_json::from_value::<Sealed>(sealed.clone())?);
    }
    Ok(value.clone())
}
fn seal(value: &Value, key: Option<&SecretKey>) -> Result<Value> {
    Ok(if let Some(key) = key {
        json!({"version":1,"sealed":key.seal(value)?})
    } else {
        value.clone()
    })
}
pub fn take(
    messages: &[Value],
    selected: usize,
    source: &str,
    title: &str,
    now: i64,
) -> Result<(Vec<Value>, Option<Value>, bool)> {
    ensure!(selected <= messages.len(), "Message no longer exists");
    let entry = messages.get(selected);
    ensure!(
        entry.is_none_or(|entry| matches!(
            entry["role"].as_str(),
            Some("user" | "assistant" | "multi")
        )),
        "This message cannot start a fork"
    );
    let user = entry.is_some_and(real_question);
    let cut = if user {
        selected
    } else {
        messages
            .iter()
            .enumerate()
            .find(|(at, entry)| *at > selected && real_question(entry))
            .map(|(at, _)| at)
            .unwrap_or(messages.len())
    };
    let mut taken = messages[..cut].to_vec();
    if taken.last().is_some_and(|entry| entry["role"] == "fork") {
        taken.pop();
    }
    ensure!(
        user || taken.iter().any(real_question),
        "There is no question to fork"
    );
    for entry in &mut taken {
        ensure!(entry.is_object(), "Source message is malformed");
        entry["forked"] = json!(true);
    }
    taken.push(json!({"role":"fork","from":source,"title":title,"at":now}));
    Ok((
        taken,
        user.then(|| entry.unwrap().clone()),
        cut >= messages.len(),
    ))
}
fn real_question(entry: &Value) -> bool {
    entry["role"] == "user"
        && (entry["text"].is_string() || entry.get("nativeGeneratedImages").is_none())
}
fn has_picture(entry: &Value, prefix: &str) -> bool {
    content_strings(entry)
        .iter()
        .any(|text| text.contains(prefix))
        || (entry["role"] == "multi"
            && entry["responses"].as_array().is_some_and(|responses| {
                responses.iter().any(|entry| {
                    entry["content"]
                        .as_str()
                        .is_some_and(|text| text.contains(prefix))
                })
            }))
}
fn rewrite_picture(entry: &mut Value, from: &str, to: &str) {
    for field in ["nativeGeneratedImages", "images"] {
        if let Some(images) = entry.get_mut(field).and_then(Value::as_array_mut) {
            for image in images {
                if let Some(value) = image.get_mut("url")
                    && let Some(url) = value.as_str().filter(|url| url.contains(from))
                {
                    *value = json!(url.replace(from, to));
                }
            }
        }
    }
    if let Some(content) = entry["content"].as_str().filter(|text| text.contains(from)) {
        entry["content"] = json!(content.replace(from, to));
    }
    if let Some(parts) = entry.get_mut("content").and_then(Value::as_array_mut) {
        for part in parts {
            let value = if part["type"] == "image_url" {
                part.pointer_mut("/image_url/url")
            } else if part["type"] == "text" {
                part.get_mut("text")
            } else {
                None
            };
            if let Some(value) = value
                && let Some(text) = value.as_str().filter(|text| text.contains(from))
            {
                *value = json!(text.replace(from, to));
            }
        }
    }
    if entry["role"] == "multi"
        && let Some(responses) = entry["responses"].as_array_mut()
    {
        for response in responses {
            rewrite_picture(response, from, to)
        }
    }
}
fn picture_names(entries: &[Value], prefix: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for entry in entries {
        for text in content_strings(entry) {
            for rest in text.split(prefix).skip(1) {
                for length in [25, 24] {
                    if let Some(name) = rest.get(..length).filter(|name| safe_name(name)) {
                        names.insert(name.into());
                        break;
                    }
                }
            }
        }
        if entry["role"] == "multi"
            && let Some(responses) = entry["responses"].as_array()
        {
            names.extend(picture_names(responses, prefix));
        }
    }
    names
}
fn content_strings(entry: &Value) -> Vec<&str> {
    let mut strings: Vec<_> = entry["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| {
            if part["type"] == "image_url" {
                part.pointer("/image_url/url").and_then(Value::as_str)
            } else if part["type"] == "text" {
                part["text"].as_str()
            } else {
                None
            }
        })
        .collect();
    if let Some(text) = entry["content"].as_str() {
        strings.push(text);
    }
    for field in ["nativeGeneratedImages", "images"] {
        strings.extend(
            entry[field]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|image| image["url"].as_str()),
        );
    }
    strings
}
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::String(value) => !value.is_empty(),
        Value::Number(value) => value.as_f64().is_some_and(|value| value != 0.),
        _ => true,
    }
}
fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 100
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
fn safe_name(name: &str) -> bool {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    stem.len() == 20
        && stem
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && matches!(ext, "jpg" | "webp")
}
fn directory(path: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        metadata.is_dir() && !metadata.file_type().is_symlink(),
        "Picture store is not an owned directory"
    );
    Ok(())
}
fn copy_pictures(
    profile: &Path,
    source: &str,
    id: &str,
    required: &BTreeSet<String>,
) -> Result<PathBuf> {
    directory(profile)?;
    let root = profile.join("pictures");
    directory(&root)?;
    let source = root.join(source);
    directory(&source)?;
    let destination = root.join(id);
    let mut options = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        options.mode(0o700);
    }
    options
        .create(&destination)
        .context("Cannot create fork picture store")?;
    let result = (|| {
        let mut copied = 0;
        for item in fs::read_dir(source)? {
            let item = item?;
            let name = item.file_name();
            let Some(name) = name.to_str().filter(|name| safe_name(name)) else {
                continue;
            };
            ensure!(
                item.file_type()?.is_file(),
                "Source picture is not a regular file"
            );
            let path = destination.join(name);
            let mut options = fs::OpenOptions::new();
            options.read(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.custom_flags(nix::libc::O_NOFOLLOW);
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                options.custom_flags(0x00200000); /* FILE_FLAG_OPEN_REPARSE_POINT */
            }
            let mut input = options.open(item.path())?;
            ensure!(
                input.metadata()?.is_file(),
                "Source picture is not a regular file"
            );
            let mut output_options = fs::OpenOptions::new();
            output_options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                output_options.mode(0o600);
            }
            let mut output = output_options.open(&path)?;
            std::io::copy(&mut input, &mut output)?;
            output.sync_all()?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
            }
            copied += 1;
        }
        ensure!(
            copied > 0,
            "The transcript references pictures but their store is empty"
        );
        ensure!(
            !required.is_empty(),
            "The transcript has invalid picture references"
        );
        for name in required {
            ensure!(
                destination.join(name).is_file(),
                "A referenced picture is missing from its source store: {name}"
            );
        }
        Ok(())
    })();
    if let Err(error) = result {
        let cleanup = fs::remove_dir_all(&destination);
        if let Err(cleanup) = cleanup {
            bail!("Picture copy failed: {error}; cleanup failed: {cleanup}")
        }
        return Err(error);
    }
    Ok(destination)
}
