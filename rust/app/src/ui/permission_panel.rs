use super::*;
use scoria::permissions::{self, Mode, ModeHandle};

pub(super) struct PendingApproval {
    pub id: uuid::Uuid,
    pub name: String,
    pub arguments: Value,
    pub cwd: PathBuf,
    pub annotations: Option<Value>,
    pub reply: mpsc::Sender<bool>,
    pub owner: Arc<AtomicBool>,
    pub mode: ModeHandle,
}
impl PendingApproval {
    fn active(&self) -> bool {
        !self.owner.load(Ordering::Acquire)
    }
    fn quiet(&self, mode: Mode) -> bool {
        !permissions::needs_approval(
            permissions::Platform::native(),
            mode,
            permissions::native_name(&self.name),
            &self.arguments,
            &self.cwd.to_string_lossy(),
            self.annotations.as_ref(),
        )
    }
}
fn settle(pending: &mut Option<PendingApproval>, id: Option<uuid::Uuid>, allow: bool) {
    if id.is_some_and(|id| pending.as_ref().is_none_or(|pending| pending.id != id)) {
        return;
    }
    if let Some(pending) = pending.take() {
        let allow = allow && pending.active();
        let _ = pending.reply.send(allow);
    }
}
fn resolve_mode(pending: &mut Option<PendingApproval>, mode: &ModeHandle) {
    if pending.as_ref().is_some_and(|pending| {
        pending.active() && pending.mode.same_owner(mode) && pending.quiet(mode.get())
    }) {
        settle(pending, None, true);
    }
}
impl Scoria {
    pub(super) fn sync_permission_mode(&mut self) {
        let mode = Mode::saved(&self.pane_mode);
        if self.permission_owner != self.active {
            self.permission_mode = ModeHandle::new(mode);
            self.permission_owner = self.active.clone();
        } else {
            self.permission_mode.set(mode);
        }
    }
    pub(super) fn answer_approval(&mut self, id: Option<uuid::Uuid>, allow: bool) {
        let readonly_owner = self.read_only
            && self
                .pending_approval
                .as_ref()
                .is_some_and(|pending| pending.mode.same_owner(&self.permission_mode));
        settle(&mut self.pending_approval, id, allow && !readonly_owner);
    }
    pub(super) fn resolve_mode_approval(&mut self) {
        if self.read_only {
            return;
        }
        resolve_mode(&mut self.pending_approval, &self.permission_mode);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request(
        mode: &ModeHandle,
        command: &str,
    ) -> (Option<PendingApproval>, mpsc::Receiver<bool>) {
        let (tx, rx) = mpsc::channel();
        (
            Some(PendingApproval {
                id: uuid::Uuid::new_v4(),
                name: scoria::commands::shell_name().into(),
                arguments: json!({"command":command}),
                cwd: PathBuf::from(if cfg!(windows) {
                    r"C:\Project"
                } else {
                    "/project"
                }),
                annotations: None,
                reply: tx,
                owner: Arc::new(AtomicBool::new(false)),
                mode: mode.clone(),
            }),
            rx,
        )
    }
    #[core::prelude::v1::test]
    fn mode_settlement_clears_the_card_and_reply_together_only_when_allowed() {
        let mode = ModeHandle::new(Mode::Ask);
        let (mut pending, rx) = request(&mode, "echo safe");
        mode.set(Mode::Auto);
        resolve_mode(&mut pending, &mode);
        assert!(pending.is_none());
        assert!(rx.recv().unwrap());
        let (mut pending, rx) = request(&mode, "rm owned.txt");
        resolve_mode(&mut pending, &mode);
        assert!(pending.is_some());
        assert!(rx.try_recv().is_err());
        mode.set(Mode::Full);
        resolve_mode(&mut pending, &mode);
        assert!(pending.is_none());
        assert!(rx.recv().unwrap());
    }
    #[core::prelude::v1::test]
    fn stale_card_actions_cannot_answer_a_newer_request() {
        let mode = ModeHandle::default();
        let (mut pending, rx) = request(&mode, "echo safe");
        let id = pending.as_ref().unwrap().id;
        settle(&mut pending, Some(uuid::Uuid::new_v4()), true);
        assert!(pending.is_some());
        assert!(rx.try_recv().is_err());
        settle(&mut pending, Some(id), false);
        assert!(pending.is_none());
        assert!(!rx.recv().unwrap());
    }
    #[core::prelude::v1::test]
    fn forwarded_worker_requests_keep_their_own_mode_and_cancellation_owner() {
        let worker = ModeHandle::default();
        let main = ModeHandle::new(Mode::Full);
        let (mut pending, rx) = request(&worker, "echo safe");
        resolve_mode(&mut pending, &main);
        assert!(pending.is_some());
        assert!(rx.try_recv().is_err());
        settle(&mut pending, None, true);
        assert!(rx.recv().unwrap());
        let (mut pending, rx) = request(&worker, "echo safe");
        pending
            .as_ref()
            .unwrap()
            .owner
            .store(true, Ordering::Release);
        settle(&mut pending, None, true);
        assert!(!rx.recv().unwrap());
    }
}
