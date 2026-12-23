use super::*;
use scoria::{
    agent::QuestionReply,
    ask_user::{Answer, Question},
};

pub(super) struct AskUi {
    pub input: Entity<TextInput>,
    focus: FocusHandle,
    pending: Option<Pending>,
    focus_pending: bool,
}
struct Pending {
    id: uuid::Uuid,
    chat: Option<String>,
    owner: Arc<AtomicBool>,
    questions: Vec<Question>,
    answers: Vec<Answer>,
    index: usize,
    busy: bool,
    motion: u64,
    reply: mpsc::Sender<QuestionReply>,
}
/// A question card that belongs to a chat whose turn is not on screen.
/// The waiting worker keeps its reply channel; reopening the chat restores
/// the same questions, answers and input position.
pub(super) struct ParkedQuestion {
    pub(super) questions: Vec<Question>,
    pub(super) answers: Vec<Answer>,
    pub(super) index: usize,
    pub(super) owner: Arc<AtomicBool>,
    pub(super) reply: mpsc::Sender<QuestionReply>,
}
impl ParkedQuestion {
    pub(super) fn new(
        questions: Vec<Question>,
        reply: mpsc::Sender<QuestionReply>,
        owner: Arc<AtomicBool>,
    ) -> Self {
        let answers = vec![Answer::default(); questions.len()];
        Self {
            questions,
            answers,
            index: 0,
            owner,
            reply,
        }
    }
}
pub(super) fn valid_questions(questions: &[Question]) -> bool {
    !questions.is_empty()
        && questions.len() <= 4
        && questions
            .iter()
            .all(|question| (2..=4).contains(&question.options.len()))
}
impl Pending {
    fn owned_by(&self, owner: &Arc<AtomicBool>) -> bool {
        Arc::ptr_eq(&self.owner, owner)
    }
}
fn take_owned(pending: &mut Option<Pending>, owner: &Arc<AtomicBool>) -> Option<Pending> {
    if pending
        .as_ref()
        .is_some_and(|pending| pending.owned_by(owner))
    {
        pending.take()
    } else {
        None
    }
}
#[derive(Debug, PartialEq)]
enum Admission {
    Reject,
    Admit,
    ReplaceStale,
}
fn admission(incoming_valid: bool, pending: bool, pending_valid: bool) -> Admission {
    if !incoming_valid || (pending && pending_valid) {
        Admission::Reject
    } else if pending {
        Admission::ReplaceStale
    } else {
        Admission::Admit
    }
}
#[derive(Clone)]
pub(super) enum AskCommand {
    Pick(uuid::Uuid, usize),
    Back(uuid::Uuid),
    Go(uuid::Uuid),
    Skip(uuid::Uuid),
    Stop(uuid::Uuid),
}
impl AskUi {
    pub fn request_focus(&mut self) {
        self.focus_pending = true;
    }
    pub fn active(&self) -> bool {
        self.pending.is_some()
    }
    pub fn new(cx: &mut Context<Scoria>) -> Self {
        Self {
            input: cx.new(|cx| TextInput::new("", false, cx)),
            focus: cx.focus_handle(),
            pending: None,
            focus_pending: false,
        }
    }
}
impl Scoria {
    pub(super) fn init_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.ask.input.clone();
        self.subscriptions.push(cx.subscribe_in(
            &input,
            window,
            |this, input, event, window, cx| {
                if !this.ask_valid() {
                    return;
                }
                match event {
                    InputEvent::Change => {
                        let text = scoria::ask_user::normalize_text(input.read(cx).text());
                        if let Some(pending) = &mut this.ask.pending {
                            let answer = &mut pending.answers[pending.index];
                            answer.text = text;
                            if !answer.text.is_empty() && !pending.questions[pending.index].multi {
                                answer.picks.clear();
                            }
                        }
                        cx.notify();
                    }
                    InputEvent::Submit => {
                        if let Some(pending) = &this.ask.pending {
                            this.ask_command(AskCommand::Go(pending.id), window, cx);
                        }
                    }
                }
            },
        ));
        let entity = cx.entity().downgrade();
        let handle = window.window_handle();
        self.subscriptions
            .push(cx.intercept_keystrokes(move |event, window, cx| {
                if window.window_handle() != handle
                    || event.keystroke.modifiers.control
                    || event.keystroke.modifiers.platform
                    || event.keystroke.modifiers.alt
                {
                    return;
                }
                let key = event.keystroke.key.as_str();
                if !matches!(key, "1" | "2" | "3" | "4") {
                    return;
                }
                let consumed = entity
                    .update(cx, |this, cx| {
                        if !this.ask_valid()
                            || this.settings.is_some()
                            || this.overlay.is_some()
                            || this.photo.active()
                            || !this.ask.focus.contains_focused(window, cx)
                        {
                            return false;
                        }
                        let own = this.ask.input.read(cx).focus_handle(cx).is_focused(window);
                        if own && !this.ask.input.read(cx).text().is_empty() {
                            return false;
                        }
                        if this.ask.input.update(cx, |input, cx| {
                            input.marked_text_range(window, cx).is_some()
                        }) {
                            return false;
                        }
                        let pending = this.ask.pending.as_ref().unwrap();
                        let index = key.parse::<usize>().unwrap() - 1;
                        if index >= pending.questions[pending.index].options.len() {
                            return false;
                        }
                        this.ask_command(AskCommand::Pick(pending.id, index), window, cx);
                        true
                    })
                    .unwrap_or(false);
                if consumed {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }));
    }
    fn ask_valid(&self) -> bool {
        self.ask.pending.as_ref().is_some_and(|pending| {
            pending.chat == self.active && self.ask_owner_valid(&pending.owner)
        })
    }
    fn ask_owner_valid(&self, owner: &Arc<AtomicBool>) -> bool {
        self.busy
            && !self.read_only
            && !self.routine_worker
            && !self.quick.deleting
            && !self.protection_changing.load(Ordering::Acquire)
            && Arc::ptr_eq(owner, &self.cancel)
            && !owner.load(Ordering::Acquire)
            && !self.active.as_ref().is_some_and(|id| {
                self.library.chats.iter().any(|chat| {
                    &chat.id == id
                        && chat
                            .extra
                            .get("lock")
                            .is_some_and(scoria::localization::js_truthy)
                }) && !self.unlocked.contains_key(id)
            })
    }
    pub(super) fn cancel_ask_for_owner(
        &mut self,
        owner: &Arc<AtomicBool>,
        reason: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(pending) = take_owned(&mut self.ask.pending, owner) {
            let _ = pending
                .reply
                .send(QuestionReply::Interrupted(reason.into()));
            self.clear_ask_input(cx);
        }
    }
    pub(super) fn cancel_ask(&mut self, reason: &str, cx: &mut Context<Self>) {
        if let Some(pending) = self.ask.pending.take() {
            let _ = pending
                .reply
                .send(QuestionReply::Interrupted(reason.into()));
        }
        self.clear_ask_input(cx);
    }
    fn clear_ask_input(&mut self, cx: &mut Context<Self>) {
        self.ask.focus_pending = false;
        self.ask
            .input
            .update(cx, |input, cx| input.set_external_text(String::new(), cx));
    }
    pub(super) fn sync_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ask.pending.is_some() && !self.ask_valid() {
            self.cancel_ask(scoria::ask_user::error("cancelled").unwrap(), cx);
        }
        if self.ask_valid()
            && self.ask.focus_pending
            && self.settings.is_none()
            && self.overlay.is_none()
            && !self.photo.active()
        {
            window.focus(&self.ask.input.focus_handle(cx), cx);
            self.ask.focus_pending = false;
        }
        let p = self.chat_palette();
        let placeholder = self.t("ask.own");
        self.ask.input.update(cx, |input, cx| {
            input.set_placeholder(placeholder, cx);
            input.set_colors(p.text, p.muted, cx);
        });
    }
    /// Move the active chat's question card into a parked turn without
    /// interrupting the model worker that is waiting on it.
    pub(super) fn park_question(&mut self, cx: &mut Context<Self>) -> Option<ParkedQuestion> {
        if !self.ask_valid() {
            if self.ask.pending.is_some() {
                self.cancel_ask(scoria::ask_user::error("cancelled").unwrap(), cx);
            }
            return None;
        }
        let pending = self.ask.pending.take()?;
        self.clear_ask_input(cx);
        Some(ParkedQuestion {
            questions: pending.questions,
            answers: pending.answers,
            index: pending.index,
            owner: pending.owner,
            reply: pending.reply,
        })
    }
    /// Put a parked question back on screen after its chat is restored.
    pub(super) fn restore_parked_question(
        &mut self,
        parked: ParkedQuestion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let incoming_valid =
            self.ask_owner_valid(&parked.owner) && valid_questions(&parked.questions);
        if !incoming_valid {
            let reason = if parked.owner.load(Ordering::Acquire) {
                "cancelled"
            } else {
                "side"
            };
            let _ = parked.reply.send(QuestionReply::Interrupted(
                scoria::ask_user::error(reason).unwrap().into(),
            ));
            return;
        }
        if self.ask.pending.is_some() {
            self.cancel_ask(scoria::ask_user::error("cancelled").unwrap(), cx);
        }
        let count = parked.questions.len();
        let answers = if parked.answers.len() == count {
            parked.answers
        } else {
            vec![Answer::default(); count]
        };
        let index = parked.index.min(count - 1);
        let text = answers[index].text.clone();
        let note = self
            .t("notify.asks")
            .replace("{text}", &parked.questions[0].question);
        self.ask.pending = Some(Pending {
            id: uuid::Uuid::new_v4(),
            chat: self.active.clone(),
            owner: parked.owner,
            questions: parked.questions,
            answers,
            index,
            busy: false,
            motion: 0,
            reply: parked.reply,
        });
        self.ask.input.update(cx, |input, cx| {
            input.set_external_text(text, cx);
        });
        self.ask.focus_pending = true;
        self.sync_ask(window, cx);
        self.notify_reply(&note, window, cx);
        cx.notify();
    }
    pub(super) fn accept_question(
        &mut self,
        questions: Vec<Question>,
        reply: mpsc::Sender<QuestionReply>,
        owner: Arc<AtomicBool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let incoming_valid = self.ask_owner_valid(&owner) && valid_questions(&questions);
        let decision = admission(incoming_valid, self.ask.pending.is_some(), self.ask_valid());
        if decision == Admission::Reject {
            let _ = reply.send(QuestionReply::Interrupted(
                scoria::ask_user::error("side").unwrap().into(),
            ));
            return;
        }
        if decision == Admission::ReplaceStale {
            self.cancel_ask(scoria::ask_user::error("cancelled").unwrap(), cx);
        }
        let count = questions.len();
        let text = self
            .t("notify.asks")
            .replace("{text}", &questions[0].question);
        self.ask.pending = Some(Pending {
            id: uuid::Uuid::new_v4(),
            chat: self.active.clone(),
            owner,
            questions,
            answers: vec![Answer::default(); count],
            index: 0,
            busy: false,
            motion: 0,
            reply,
        });
        if !self.ask_valid() {
            self.cancel_ask(scoria::ask_user::error("side").unwrap(), cx);
            return;
        }
        self.ask
            .input
            .update(cx, |input, cx| input.set_external_text(String::new(), cx));
        self.ask.focus_pending = true;
        self.sync_ask(window, cx);
        self.notify_reply(&text, window, cx);
        cx.notify();
    }
    fn ask_move(
        &mut self,
        step: isize,
        skipped: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.ask_valid() {
            return;
        }
        let pending = self.ask.pending.as_ref().unwrap();
        if pending.busy
            || (step > 0 && !skipped && !scoria::ask_user::given(&pending.answers[pending.index]))
        {
            return;
        }
        let next = pending.index as isize + step;
        if next < 0 {
            return;
        }
        if next as usize >= pending.questions.len() {
            let pending = self.ask.pending.take().unwrap();
            let _ = pending.reply.send(QuestionReply::Answered(pending.answers));
            self.ask
                .input
                .update(cx, |input, cx| input.set_external_text(String::new(), cx));
            window.focus(&self.composer.focus_handle(cx), cx);
        } else {
            let pending = self.ask.pending.as_mut().unwrap();
            pending.index = next as usize;
            pending.motion = pending.motion.wrapping_add(1);
            pending.busy = !cx.reduce_motion();
            let id = pending.id;
            let motion = pending.motion;
            let text = pending.answers[pending.index].text.clone();
            self.ask
                .input
                .update(cx, |input, cx| input.set_external_text(text, cx));
            self.ask.focus_pending = true;
            self.sync_ask(window, cx);
            if !cx.reduce_motion() {
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(if step > 0 { 340 } else { 300 }))
                        .await;
                    let _ = this.update_in(cx, |this, _, cx| {
                        if let Some(pending) = this
                            .ask
                            .pending
                            .as_mut()
                            .filter(|pending| pending.id == id && pending.motion == motion)
                        {
                            pending.busy = false;
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        }
        cx.notify();
    }
    pub(super) fn ask_command(
        &mut self,
        command: AskCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.ask_valid()
            || self.settings.is_some()
            || self.overlay.is_some()
            || self.photo.active()
        {
            return;
        }
        let id = match command {
            AskCommand::Pick(id, _)
            | AskCommand::Back(id)
            | AskCommand::Go(id)
            | AskCommand::Skip(id)
            | AskCommand::Stop(id) => id,
        };
        let pending = self.ask.pending.as_mut().unwrap();
        if pending.id != id || (pending.busy && !matches!(&command, AskCommand::Stop(_))) {
            return;
        }
        match command {
            AskCommand::Back(_) => self.ask_move(-1, false, window, cx),
            AskCommand::Go(_) => self.ask_move(1, false, window, cx),
            AskCommand::Skip(_) => {
                pending.answers[pending.index] = Answer::default();
                self.ask_move(1, true, window, cx);
            }
            AskCommand::Stop(_) => {
                self.cancel.store(true, Ordering::Release);
                self.cancel_ask(scoria::ask_user::error("cancelled").unwrap(), cx);
                self.status = self.t("composer.stopping");
            }
            AskCommand::Pick(_, choice) => {
                let question = &pending.questions[pending.index];
                if choice >= question.options.len() {
                    return;
                }
                let answer = &mut pending.answers[pending.index];
                if question.multi {
                    if answer.picks.contains(&choice) {
                        answer.picks.retain(|n| *n != choice);
                    } else {
                        answer.picks.push(choice);
                        answer.picks.sort_unstable();
                    }
                } else {
                    answer.picks = vec![choice];
                    answer.text.clear();
                    pending.busy = true;
                    let index = pending.index;
                    self.ask
                        .input
                        .update(cx, |input, cx| input.set_external_text(String::new(), cx));
                    let beat = if cx.reduce_motion() { 0 } else { 260 };
                    cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(beat))
                            .await;
                        let _ = this.update_in(cx, |this, window, cx| {
                            if this
                                .ask
                                .pending
                                .as_ref()
                                .is_some_and(|p| p.id == id && p.index == index)
                                && this.ask_valid()
                            {
                                this.ask.pending.as_mut().unwrap().busy = false;
                                this.ask_move(1, false, window, cx);
                            }
                        });
                    })
                    .detach();
                }
            }
        }
        cx.notify();
    }
    fn ask_button(
        &self,
        id: String,
        label: String,
        command: AskCommand,
        enabled: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.chat_palette();
        let go = id == "ask-go";
        let back = id == "ask-back";
        let display = if go {
            if matches!(command, AskCommand::Go(_))
                && self
                    .ask
                    .pending
                    .as_ref()
                    .is_some_and(|p| p.index + 1 == p.questions.len())
            {
                "ask-send.svg".to_owned()
            } else {
                "ask-next.svg".to_owned()
            }
        } else if back {
            "ask-back.svg".to_owned()
        } else {
            label.clone()
        };
        div()
            .id(SharedString::from(id))
            .focusable()
            .tab_stop(enabled)
            .role(Role::Button)
            .aria_label(label.clone())
            .cursor(if enabled {
                CursorStyle::PointingHand
            } else {
                CursorStyle::Arrow
            })
            .px(design(8.))
            .h(design(34.))
            .when(go, |s| s.w(design(34.)).px(design(0.)).bg(rgb(p.accent)))
            .when(back, |s| {
                s.w(design(22.))
                    .h(design(22.))
                    .px(design(0.))
                    .ml(design(-5.))
            })
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(rgb(if go { p.on_accent } else { p.muted }))
            .opacity(if enabled { 1. } else { 0.28 })
            .hover(move |s| s.bg(rgba((p.text << 8) | 18)))
            .on_click(cx.listener({
                let command = command.clone();
                move |this, _, window, cx| {
                    if enabled {
                        this.ask_command(command.clone(), window, cx);
                    }
                }
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if enabled && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    window.prevent_default();
                    cx.stop_propagation();
                    this.ask_command(command.clone(), window, cx);
                }
            }))
            .when(go || back, |s| {
                s.child(
                    svg()
                        .path(SharedString::from(display.clone()))
                        .size(design(if back { 15. } else { 17. }))
                        .text_color(rgb(if go { p.on_accent } else { p.muted })),
                )
            })
            .when(!go && !back, |s| s.child(display))
            .into_any_element()
    }
    pub(super) fn ask_view(&self, cx: &Context<Self>) -> AnyElement {
        let Some(pending) = &self.ask.pending else {
            return div().into_any_element();
        };
        let question = &pending.questions[pending.index];
        let answer = &pending.answers[pending.index];
        let id = pending.id;
        let p = self.chat_palette();
        let mut head = div()
            .flex()
            .items_center()
            .gap(design(8.))
            .min_h(design(22.))
            .px(design(4.))
            .text_size(design(12.5))
            .font_weight(FontWeight(650.))
            .text_color(rgba((p.text << 8) | 118));
        if pending.index > 0 {
            head = head.child(self.ask_button(
                "ask-back".into(),
                self.t("ask.back"),
                AskCommand::Back(id),
                !pending.busy,
                cx,
            ));
        }
        head = head
            .child(question.header.to_uppercase())
            .child(div().flex_1());
        if pending.questions.len() > 1 {
            head = head.child(
                self.t("ask.count")
                    .replace("{n}", &(pending.index + 1).to_string())
                    .replace("{total}", &pending.questions.len().to_string()),
            );
        }
        if self.quick.is_quick {
            head = head.child(self.ask_stop_view(cx));
        }
        let mut card = div()
            .id("ask-card")
            .track_focus(&self.ask.focus)
            .role(Role::Group)
            .aria_label(self.t("ask.label"))
            .relative()
            .flex()
            .flex_col()
            .px(design(16.))
            .pt(design(18.))
            .pb(design(12.))
            .rounded(design(24.))
            .bg(rgb(p.raised))
            .border(design(1.))
            .border_color(rgb(p.border))
            .child(reveal(head, id, pending.motion, 0, cx.reduce_motion()))
            .child(reveal(
                div()
                    .px(design(4.))
                    .mt(design(7.))
                    .mb(design(14.))
                    .text_size(design(21.))
                    .line_height(design(26.25))
                    .font_weight(FontWeight(650.))
                    .child(question.question.clone()),
                id,
                pending.motion,
                1,
                cx.reduce_motion(),
            ));
        let mut options = div()
            .id("ask-options")
            .flex()
            .flex_col()
            .gap(design(6.))
            .role(if question.multi {
                Role::Group
            } else {
                Role::RadioGroup
            })
            .aria_label(question.question.clone());
        for (index, option) in question.options.iter().enumerate() {
            let on = answer.picks.contains(&index);
            let color = if on { p.on_accent } else { p.text };
            let muted = if on {
                rgba((p.on_accent << 8) | 158)
            } else {
                rgba((p.text << 8) | 138)
            };
            let mut label = div()
                .flex()
                .items_center()
                .gap(design(7.))
                .child(option.label.clone());
            if option.recommended {
                label = label.child(
                    div()
                        .px(design(7.))
                        .py(design(2.))
                        .rounded_full()
                        .bg(rgba(
                            ((if on { p.on_accent } else { p.text }) << 8)
                                | if on { 36 } else { 23 },
                        ))
                        .text_size(design(11.))
                        .line_height(design(14.3))
                        .font_weight(FontWeight(650.))
                        .text_color(rgba(
                            ((if on { p.on_accent } else { p.text }) << 8)
                                | if on { 184 } else { 158 },
                        ))
                        .child(self.t("ask.recommended").to_uppercase()),
                );
            }
            let mut text = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(design(1.))
                .text_size(design(15.5))
                .font_weight(FontWeight(580.))
                .line_height(design(20.15))
                .child(label);
            if !option.description.is_empty() {
                text = text.child(
                    div()
                        .font_weight(FontWeight::NORMAL)
                        .text_size(design(13.5))
                        .line_height(design(18.225))
                        .text_color(muted)
                        .child(option.description.clone()),
                );
            }
            let mut row = div()
                .id(SharedString::from(format!("ask-option-{index}")))
                .focusable()
                .tab_stop(true)
                .role(if question.multi {
                    Role::CheckBox
                } else {
                    Role::RadioButton
                })
                .aria_label(option.label.clone())
                .aria_toggled(if on { Toggled::True } else { Toggled::False })
                .min_h(design(52.))
                .w_full()
                .flex()
                .items_center()
                .gap(design(14.))
                .px(design(14.))
                .py(design(8.))
                .rounded(design(16.))
                .border(design(1.))
                .border_color(if on {
                    rgb(p.accent)
                } else {
                    rgba((p.text << 8) | 26)
                })
                .bg(if on { rgb(p.accent) } else { rgba(0) })
                .text_color(rgb(color))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.ask_command(AskCommand::Pick(id, index), window, cx)
                }))
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        window.prevent_default();
                        cx.stop_propagation();
                        this.ask_command(AskCommand::Pick(id, index), window, cx);
                    }
                }))
                .child(
                    div()
                        .w(design(14.))
                        .text_size(design(19.))
                        .text_color(muted)
                        .child((index + 1).to_string()),
                )
                .child(text);
            if question.multi {
                row = row.child(
                    div()
                        .size(design(20.))
                        .border(design(1.5))
                        .border_color(if on { rgb(p.on_accent) } else { muted })
                        .bg(if on { rgb(p.on_accent) } else { rgba(0) })
                        .text_color(rgb(if on { p.accent } else { p.text }))
                        .rounded(design(6.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(design(13.))
                        .when(on, |s| {
                            s.child(
                                svg()
                                    .path("ask-tick.svg")
                                    .size(design(13.))
                                    .text_color(rgb(p.accent)),
                            )
                        }),
                );
            }
            options = options.child(reveal(
                row,
                id,
                pending.motion,
                index + 2,
                cx.reduce_motion(),
            ));
        }
        card = card.child(options).child(reveal(
            div()
                .flex()
                .items_center()
                .gap(design(12.))
                .mt(design(6.))
                .pt(design(6.))
                .pl(design(6.))
                .pr(design(2.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h(design(34.))
                        .child(self.ask.input.clone()),
                )
                .child(self.ask_button(
                    "ask-skip".into(),
                    self.t("ask.skip"),
                    AskCommand::Skip(id),
                    !pending.busy,
                    cx,
                ))
                .child(self.ask_button(
                    "ask-go".into(),
                    self.t(if pending.index + 1 == pending.questions.len() {
                        "ask.send"
                    } else {
                        "ask.next"
                    }),
                    AskCommand::Go(id),
                    !pending.busy && scoria::ask_user::given(answer),
                    cx,
                )),
            id,
            pending.motion,
            question.options.len() + 2,
            cx.reduce_motion(),
        ));
        let remaining = pending.questions.len() - pending.index - 1;
        let mut stack = div().relative().pt(design(if remaining > 1 {
            19.
        } else if remaining > 0 {
            10.
        } else {
            0.
        }));
        for layer in (1..=remaining.min(2)).rev() {
            stack = stack.child(
                div()
                    .absolute()
                    .top(design(if layer == 2 {
                        0.
                    } else if remaining > 1 {
                        9.
                    } else {
                        0.
                    }))
                    .left(design(if layer == 2 { 28. } else { 14. }))
                    .right(design(if layer == 2 { 28. } else { 14. }))
                    .h(design(40.))
                    .rounded(design(24.))
                    .bg(rgb(p.raised))
                    .border(design(1.))
                    .border_color(rgb(p.border))
                    .opacity(if layer == 2 { 0.6 } else { 1. }),
            );
        }
        stack = stack.child(card);
        div()
            .w_full()
            .max_w(design(if self.prefs.width == "narrow" {
                680.
            } else {
                1320.
            }))
            .flex_shrink_0()
            .child(stack)
            .into_any_element()
    }
    pub(super) fn ask_stop_view(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        if let Some(pending) = &self.ask.pending {
            let id = pending.id;
            div()
                .id("ask-stop")
                .role(Role::Button)
                .h(design(30.))
                .px(design(12.))
                .rounded_full()
                .bg(rgb(0xff4d57))
                .text_color(rgb(p.on_accent))
                .text_size(design(13.))
                .font_weight(FontWeight::MEDIUM)
                .flex()
                .items_center()
                .gap(design(6.))
                .cursor_pointer()
                .child(
                    div()
                        .size(design(8.))
                        .rounded(design(1.5))
                        .bg(rgb(p.on_accent)),
                )
                .child("End")
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.ask_command(AskCommand::Stop(id), window, cx)
                }))
                .into_any_element()
        } else {
            div().into_any_element()
        }
    }
    pub(super) fn asked_record(&self, raw: &Value, at: usize) -> AnyElement {
        let p = self.chat_palette();
        let mut row = div()
            .py(design(8.))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap(design(7.))
            .text_size(design(14.5))
            .line_height(design(20.))
            .text_color(rgb(p.text))
            .child(
                div()
                    .size(design(30.))
                    .flex_shrink_0()
                    .rounded_full()
                    .shadow(vec![BoxShadow {
                        color: rgba((p.text << 8) | 31).into(),
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(0.),
                        spread_radius: px(self.size_state.zoom),
                        inset: true,
                    }])
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        svg()
                            .path("ask-tick.svg")
                            .size(design(12.))
                            .text_color(rgba((p.text << 8) | 153)),
                    ),
            );
        if let Ok(records) = serde_json::from_value::<Vec<scoria::ask_user::Record>>(raw.clone()) {
            for (index, item) in records.into_iter().enumerate() {
                let title = [&item.question, &item.answer]
                    .into_iter()
                    .filter(|text| !text.is_empty())
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join("\n");
                let header = if item.header.is_empty() {
                    item.question
                } else {
                    item.header
                };
                let skipped = item.answer.is_empty();
                let answer = if skipped {
                    self.t("ask.skipped")
                } else {
                    item.answer
                };
                row = row.child(
                    div()
                        .id(SharedString::from(format!("asked-{at}-{index}")))
                        .tooltip(move |_, cx| cx.new(|_| AskTooltip(title.clone())).into())
                        .flex()
                        .items_baseline()
                        .gap(design(7.))
                        .rounded_full()
                        .h(design(30.))
                        .px(design(12.))
                        .pt(design(4.))
                        .pb(design(6.))
                        .max_w(design(360.))
                        .shadow(vec![BoxShadow {
                            color: rgba((p.text << 8) | 31).into(),
                            offset: point(px(0.), px(0.)),
                            blur_radius: px(0.),
                            spread_radius: px(self.size_state.zoom),
                            inset: true,
                        }])
                        .child(
                            div()
                                .relative()
                                .top(design(-1.))
                                .flex_shrink_0()
                                .text_size(design(11.5))
                                .font_weight(FontWeight(650.))
                                .text_color(rgba((p.text << 8) | 112))
                                .child(header.to_uppercase()),
                        )
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight(if skipped { 400. } else { 540. }))
                                .text_color(if skipped {
                                    rgba((p.text << 8) | 107)
                                } else {
                                    rgba((p.text << 8) | 255)
                                })
                                .child(answer),
                        ),
                );
            }
        }
        row.into_any_element()
    }
}
pub(super) struct AskTooltip(pub(super) String);
impl Render for AskTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(design(420.))
            .px(design(12.))
            .py(design(8.))
            .rounded(design(8.))
            .bg(rgb(0x20242c))
            .text_color(rgb(0xffffff))
            .text_size(design(13.))
            .child(self.0.clone())
    }
}
fn reveal<E: IntoElement + Styled + 'static>(
    element: E,
    id: uuid::Uuid,
    motion: u64,
    row: usize,
    reduced: bool,
) -> AnyElement {
    if reduced {
        return element.into_any_element();
    }
    let delay = 110 + row * 45;
    let duration = delay + 300;
    element
        .with_animation(
            SharedString::from(format!("ask-reveal-{id}-{motion}-{row}")),
            Animation::new(Duration::from_millis(duration as u64)),
            move |element, t| {
                let x = ((t * duration as f32 - delay as f32) / 300.).clamp(0., 1.);
                // Source ROWS cubic-bezier(.22,1,.36,1), solved without a new dependency.
                let point = |t: f32, a: f32, b: f32| {
                    3. * (1. - t).powi(2) * t * a + 3. * (1. - t) * t * t * b + t.powi(3)
                };
                let (mut low, mut high) = (0., 1.);
                for _ in 0..18 {
                    let mid = (low + high) / 2.;
                    if point(mid, 0.22, 0.36) < x {
                        low = mid
                    } else {
                        high = mid
                    }
                }
                let eased = point((low + high) / 2., 1., 1.);
                element
                    .relative()
                    .top(design(7. * (1. - eased)))
                    .opacity(eased)
            },
        )
        .into_any_element()
}

#[cfg(test)]
mod ownership_tests {
    use super::*;
    fn request(owner: Arc<AtomicBool>) -> (Pending, mpsc::Receiver<QuestionReply>) {
        let (reply, rx) = mpsc::channel();
        (
            Pending {
                id: uuid::Uuid::new_v4(),
                chat: Some("same-chat".into()),
                owner,
                questions: vec![],
                answers: vec![],
                index: 0,
                busy: false,
                motion: 0,
                reply,
            },
            rx,
        )
    }
    #[::core::prelude::v1::test]
    fn stale_poller_cannot_take_or_interrupt_a_new_request() {
        let old = Arc::new(AtomicBool::new(true));
        let current = Arc::new(AtomicBool::new(false));
        let (new, reply) = request(current.clone());
        let id = new.id;
        let mut pending = Some(new);
        assert!(take_owned(&mut pending, &old).is_none());
        assert_eq!(pending.as_ref().unwrap().id, id);
        assert!(matches!(reply.try_recv(), Err(mpsc::TryRecvError::Empty)));
        let taken = take_owned(&mut pending, &current).unwrap();
        taken
            .reply
            .send(QuestionReply::Interrupted("owned stop".into()))
            .unwrap();
        assert!(
            matches!(reply.recv().unwrap(), QuestionReply::Interrupted(reason) if reason == "owned stop")
        );
    }
    #[::core::prelude::v1::test]
    fn parked_question_shape_validation_matches_accept_rules() {
        let choice = |label: &str| scoria::ask_user::Choice {
            label: label.into(),
            description: String::new(),
            recommended: false,
        };
        let question = |options: usize| Question {
            question: "Which one?".into(),
            header: "Choice".into(),
            options: (0..options).map(|n| choice(&n.to_string())).collect(),
            multi: false,
        };
        assert!(!valid_questions(&[]));
        assert!(!valid_questions(&[question(1)]));
        assert!(valid_questions(&[question(2)]));
        assert!(valid_questions(&[question(4)]));
        assert!(!valid_questions(&[question(5)]));
        assert!(!valid_questions(&vec![question(2); 5]));
    }
    #[::core::prelude::v1::test]
    fn current_request_replaces_stale_card_before_render_but_invalid_request_does_not() {
        let old = Arc::new(AtomicBool::new(true));
        let current = Arc::new(AtomicBool::new(false));
        let (stale, old_reply) = request(old.clone());
        let mut pending = Some(stale);
        // A stale incoming callback must leave the existing slot untouched.
        assert_eq!(
            admission(false, pending.is_some(), false),
            Admission::Reject
        );
        assert!(pending.as_ref().unwrap().owned_by(&old));
        assert_eq!(
            admission(true, pending.is_some(), false),
            Admission::ReplaceStale
        );
        let removed = pending.take().unwrap();
        removed
            .reply
            .send(QuestionReply::Interrupted("cancelled".into()))
            .unwrap();
        assert!(matches!(
            old_reply.recv().unwrap(),
            QuestionReply::Interrupted(_)
        ));
        let (new, new_reply) = request(current.clone());
        pending = Some(new);
        assert_eq!(admission(true, pending.is_some(), true), Admission::Reject);
        assert!(take_owned(&mut pending, &old).is_none());
        assert!(pending.as_ref().unwrap().owned_by(&current));
        assert!(matches!(
            new_reply.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));
        assert_eq!(admission(true, false, false), Admission::Admit);
    }
}
