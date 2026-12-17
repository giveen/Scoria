//! Owner-bound notes badge loads. Tickets contain no key; only the background
//! task owns a short-lived zeroizing key snapshot while reading/decrypting.
use crate::{crypto::SecretKey, store::Store};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone)]
pub struct Ticket {
    owner: String,
    lock: Option<Value>,
    generation: u64,
    cancel: Arc<AtomicBool>,
}
impl Ticket {
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }
    pub fn read(&self, store: &Store, key: Option<&SecretKey>) -> anyhow::Result<Option<usize>> {
        self.read_with(key, |name| store.read(name))
    }
    fn read_with(
        &self,
        key: Option<&SecretKey>,
        read: impl FnOnce(&str) -> anyhow::Result<Option<Value>>,
    ) -> anyhow::Result<Option<usize>> {
        if self.cancelled() {
            return Ok(None);
        }
        let value = read(&format!("notes/{}", self.owner))?.unwrap_or_else(|| json!({"items":[]}));
        if self.cancelled() {
            return Ok(None);
        }
        let body = if let Some(sealed) = value.get("sealed") {
            let key = key.ok_or_else(|| anyhow::anyhow!("Unlock the chat to read its notes"))?;
            key.open(&serde_json::from_value(sealed.clone())?)?
        } else {
            value
        };
        if self.cancelled() {
            return Ok(None);
        }
        Ok(Some(super::unfinished_notes(&body)))
    }
}

#[derive(Default)]
pub struct BadgeCache {
    generation: u64,
    pending: Option<Ticket>,
    value: Option<(String, Option<Value>, usize)>,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Completion {
    Stale,
    Applied,
    Failed(String),
}
impl BadgeCache {
    fn cancel(&mut self) {
        if let Some(ticket) = self.pending.take() {
            ticket.cancel.store(true, Ordering::Release);
        }
    }
    pub fn begin(&mut self, owner: String, lock: Option<Value>) -> Ticket {
        self.cancel();
        self.value = None;
        self.generation = self.generation.wrapping_add(1);
        let ticket = Ticket {
            owner,
            lock,
            generation: self.generation,
            cancel: Arc::new(AtomicBool::new(false)),
        };
        self.pending = Some(ticket.clone());
        ticket
    }
    pub fn clear(&mut self) {
        self.cancel();
        self.value = None;
    }
    /// Shelf/save already holds this owner's body; no additional I/O is needed.
    pub fn known(&mut self, owner: String, lock: Option<Value>, count: usize) {
        self.cancel();
        self.value = Some((owner, lock, count));
    }
    pub fn count(&self, owner: Option<&str>, lock: Option<&Value>, can_read: bool) -> usize {
        if !can_read {
            return 0;
        }
        self.value
            .as_ref()
            .filter(|(id, saved, _)| Some(id.as_str()) == owner && saved.as_ref() == lock)
            .map_or(0, |(_, _, count)| *count)
    }
    pub fn complete(
        &mut self,
        ticket: &Ticket,
        owner: Option<&str>,
        lock: Option<&Value>,
        can_read: bool,
        result: Result<usize, String>,
    ) -> Completion {
        let current = self.pending.as_ref().is_some_and(|current| {
            current.generation == ticket.generation && Arc::ptr_eq(&current.cancel, &ticket.cancel)
        });
        if !current || ticket.cancelled() {
            return Completion::Stale;
        }
        self.cancel();
        if !can_read || owner != Some(ticket.owner.as_str()) || lock != ticket.lock.as_ref() {
            self.value = None;
            return Completion::Stale;
        }
        match result {
            Ok(count) => {
                self.value = Some((ticket.owner.clone(), ticket.lock.clone(), count));
                Completion::Applied
            }
            Err(error) => {
                self.value = None;
                Completion::Failed(error)
            }
        }
    }
}
impl Drop for BadgeCache {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reset_and_newer_results_reject_old_generations_even_for_the_same_owner() {
        let mut cache = BadgeCache::default();
        let old = cache.begin("same".into(), None);
        cache.known("same".into(), None, 7);
        assert!(old.cancelled());
        assert_eq!(
            cache.complete(&old, Some("same"), None, true, Ok(99)),
            Completion::Stale
        );
        assert_eq!(cache.count(Some("same"), None, true), 7);
        drop(cache);
        let mut original = BadgeCache::default();
        let old = original.begin("same".into(), None);
        drop(original);
        assert!(old.cancelled());
        let mut cache = BadgeCache::default();
        let fresh = cache.begin("same".into(), None);
        assert_eq!(old.generation, fresh.generation);
        assert_eq!(
            cache.complete(&old, Some("same"), None, true, Ok(99)),
            Completion::Stale
        );
        assert_eq!(
            cache.complete(&fresh, Some("same"), None, true, Ok(3)),
            Completion::Applied
        );
        assert_eq!(cache.count(Some("same"), None, true), 3);
    }
    #[test]
    fn owner_lock_and_current_unlock_are_checked_again_before_publication() {
        for (owner, lock, can_read) in [
            ("other", Some(json!({"key":"one"})), true),
            ("one", Some(json!({"key":"two"})), true),
            ("one", Some(json!({"key":"one"})), false),
        ] {
            let mut cache = BadgeCache::default();
            let first = Some(json!({"key":"one"}));
            let ticket = cache.begin("one".into(), first.clone());
            assert_eq!(
                cache.complete(&ticket, Some(owner), lock.as_ref(), can_read, Ok(9)),
                Completion::Stale
            );
            assert_eq!(cache.count(Some("one"), first.as_ref(), true), 0);
        }
    }
    #[test]
    fn cancellation_between_read_and_decrypt_discards_data_and_key_errors() {
        let mut cache = BadgeCache::default();
        let ticket = cache.begin("one".into(), Some(json!({"key":1})));
        let result = ticket
            .read_with(None, |_| {
                cache.clear();
                Ok(Some(
                    json!({"sealed":{"invalid":"never decrypt this stale result"}}),
                ))
            })
            .unwrap();
        assert_eq!(result, None);
        assert!(ticket.cancelled());
    }
    #[test]
    fn actual_store_cipher_count_and_failure_run_on_an_owned_worker() {
        let folder =
            std::env::temp_dir().join(format!("scoria-notes-badge-{}", uuid::Uuid::new_v4()));
        let store = Store::new(folder.clone());
        let key = SecretKey::random();
        store.write("notes/one",&json!({"sealed":key.seal(&json!({"items":[{"text":"one"},{"text":"two"},{"text":"done","done":true}]})).unwrap()})).unwrap();
        let mut cache = BadgeCache::default();
        let ticket = cache.begin("one".into(), Some(json!({"key":1})));
        let worker = ticket.clone();
        let ui_thread = std::thread::current().id();
        let result = std::thread::spawn(move || {
            assert_ne!(ui_thread, std::thread::current().id());
            worker.read(&store, Some(&key)).unwrap().unwrap()
        })
        .join()
        .unwrap();
        assert_eq!(
            cache.complete(
                &ticket,
                Some("one"),
                Some(&json!({"key":1})),
                true,
                Ok(result)
            ),
            Completion::Applied
        );
        assert_eq!(cache.count(Some("one"), Some(&json!({"key":1})), false), 0);
        let ticket = cache.begin("one".into(), None);
        assert!(
            ticket
                .read(&Store::new(folder.clone()), Some(&SecretKey::random()))
                .is_err()
        );
        assert_eq!(
            cache.complete(
                &ticket,
                Some("one"),
                None,
                true,
                Err("owned load failed".into())
            ),
            Completion::Failed("owned load failed".into())
        );
        std::fs::remove_dir_all(folder).unwrap();
    }
}
