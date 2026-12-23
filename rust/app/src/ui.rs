use crate::{
    input::{InputEvent, TextInput},
    preferences::Preferences,
    size_ui::{self, design},
    theme::Palette,
};
use gpui::{prelude::*, *};
use scoria::{
    model::{Conversation, Library},
    providers::{self, ProviderConfig},
    store::Store,
};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};
mod about_panel;
#[path = "ui/antigravity_card.rs"]
mod antigravity_panel;
mod appearance_panel;
mod ask_panel;
mod attachment_panel;
mod auth_panel;
mod awake_panel;
mod backdrop_panel;
mod basalt_panel;
mod browser_panel;
mod calendar_panel;
mod chat_list;
mod context_panel;
#[path = "ui/copilot_card.rs"]
mod copilot_panel;
mod economy_panel;
mod effort_panel;
mod header_chrome;
mod helper_panel;
mod mcp_panel;
mod message_actions;
mod message_edit;
mod message_fork;
mod model_picker;
mod note_render;
mod notes_panel;
mod notify_panel;
mod opencode_panel;
mod permission_panel;
pub(crate) mod photo_panel;
mod plan_panel;
mod protection_panel;
mod provider_cards;
pub(crate) mod quick_panel;
mod routine_panel;
mod rule_compaction;
mod rules_panel;
mod rules_view;
mod settings_scroll;
mod size_panel;
mod skills_panel;
mod split_panel;
mod theme_panel;
mod usage_panel;
mod web_panel;
mod workspace_panel;

actions!(
    scoria,
    [
        NewChat,
        Settings,
        Search,
        Dismiss,
        Quit,
        FocusNext,
        FocusPrevious,
        SizeLarger,
        SizeSmaller,
        SizeAuto
    ]
);

const TABS: [&str; 10] = [
    "general",
    "composer",
    "notifications",
    "memory",
    "rules",
    "providers",
    "mcp",
    "usage",
    "appearance",
    "about",
];
const PROVIDERS: [(&str, &str, &str); 12] = [
    (
        "chatgpt",
        "ChatGPT",
        "https://chatgpt.com/backend-api/codex",
    ),
    ("openai", "OpenAI", "https://api.openai.com/v1"),
    ("anthropic", "Anthropic", "https://api.anthropic.com/v1"),
    ("deepseek", "DeepSeek", "https://api.deepseek.com/v1"),
    ("openrouter", "OpenRouter", "https://openrouter.ai/api/v1"),
    ("opencode-go", "OpenCode Go", "https://opencode.ai"),
    ("opencode", "OpenCode", "https://opencode.ai"),
    ("copilot", "GitHub Copilot", ""),
    ("antigravity", "Antigravity", ""),
    ("basalt", "Basalt", "http://127.0.0.1:8080/v1"),
    ("local", "Local server", "http://127.0.0.1:11434/v1"),
    ("custom", "Custom server", "http://127.0.0.1:8000/v1"),
];

#[derive(Clone)]
pub enum Command {
    Rules(rules_panel::RulesCommand),
    About(about_panel::AboutCommand),
    Workspace(scoria::workspace_mode::Mode),
    UsageStep(i32),
    UsageRefresh,
    Message(message_actions::MessageAction),
    Sidebar(chat_list::SidebarCommand),
    New(bool),
    Open(String),
    ToggleSidebar,
    Settings(String),
    Close,
    Search,
    Page(String),
    Provider(String),
    Theme(String),
    Width(String),
    Compact(f64),
    Toggle(String),
    Send,
    Model,
    Effort,
    SelectEffort(String),
    Speed,
    Mode,
    SetMode(String),
    SelectModel(String),
    AcceptModelSwitch,
    ProviderPreset(String),
    Archive,
    Trash,
    Pin,
    Restore,
    ToggleFold(String, usize),
    QueueSendNow(String),
    QueueRemove(String),
    #[allow(dead_code)]
    OpenWhatsNew,
    CloseWhatsNew,
    ToggleUsagePeek,
    InstallUpdate,
    PostStats,
    RemoveStats(usize),
    TourNext,
    TourClose,
    MultiTogglePicker,
    MultiAddModel(String),
    MultiRemoveSlot(String),
    MultiRun,
    MultiPick(usize),
    MultiFuse,
    MultiDismiss,
    ToggleMiniChat,
    SendMiniChat,
    ClearMiniChat,
    View(String),
    Remember,
    AddRule,
    RemoveMemory(String),
    EditMemory(String),
    CommitMemoryEdit,
    ClearMemory,
    ConfirmClearMemory(bool),
    OpenNoteFromPill(String),
    OpenMemoryFromPill,
    OpenRoutineFromPill(String),
    OpenCalendarFromPill(String, String),
    SaveProvider,
    DiscoverModels,
    Copy(String),
    Starter(String),
    DeleteAll(bool),
    Notes,
    Calendar(calendar_panel::CalendarCommand),
    Mcp(mcp_panel::McpCommand),
    Basalt(basalt_panel::BasaltCommand),
    ChooseFolder,
    Approval(uuid::Uuid, bool),
    ApprovalAlways(uuid::Uuid),
    ApprovalDetails(uuid::Uuid),
    ResetPermissions,
    Unlock,
    Relock,
    Menu,
    Look(String, String),
    Split,
    Attach,
    RemoveAttachment(usize),
    Browser(browser_panel::BrowserCommand),
    LanguageMenu,
    Language(String),
    Skill(skills_panel::SkillCommand),
    Auth(auth_panel::AuthCommand),
    Copilot(copilot_panel::CopilotCommand),
    Antigravity(antigravity_panel::AntigravityCommand),
    HarnessSlash(String),
    Note(notes_panel::NoteCommand),
    Routine(routine_panel::RoutineCommand),
    Economy,
    EconomySize(u64, u8),
    CompactNow,
    PasswordMenu,
    SetPassword,
    RemovePassword,
    ContextFiles,
    RemoveContextFile(String),
    BackdropFiles,
    BackdropPick(String),
    BackdropRemove(String),
    NotificationListen,
    Quick(quick_panel::QuickCommand),
}

/// A running turn whose chat is not on screen (switched workspace or chat).
/// The turn's poller keeps applying events to this state and saving its chat.
pub(super) struct ParkedTurn {
    chat: String,
    temporary: bool,
    conversation: Conversation,
    cancel: Arc<AtomicBool>,
    pending_approval: Option<permission_panel::PendingApproval>,
    pending_question: Option<ask_panel::ParkedQuestion>,
    status: String,
    turn_queue: scoria::turn_queue::TurnQueue,
}

enum StreamEvent {
    Question(
        Vec<scoria::ask_user::Question>,
        mpsc::Sender<scoria::agent::QuestionReply>,
    ),
    Rule(String, Value),
    ModelsStale(String),
    Delta(String),
    Harness(Value),
    Finished(std::result::Result<Value, String>),
    Checkpoint(Vec<Value>),
    Compact(
        Box<rule_compaction::Compacted>,
        mpsc::Sender<Result<Vec<Value>, String>>,
    ),
    Approval(
        String,
        Value,
        PathBuf,
        Option<Value>,
        Box<Value>,
        mpsc::Sender<bool>,
    ),
}

fn append_note_pill(messages: &mut Vec<Value>, role: &str, edited: bool, note: &Value) {
    let mut entry = json!({
        "role": role,
        "note": note["id"].as_str().unwrap_or_default(),
        "text": scoria::agent::plain_tools::pill_text(note["text"].as_str().unwrap_or_default())
    });
    if edited {
        entry["edited"] = json!(true);
    }
    messages.push(entry);
}

/// Apply the plain-tool note and memory events of one turn to its transcript.
/// Returns true when the notepad changed, so the UI reloads notes and count.
fn apply_plain_events(
    messages: &mut Vec<Value>,
    sink: &Arc<Mutex<Vec<scoria::agent::PlainNoteEvent>>>,
) -> bool {
    let events = sink
        .lock()
        .map(|mut events| std::mem::take(&mut *events))
        .unwrap_or_default();
    let mut note_changed = false;
    let mut memory_entry: Option<usize> = None;
    for event in events {
        match event {
            scoria::agent::PlainNoteEvent::Added(note) => {
                append_note_pill(messages, "noted", false, &note);
                note_changed = true;
            }
            scoria::agent::PlainNoteEvent::Edited(note) => {
                append_note_pill(messages, "noted", true, &note);
                note_changed = true;
            }
            scoria::agent::PlainNoteEvent::Reminded(note) => {
                append_note_pill(messages, "reminder", false, &note);
                note_changed = true;
            }
            scoria::agent::PlainNoteEvent::Ticked(_) => note_changed = true,
            scoria::agent::PlainNoteEvent::Memory { kind, text } => {
                let sign = match kind {
                    "save" => "+",
                    "forget" => "−",
                    _ => "→",
                };
                let line = format!("{sign} {text}");
                if let Some(index) = memory_entry {
                    if let Some(entry) = messages.get_mut(index) {
                        let current = entry["text"].as_str().unwrap_or_default().to_owned();
                        entry["text"] = json!(format!("{current}\n{line}"));
                    }
                } else {
                    memory_entry = Some(messages.len());
                    messages.push(json!({"role":"memory","text":line}));
                }
            }
            scoria::agent::PlainNoteEvent::Routine {
                kind,
                id,
                text,
                say,
            } => {
                messages.push(json!({
                    "role": "routine",
                    "kind": kind,
                    "routine": id,
                    "text": text,
                    "say": say
                }));
            }
            scoria::agent::PlainNoteEvent::Calendar {
                kind,
                item,
                key,
                title,
                when,
                remind,
            } => {
                messages.push(json!({
                    "role": "calendar",
                    "kind": kind,
                    "item": item,
                    "key": key,
                    "title": title,
                    "when": when,
                    "remind": remind
                }));
            }
        }
    }
    note_changed
}

pub struct Scoria {
    plan_ui: plan_panel::PlanUi,
    ask: ask_panel::AskUi,
    rules_ui: rules_panel::RulesUi,
    settings_scroll: Entity<settings_scroll::SettingsScroll>,
    pending_rule_notes: BTreeMap<String, Arc<Mutex<Vec<String>>>>,
    rule_notes: BTreeMap<(String, usize), Vec<String>>,
    size_state: size_ui::WindowSize,
    size_controls: size_panel::Controls,
    sidebar_docked: bool,
    store: Store,
    profile: PathBuf,
    library: Library,
    prefs: Preferences,
    preferences_baseline: Value,
    dictionaries: BTreeMap<String, String>,
    providers: BTreeMap<String, ProviderConfig>,
    shared_providers: Arc<Mutex<BTreeMap<String, ProviderConfig>>>,
    shared_models: Arc<Mutex<Vec<Value>>>,
    active: Option<String>,
    conversation: Conversation,
    composer: Entity<TextInput>,
    inputs: BTreeMap<String, Entity<TextInput>>,
    switch_focus: BTreeMap<String, FocusHandle>,
    subscriptions: Vec<Subscription>,
    settings: Option<String>,
    provider_page: Option<String>,
    overlay: Option<String>,
    view: String,
    sidebar: bool,
    temporary: bool,
    busy: bool,
    cancel: Arc<AtomicBool>,
    status: String,
    models: Vec<Value>,
    system_dark: bool,
    focus: FocusHandle,
    confirm_delete: bool,
    read_only: bool,
    calendar: calendar_panel::CalendarUi,
    mcp: mcp_panel::McpUi,
    basalt: basalt_panel::BasaltUi,
    about: about_panel::AboutUi,
    theme_ui: theme_panel::ThemeUi,
    chrome: header_chrome::ChromeUi,
    look_ui: appearance_panel::LookUi,
    pending_approval: Option<permission_panel::PendingApproval>,
    unlocked: BTreeMap<String, (scoria::crypto::SecretKey, String)>,
    password_target: Option<String>,
    unlocking: bool,
    notes: notes_panel::NotesUi,
    note_done: BTreeMap<String, bool>,
    memory_clear_confirm: bool,
    memory_edit: Option<String>,
    pane_model: String,
    pane_provider: String,
    pane_effort: String,
    pane_mode: String,
    permission_mode: scoria::permissions::ModeHandle,
    permission_owner: Option<String>,
    permission_grants: Option<scoria::permissions::store::Grants>,
    approval_details: bool,
    approval_error: Option<String>,
    pane_speed: String,
    split: Option<Entity<Scoria>>,
    split_open: bool,
    split_pairs: Vec<scoria::workspace_mode::SplitPair>,
    restoring_pair: bool,
    split_ratio: f32,
    split_dragging: bool,
    is_pane: bool,
    parent: Option<WeakEntity<Scoria>>,
    last_revision: u64,
    attachments: Vec<scoria::attachments::Attachment>,
    attachments_loading: bool,
    draft_epoch: u64,
    browser: browser_panel::BrowserUi,
    desk: scoria::desk::Desk,
    skills: skills_panel::SkillsUi,
    auth: auth_panel::AuthUi,
    copilot: copilot_panel::CopilotUi,
    opencode: opencode_panel::OpenCodeUi,
    model_picker: model_picker::ModelUi,
    provider_cards: provider_cards::ProviderCards,
    antigravity: antigravity_panel::AntigravityUi,
    routines: routine_panel::RoutineUi,
    routine_worker: bool,
    pending_routine_entry: Option<Value>,
    protection_changing: Arc<AtomicBool>,
    password_remove_confirm: bool,
    password_step: u8,
    password_first: Option<zeroize::Zeroizing<String>>,
    user_context: context_panel::ContextUi,
    backdrops: backdrop_panel::BackdropUi,
    awake: awake_panel::AwakeUi,
    web: web_panel::WebUi,
    notifications: notify_panel::NotifyUi,
    quick: quick_panel::QuickUi,
    photo: photo_panel::PhotoUi,
    usage: usage_panel::UsageUi,
    workspace_mode: workspace_panel::WorkspaceUi,
    sidebar_state: chat_list::SidebarUi,
    message_edits: BTreeMap<(String, usize), message_edit::Editing>,
    forking: bool,
    pending_fork: Option<(String, Value)>,
    helpers: helper_panel::HelperUi,
    parked: BTreeMap<String, ParkedTurn>,
    background_status: BTreeMap<String, String>,
    split_memory: BTreeMap<String, scoria::workspace_mode::SplitMemory>,
    pill_motion: RefCell<notes_panel::PillMotionState>,
    thread_handle: ScrollHandle,
    thread_scroll: Cell<scoria::thread_scroll::ThreadScrollState>,
    scroll_memory: Arc<Mutex<scoria::thread_scroll::ScrollMemoryStore>>,
    turn_queue: scoria::turn_queue::TurnQueue,
    folded_messages: scoria::transcript_ux::FoldState,
    multi_selection: scoria::multi_chat::MultiSelection,
    multi_picker_open: bool,
    multi_busy: bool,
    multi_results: Option<scoria::multi_chat::MultiEntry>,
    mode_dock_open: bool,
    mini_chat_open: bool,
    mini_chat_busy: bool,
    mini_chat_input: Entity<TextInput>,
    mini_chat_state: scoria::multi_chat::MiniChatState,
    whats_new_open: bool,
    usage_peek_open: bool,
    welcome_tour: scoria::onboarding::WelcomeTour,
}

impl Scoria {
    /// A real routine keeps the root owner alive when its X11 window is hidden in the tray.
    /// Quick chat will join this policy when its independent window/turn ownership is integrated.
    pub fn desktop_tray_policy(&self) -> (bool, String) {
        let live = self
            .routines
            .service
            .as_ref()
            .is_some_and(|service| service.alive().unwrap_or(false));
        let running = self.routines.busy.lock().is_ok_and(|busy| !busy.is_empty());
        (live || running, self.prefs.language.clone())
    }
}

impl Scoria {
    pub(crate) fn focus_main(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            window.focus(&self.focus, cx);
        } else if self.ask.active() {
            window.focus(&self.ask.input.focus_handle(cx), cx);
        } else {
            window.focus(&self.composer.read(cx).focus_handle(cx), cx);
        }
    }
    pub fn new(
        profile: PathBuf,
        screen: Option<String>,
        theme: Option<String>,
        fixture: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let store = Store::new(profile.join("store"));
        let mut status = String::new();
        let mut read_only = false;
        let library = Library::load(&store).unwrap_or_else(|e| {
            status = e.to_string();
            read_only = true;
            Library::default()
        });
        let mut prefs: Preferences = match store.read("native-preferences") {
            Ok(Some(v)) => serde_json::from_value(v).unwrap_or_else(|e| {
                status = e.to_string();
                read_only = true;
                Preferences::default()
            }),
            Ok(None) => Preferences::default(),
            Err(e) => {
                status = e.to_string();
                read_only = true;
                Preferences::default()
            }
        };
        match scoria::memory::migrate_legacy(&store, prefs.memory, &prefs.memories) {
            Ok(migrated) => {
                let store_exists = store.read(scoria::memory::KEY).ok().flatten().is_some();
                if !read_only
                    && (migrated || store_exists)
                    && let Err(error) = prefs.clear_legacy_memory(&store)
                {
                    status = format!("Could not migrate memory: {error}");
                }
            }
            Err(error) => status = format!("Could not migrate memory: {error}"),
        }
        let user_context =
            context_panel::ContextUi::load(store.clone(), &prefs.instructions, !read_only)
                .unwrap_or_else(|error| {
                    status = error.to_string();
                    read_only = true;
                    context_panel::ContextUi::fallback(store.clone(), prefs.instructions.clone())
                });
        prefs.instructions = user_context.instructions.clone();
        let backdrops = backdrop_panel::BackdropUi::new(store.clone(), profile.clone(), cx);
        let awake = awake_panel::AwakeUi::new(profile.clone());
        let web = web_panel::WebUi::new(profile.clone(), store.clone());
        let notifications = notify_panel::NotifyUi::new(
            profile.clone(),
            scoria::notifications::Config {
                on: prefs.notifications,
                sound: prefs.sound,
            },
            cx.entity().downgrade(),
        );
        if let Ok(config) = notifications.service.config() {
            prefs.notifications = config.on;
            prefs.sound = config.sound;
        }
        let split_pairs = prefs
            .extra
            .get("nativeSplitPairs")
            .cloned()
            .and_then(|value| {
                serde_json::from_value::<Vec<scoria::workspace_mode::SplitPair>>(value).ok()
            })
            .map(scoria::workspace_mode::clean_pairs)
            .unwrap_or_default();
        if prefs.extra.contains_key("nativeSplitPairs") {
            prefs
                .extra
                .insert("nativeSplitPairs".into(), json!(split_pairs));
        }
        let preferences_baseline = serde_json::to_value(&prefs).unwrap_or_else(|_| json!({}));
        if let Some(theme) = theme {
            prefs.theme = theme;
        }
        let mut configs = BTreeMap::new();
        for (id, name, address) in PROVIDERS {
            let mut config = ProviderConfig {
                id: id.into(),
                name: name.into(),
                base_url: address.into(),
                api_key: String::new(),
                model: String::new(),
                kind: if id == "anthropic" {
                    "anthropic"
                } else {
                    "openai"
                }
                .into(),
            };
            if let Ok(Some(value)) = store.read(&format!("providers/{id}"))
                && let Ok(saved) = serde_json::from_value(value)
            {
                config = saved;
            }
            if id == "copilot" && config.base_url == "https://api.githubcopilot.com" {
                config.base_url.clear();
            }
            configs.insert(id.into(), config);
        }
        let mut models: Vec<Value> = match store.read("native-models") {
            Ok(Some(value)) => serde_json::from_value(value).unwrap_or_else(|error| {
                status = format!("Model cache could not be read: {error}");
                Vec::new()
            }),
            Ok(None) => Vec::new(),
            Err(error) => {
                status = format!("Model cache could not be read: {error}");
                Vec::new()
            }
        };
        // Earlier native builds let a user save a manual API name without a
        // catalogue record. Preserve those explicit unknown-window choices.
        let saved_hand = store
            .read("native-provider-hand")
            .ok()
            .flatten()
            .unwrap_or(json!({}));
        for config in configs
            .values()
            .filter(|config| !config.model.is_empty() && saved_hand.get(&config.id).is_none())
        {
            let explicit = prefs.model == config.model
                || library.chats.iter().any(|chat| {
                    chat.extra.get("nativeProvider") == Some(&json!(config.id))
                        && chat.extra.get("model") == Some(&json!(config.model))
                });
            if !models.iter().any(|model| model["provider"] == config.id)
                && (!profile.join("store/native-models.json").is_file() || explicit)
            {
                for api in config
                    .model
                    .split(',')
                    .map(str::trim)
                    .filter(|api| !api.is_empty())
                {
                    models.push(json!({"id":format!("{}:{api}",config.id),"provider":config.id,"api":api,"name":api,"context":0,"vision":true,"tools":true,"nativeLegacyManual":true}));
                }
            }
        }
        let shared_providers = Arc::new(Mutex::new(configs.clone()));
        let shared_models = Arc::new(Mutex::new(models.clone()));
        let composer = cx.new(|cx| TextInput::new("Ask anything", true, cx));
        let calendar = calendar_panel::CalendarUi::load(&store).unwrap_or_else(|e| {
            status = e.to_string();
            read_only = true;
            calendar_panel::CalendarUi::default()
        });
        let mcp = mcp_panel::McpUi::load(&store).unwrap_or_else(|e| {
            status = e.to_string();
            read_only = true;
            mcp_panel::McpUi::default()
        });
        let basalt = basalt_panel::BasaltUi::load(&store).unwrap_or_else(|e| {
            status = e.to_string();
            read_only = true;
            basalt_panel::BasaltUi::default()
        });
        let pane_model = prefs.model.clone();
        let pane_provider = prefs.provider.clone();
        let pane_effort = prefs.effort.clone();
        let pane_mode = prefs.mode.clone();
        let permission_mode =
            scoria::permissions::ModeHandle::new(scoria::permissions::Mode::saved(&pane_mode));
        let approval_details = store
            .read("native-approval-details")
            .ok()
            .flatten()
            .is_some_and(|v| v == true);
        let pane_speed = prefs
            .extra
            .get("speed")
            .and_then(Value::as_str)
            .unwrap_or("standard")
            .to_owned();
        let dictionaries = match scoria::localization::Localizer::new(&prefs.language) {
            Ok(locale) => locale.merged_dictionary(),
            Err(error) => {
                status = error.to_string();
                read_only = true;
                BTreeMap::new()
            }
        };
        let skills = skills_panel::SkillsUi::new(&profile, fixture);
        let routines = routine_panel::RoutineUi::new(store.clone());
        let auth = auth_panel::AuthUi::new(&profile);
        let workspace_mode = workspace_panel::WorkspaceUi::new(&prefs);
        let workspace_view = workspace_mode.state.mode.view();
        let model_picker = model_picker::ModelUi::new(&profile, fixture, screen.is_some());
        let sidebar_state = chat_list::SidebarUi::new(&prefs);
        let helper_tell = dictionaries
            .get("helpers.tell")
            .cloned()
            .unwrap_or_else(|| "Tell this helper…".into());
        let mut this = Self {
            plan_ui: plan_panel::PlanUi::new(cx),
            ask: ask_panel::AskUi::new(cx),
            store,
            profile,
            library,
            prefs,
            preferences_baseline,
            dictionaries,
            providers: configs,
            shared_providers,
            shared_models,
            active: None,
            conversation: Conversation::default(),
            composer: composer.clone(),
            inputs: BTreeMap::new(),
            switch_focus: [
                "settings-dialog",
                "settings-tab",
                "settings-close",
                "predictions",
                "notifications",
                "sound",
                "memory",
                "transparency",
                "awake",
                "awake-lid",
                "web",
            ]
            .into_iter()
            .map(|key| {
                (
                    key.to_owned(),
                    cx.focus_handle().tab_stop(true).tab_index(0),
                )
            })
            .collect(),
            subscriptions: Vec::new(),
            rule_notes: BTreeMap::new(),
            rules_ui: rules_panel::RulesUi::default(),
            settings_scroll: cx.new(|cx| settings_scroll::SettingsScroll::new(window, cx)),
            pending_rule_notes: BTreeMap::new(),
            settings: screen
                .as_ref()
                .and_then(|s| s.strip_prefix("settings-"))
                .map(str::to_owned)
                .or_else(|| {
                    screen
                        .as_deref()
                        .filter(|s| s.starts_with("provider-"))
                        .map(|_| "providers".into())
                }),
            provider_page: screen
                .as_deref()
                .and_then(|s| s.strip_prefix("provider-"))
                .map(str::to_owned),
            overlay: None,
            view: if screen.as_deref() == Some("calendar") {
                "calendar"
            } else {
                workspace_view
            }
            .into(),
            sidebar: true,
            temporary: false,
            busy: false,
            cancel: Arc::new(AtomicBool::new(false)),
            status,
            models,
            system_dark: matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
            focus: cx.focus_handle(),
            confirm_delete: false,
            read_only,
            calendar,
            mcp,
            basalt,
            about: about_panel::AboutUi::new(cx),
            theme_ui: theme_panel::ThemeUi::new(cx),
            chrome: header_chrome::ChromeUi::default(),
            look_ui: appearance_panel::LookUi::new(cx),
            pending_approval: None,
            unlocked: BTreeMap::new(),
            password_target: None,
            unlocking: false,
            notes: notes_panel::NotesUi::default(),
            note_done: BTreeMap::new(),
            memory_clear_confirm: false,
            memory_edit: None,
            pane_model,
            pane_provider,
            pane_effort,
            pane_mode,
            permission_mode,
            permission_owner: None,
            permission_grants: None,
            approval_details,
            approval_error: None,
            pane_speed,
            split: None,
            size_state: Default::default(),
            size_controls: size_panel::Controls::new(cx),
            sidebar_docked: true,
            split_open: false,
            split_pairs,
            restoring_pair: false,
            split_ratio: 0.5,
            split_dragging: false,
            is_pane: false,
            parent: None,
            last_revision: 0,
            attachments: Vec::new(),
            attachments_loading: false,
            draft_epoch: 0,
            browser: browser_panel::BrowserUi::new(cx),
            desk: scoria::desk::Desk::new(scoria::permissions::Platform::native()),
            skills,
            auth,
            copilot: copilot_panel::CopilotUi::default(),
            opencode: opencode_panel::OpenCodeUi::new(cx),
            model_picker,
            provider_cards: provider_cards::ProviderCards::new(cx),
            antigravity: antigravity_panel::AntigravityUi::default(),
            routines,
            routine_worker: false,
            pending_routine_entry: None,
            protection_changing: Arc::new(AtomicBool::new(false)),
            password_remove_confirm: false,
            password_step: 1,
            password_first: None,
            user_context,
            backdrops,
            awake,
            web,
            notifications,
            quick: quick_panel::QuickUi::new(cx),
            photo: photo_panel::PhotoUi::default(),
            usage: usage_panel::UsageUi::new(fixture),
            workspace_mode,
            sidebar_state,
            message_edits: BTreeMap::new(),
            forking: false,
            pending_fork: None,
            helpers: helper_panel::HelperUi::new(cx, helper_tell),
            parked: BTreeMap::new(),
            background_status: BTreeMap::new(),
            split_memory: BTreeMap::new(),
            pill_motion: RefCell::new(notes_panel::PillMotionState::default()),
            thread_handle: ScrollHandle::new(),
            thread_scroll: Cell::new(scoria::thread_scroll::ThreadScrollState::default()),
            scroll_memory: Arc::new(Mutex::new(scoria::thread_scroll::ScrollMemoryStore::new())),
            turn_queue: scoria::turn_queue::TurnQueue::new(),
            folded_messages: scoria::transcript_ux::FoldState::default(),
            multi_selection: scoria::multi_chat::MultiSelection::default(),
            multi_picker_open: false,
            multi_busy: false,
            multi_results: None,
            mode_dock_open: false,
            mini_chat_open: false,
            mini_chat_busy: false,
            mini_chat_input: cx.new(|cx| TextInput::new("Ask a quick side question…", false, cx)),
            mini_chat_state: scoria::multi_chat::MiniChatState::default(),
            whats_new_open: false,
            usage_peek_open: false,
            welcome_tour: scoria::onboarding::WelcomeTour {
                completed: true,
                ..Default::default()
            },
        };
        this.restore_manual_models();
        let scroll_page = this.settings.as_deref().unwrap_or("general").to_owned();
        this.settings_scroll
            .update(cx, |scroll, _| scroll.select(&scroll_page));
        this.init_ask(window, cx);
        let helper_tell_input = this.helpers.tell.clone();
        this.subscriptions.push(cx.subscribe_in(
            &helper_tell_input,
            window,
            |this, _, event, window, cx| {
                if matches!(event, InputEvent::Submit) {
                    this.helper_submit(window, cx);
                }
            },
        ));
        this.subscriptions
            .push(cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.cancel_rules_drag(cx);
                    this.release_chrome(window, cx);
                }
            }));
        this.subscriptions
            .push(cx.observe_window_visibility(window, |this, _, window, cx| {
                if !window.is_visible() {
                    this.cancel_rules_drag(cx);
                    this.release_chrome(window, cx);
                }
            }));
        this.subscriptions
            .push(cx.observe_window_bounds(window, |this, _, cx| {
                this.cancel_rules_drag(cx);
            }));
        if this.settings.as_deref() == Some("rules") {
            this.open_rules(window, cx);
        }
        this.subscriptions
            .push(cx.subscribe(&composer, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.schedule_workspace_draft(cx);
                    cx.notify();
                }
            }));
        cx.on_app_quit(move |this, cx| {
            this.cancel.store(true, Ordering::Release);
            for turn in this.parked.values() {
                turn.cancel.store(true, Ordering::Release);
            }
            if let Some(runtime) = &this.helpers.runtime {
                runtime.close();
            }
            this.cancel_ask(scoria::ask_user::error("cancelled").unwrap(), cx);
            if let Err(error) = this.save_workspace_draft(cx) {
                eprintln!("Could not save the composer draft at exit: {error}");
            }
            cx.background_executor().spawn(async {})
        })
        .detach();
        // Submit requires a window to clear/focus the native input.
        this.subscriptions.push(cx.subscribe_in(
            &composer,
            window,
            |this, _, event, window, cx| {
                if matches!(event, InputEvent::Submit) {
                    this.send(window, cx);
                }
            },
        ));
        this.make_input(
            "instructions",
            &this.prefs.instructions.clone(),
            true,
            window,
            cx,
        );
        this.make_input("memory", "", false, window, cx);
        this.make_input("memory-edit", "", false, window, cx);
        this.make_input("rule", "", false, window, cx);
        this.make_input("search", "", false, window, cx);
        this.make_input("notes", "", true, window, cx);
        this.make_input("quick-shortcut", "", false, window, cx);
        this.make_input("base_url", "", false, window, cx);
        this.make_input("api_key", "", false, window, cx);
        this.make_input("antigravity_key", "", false, window, cx);
        this.make_input("password", "", false, window, cx);
        this.make_input("confirm-password", "", false, window, cx);
        this.make_input("provider_model", "", false, window, cx);
        this.make_input("provider_context", "", false, window, cx);
        let context_focus = this.inputs["provider_context"].read(cx).focus_handle(cx);
        this.subscriptions
            .push(cx.on_blur(&context_focus, window, |this, _, cx| {
                this.provider_context_blur(cx)
            }));
        this.make_input("browser-url", "", false, window, cx);
        this.make_input("skill-search", "", false, window, cx);
        this.make_input("skill-url", "", false, window, cx);
        this.make_input("skill-name", "", false, window, cx);
        for key in [
            "event-title",
            "event-date",
            "event-time",
            "event-duration",
            "event-place",
            "event-zone",
            "event-repeat",
        ] {
            this.make_input(key, "", false, window, cx);
        }
        for key in ["event-note", "calendar-ics", "mcp-json", "mcp-arguments"] {
            this.make_input(key, "", true, window, cx);
        }
        for key in ["basalt-dir", "basalt-config", "basalt-reserve"] {
            this.make_input(key, "", false, window, cx);
        }
        if let Some(id) = &this.provider_page
            && let Some(config) = this.providers.get(id)
        {
            for (key, value) in [
                ("base_url", config.base_url.clone()),
                (
                    "provider_model",
                    this.manual_models(id)
                        .unwrap_or_else(|| config.model.clone()),
                ),
                ("provider_context", this.manual_context(id)),
            ] {
                this.inputs[key].update(cx, |i, cx| i.set_external_text(value, cx));
            }
        }
        if fixture {
            let id = this
                .library
                .create("Planning a native workspace", false, "");
            this.active = Some(id);
            let text = "## A focused workspace\n\nKeep your conversations, notes, and tools close at hand.\n\n- Review the project\n- Choose the next task\n- Check the result\n\n~~~rust\nfn main() { println!(\"Hello, Scoria!\"); }\n~~~";
            this.conversation.messages = vec![
                json!({"role":"user","text":"Help me plan a native workspace.","content":"Help me plan a native workspace."}),
                json!({"role":"assistant","text":text,"content":text}),
            ];
            this.prefs.provider = "fixture".into();
            this.prefs.model = "visual-model".into();
            this.pane_model = "visual-model".into();
            this.pane_provider = "fixture".into();
            this.providers.insert(
                "fixture".into(),
                ProviderConfig {
                    id: "fixture".into(),
                    name: "Visual fixture".into(),
                    model: "visual-model".into(),
                    ..ProviderConfig::default()
                },
            );
            this.models = vec![
                json!({"id":"visual-model","api":"visual-model","provider":"fixture","name":"Visual model","context":128000,"efforts":["low","medium","high"],"defaultEffort":"high","tools":true,"vision":true}),
            ];
        }
        if let Ok(mut providers) = this.shared_providers.lock() {
            *providers = this.providers.clone();
        }
        if let Ok(mut models) = this.shared_models.lock() {
            *models = this.models.clone();
        }
        this.refresh_backdrops();
        this.start_store_refresh(cx);
        this.start_sidebar_updates(window, cx);
        this.start_routines(window, cx);
        this.start_notifications(window, cx);
        for key in [
            "routine-text",
            "routine-time",
            "routine-days",
            "routine-interval",
            "routine-date",
            "routine-from",
            "routine-to",
        ] {
            this.make_input(key, "", key == "routine-text", window, cx);
        }
        if screen.as_deref() == Some("routine") {
            this.overlay = Some("routines".into());
            this.routines.panel_mode = Some(routine_panel::RoutinePanelMode::New);
            this.routine_command(routine_panel::RoutineCommand::Create, window, cx);
        }
        if screen.as_deref() == Some("skills") {
            this.overlay = Some("skills".into());
            this.skill_command(skills_panel::SkillCommand::Refresh, window, cx);
        }
        if screen.as_deref() == Some("effort") {
            this.overlay = Some("effort".into());
        }
        if screen.as_deref() == Some("economy") {
            this.overlay = Some("economy".into());
        }
        if screen.as_deref() == Some("split") {
            this.toggle_split(window, cx);
            if fixture && let Some(pane) = &this.split {
                pane.update(cx,|pane,_|{
                    let id=pane.library.create("A second conversation",false,"");
                    pane.active=Some(id);
                    pane.conversation.messages=vec![json!({"role":"user","text":"Keep two conversations in view.","content":"Keep two conversations in view."}),json!({"role":"assistant","text":"Both conversations stay independent.","content":"Both conversations stay independent."})];
                    pane.persist();
                });
            }
        }
        if this.settings.as_deref() == Some("usage") {
            this.begin_usage(cx);
        }
        this.start_model_credentials(cx);
        if let Some(id) = this
            .provider_page
            .clone()
            .filter(|id| scoria::provider_card::managed(id))
        {
            this.open_provider_card(&id, cx);
        }
        this.start_about(cx);
        this.refresh_notes_count(cx);
        this.start_basalt_updates(window, cx);
        this.start_copilot_updates(cx);
        this.start_antigravity_updates(cx);
        if this.provider_page.as_deref() == Some("copilot") {
            this.open_copilot(cx);
        }
        if this.provider_page.as_deref() == Some("antigravity") {
            this.open_antigravity(cx);
        }
        if let Some(id) = this
            .provider_page
            .clone()
            .filter(|id| matches!(id.as_str(), "opencode" | "opencode-go"))
        {
            this.open_opencode(&id, cx);
        }
        this.start_helper_poll(cx);
        if let Some(id) = this.active.clone() {
            this.ensure_helper_chat(&id);
        }
        this.reset_pill_motion();
        this
    }

    fn make_input(
        &mut self,
        key: &str,
        value: &str,
        multiline: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let placeholders = match key {
            "instructions" => self.t("settings.instructions.placeholder"),
            "memory" => self.t("settings.memory.add"),
            "rule" => self.t("rules.addPlaceholder"),
            "search" => self.t("search.label"),
            "notes" => self.t("notes.placeholder"),
            "api_key" => self.t("settings.provider.key"),
            "base_url" => self.t("settings.provider.address"),
            "provider_model" => self.t("settings.provider.model"),
            "provider_context" => "131072".into(),
            "password" => self.t("lock.password"),
            "confirm-password" => self.t("lock.repeat"),
            "skill-search" => self.t("skills.search"),
            "skill-url" => "https://…/SKILL.md".into(),
            "skill-name" => self.t("skills.name"),
            _ => String::new(),
        };
        let entity = cx.new(|cx| TextInput::new(placeholders, multiline, cx));
        entity.update(cx, |input, cx| input.set_text(value.to_owned(), window, cx));
        if matches!(key, "api_key" | "password" | "confirm-password") {
            entity.update(cx, |input, cx| input.set_masked(true, cx));
        }
        if multiline {
            entity.update(cx, |input, cx| input.set_submit_on_enter(false, cx));
        }
        if key == "memory-edit" {
            let focus = entity.read(cx).focus_handle(cx);
            self.subscriptions
                .push(cx.on_blur(&focus, window, |this, _, cx| {
                    this.commit_memory_edit(cx);
                }));
        }
        if matches!(
            key,
            "memory"
                | "memory-edit"
                | "rule"
                | "password"
                | "confirm-password"
                | "browser-url"
                | "rules-ask"
                | "rules-revise"
        ) {
            let command = if key == "rules-ask" {
                Command::Rules(rules_panel::RulesCommand::Ask)
            } else if key == "rules-revise" {
                Command::Rules(rules_panel::RulesCommand::Revise)
            } else if key == "memory" {
                Command::Remember
            } else if key == "memory-edit" {
                Command::CommitMemoryEdit
            } else if key == "confirm-password" {
                Command::SetPassword
            } else if key == "password" {
                Command::Unlock
            } else if key == "browser-url" {
                Command::Browser(browser_panel::BrowserCommand::Go(String::new()))
            } else {
                Command::AddRule
            };
            self.subscriptions.push(cx.subscribe_in(
                &entity,
                window,
                move |this, _, event, window, cx| {
                    if matches!(event, InputEvent::Submit) {
                        let command = if matches!(
                            &command,
                            Command::Browser(browser_panel::BrowserCommand::Go(_))
                        ) {
                            Command::Browser(browser_panel::BrowserCommand::Go(
                                this.input_text("browser-url", cx),
                            ))
                        } else {
                            command.clone()
                        };
                        this.command(command, window, cx);
                    }
                },
            ));
        }
        let name = key.to_string();
        self.subscriptions.push(
            cx.subscribe(&entity, move |this, input, event, cx| match event {
                InputEvent::Change => {
                    let value = input.read(cx).text().to_owned();
                    if this.rule_input_changed(&name, &value, cx)
                        || this.antigravity_input_changed(&name, cx)
                        || this.copilot_key_changed(&name, cx)
                        || this.provider_card_changed(&name, cx)
                    {
                    } else if name == "instructions" {
                        this.change_instructions(value, cx);
                    } else if name == "memory-edit" {
                        this.memory_edit_changed(&value);
                    } else if matches!(name.as_str(), "provider_model" | "provider_context") {
                        this.manual_model_changed(cx);
                    } else if name == "api_key" {
                        this.opencode_key_changed(value, cx);
                    } else if name == "notes" {
                        if let Some(document) = input.read(cx).rich_document().cloned() {
                            this.update_rich_note(&document);
                        } else {
                            this.update_note_text(value);
                        }
                    }
                    cx.notify();
                }
                InputEvent::Submit => {}
            }),
        );
        self.inputs.insert(key.into(), entity);
    }

    fn t(&self, key: &str) -> String {
        self.dictionaries
            .get(key)
            .cloned()
            .unwrap_or_else(|| key.into())
    }
    fn palette(&self) -> Palette {
        Palette::for_choice(&self.prefs.theme, self.system_dark)
    }
    fn save_preferences(&mut self) {
        if self.read_only {
            return;
        }
        if let Err(error) = self.prefs.save(&self.store, &mut self.preferences_baseline) {
            self.status = error.to_string();
        }
    }
    fn write_memory_record(&mut self, id: &str, value: &str) {
        let result = scoria::memory::Memory::mutate(&self.store, |memory| {
            if !memory.on {
                return false;
            }
            let value = scoria::memory::clean(value);
            if value.is_empty() {
                return memory.remove(id).is_some();
            }
            if memory.find(id).and_then(|item| item["text"].as_str()) == Some(value.as_str()) {
                return false;
            }
            memory.update(id, &value, "user").is_some()
        });
        if let Err(error) = result {
            self.status = error.to_string();
        }
    }
    fn memory_edit_changed(&mut self, value: &str) {
        let Some(id) = self.memory_edit.clone() else {
            return;
        };
        if !value.trim().is_empty() {
            self.write_memory_record(&id, value);
        }
    }
    fn commit_memory_edit(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.memory_edit.take() else {
            return;
        };
        let value = self.input_text("memory-edit", cx);
        self.write_memory_record(&id, &value);
        cx.notify();
    }
    fn persist(&mut self) {
        if self.read_only || self.protection_changing.load(Ordering::Acquire) {
            return;
        }
        if !self.routine_worker
            && self
                .active
                .as_ref()
                .is_some_and(|id| self.routines.chat_busy(id))
        {
            return;
        }
        if let Err(error) = self.persist_checked() {
            self.status = error.to_string();
        }
    }
    fn persist_checked(&mut self) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.read_only,
            "This profile is read-only; ownership cannot be transferred."
        );
        anyhow::ensure!(
            !self.protection_changing.load(Ordering::Acquire),
            "Wait for chat protection to finish before transferring ownership."
        );
        self.save_active_settings();
        if let Some(id) = self.active.as_ref() {
            let preview = self.sidebar_preview_for(&self.conversation.messages);
            if let Some(chat) = self
                .library
                .chats
                .iter_mut()
                .find(|chat| &chat.id == id && !chat.extra.contains_key("lock"))
            {
                chat.extra.insert("preview".into(), preview);
            }
        }
        self.library.save(&self.store)?;
        if let Some(id) = &self.active {
            if !self.routine_worker && self.routines.chat_busy(id) {
                anyhow::bail!("A routine owns this chat; wait before transferring ownership.");
            }
            let locked = self
                .library
                .chats
                .iter()
                .any(|chat| &chat.id == id && chat.extra.contains_key("lock"));
            let result = if let Some((key, _)) = self.unlocked.get(id).filter(|_| locked) {
                serde_json::to_value(&self.conversation)
                    .map_err(anyhow::Error::from)
                    .and_then(|v| key.seal(&v))
                    .and_then(|sealed| {
                        self.store.write(
                            &format!("chats/{id}"),
                            &json!({"version":1,"sealed":sealed}),
                        )
                    })
            } else {
                self.library
                    .save_conversation(&self.store, id, &self.conversation)
            };
            result?;
        }
        Ok(())
    }
    fn input_text(&self, key: &str, cx: &App) -> String {
        self.inputs
            .get(key)
            .map(|e| e.read(cx).text().to_owned())
            .unwrap_or_default()
    }
    /// Update a chat record's persisted unread flag in memory. Returns true when it changed.
    fn set_chat_unread(&mut self, chat: &str, unread: bool) -> bool {
        let Some(entry) = self.library.chats.iter_mut().find(|entry| entry.id == chat) else {
            return false;
        };
        if entry.temporary {
            return false;
        }
        let was = entry
            .extra
            .get("unread")
            .is_some_and(scoria::localization::js_truthy);
        if was == unread {
            return false;
        }
        if unread {
            entry.extra.insert("unread".into(), json!(true));
        } else {
            entry.extra.remove("unread");
        }
        true
    }
    fn mark_chat_unread(&mut self, chat: &str, unread: bool) {
        if self.read_only {
            return;
        }
        if self.set_chat_unread(chat, unread)
            && let Err(error) = self.library.save(&self.store)
        {
            self.background_status.insert(
                chat.to_owned(),
                format!("Could not save unread state: {error}"),
            );
        }
    }
    /// Sidebar row state: a parked turn is still busy even though it is not on screen.
    pub(super) fn sidebar_chat_busy(&self, chat: &str, cx: &Context<Self>) -> bool {
        self.routines.chat_busy(chat)
            || self.active.as_deref() == Some(chat) && self.busy
            || self.split.as_ref().is_some_and(|pane| {
                let pane = pane.read(cx);
                pane.active.as_deref() == Some(chat) && pane.busy
            })
            || self.parked.contains_key(chat)
    }
    /// Source `Chat.isUnread`: false for the chat currently on screen,
    /// including a secondary split pane that is open.
    pub(super) fn sidebar_chat_unread(&self, chat: &str, cx: &Context<Self>) -> bool {
        let visible = self.active.as_deref() == Some(chat)
            || self.split_open
                && self
                    .split
                    .as_ref()
                    .is_some_and(|pane| pane.read(cx).active.as_deref() == Some(chat));
        !visible
            && self
                .library
                .chats
                .iter()
                .find(|entry| entry.id == chat)
                .and_then(|entry| entry.extra.get("unread"))
                .is_some_and(scoria::localization::js_truthy)
    }
    /// Recompute which chats are on screen before a parked-chat notification.
    /// The regular notification loop does this every 100 ms; a turn can finish
    /// sooner than that right after the user switches away.
    fn refresh_notification_looking(&mut self, window: &Window, cx: &Context<Self>) {
        if self.quick.is_quick {
            return;
        }
        let mut ids = Vec::new();
        if window.is_window_active() && window.is_visible() {
            if !self.is_pane && !self.routine_worker {
                if let Some(id) = &self.active {
                    ids.push(format!("chat:{id}"));
                }
                if self.split_open
                    && let Some(pane) = &self.split
                    && let Some(id) = pane.read(cx).active.as_ref()
                {
                    ids.push(format!("chat:{id}"));
                }
            } else if let Some(owner) = self.notifications.owner.upgrade() {
                let owner = owner.read(cx);
                if let Some(id) = &owner.active {
                    ids.push(format!("chat:{id}"));
                }
                if owner.split_open {
                    if self.routine_worker {
                        if let Some(pane) = &owner.split
                            && let Some(id) = pane.read(cx).active.as_ref()
                        {
                            ids.push(format!("chat:{id}"));
                        }
                    } else if let Some(id) = &self.active {
                        ids.push(format!("chat:{id}"));
                    }
                }
            }
        }
        if let Err(error) = self.notifications.service.looking(ids) {
            self.background_status.insert(
                String::new(),
                format!("Could not update notification state: {error}"),
            );
        }
    }
    fn notify_parked_chat(
        &mut self,
        chat: &str,
        text: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.refresh_notification_looking(window, cx);
        let key = format!("chat:{chat}");
        let (title, private) = self
            .library
            .chats
            .iter()
            .find(|entry| entry.id == chat)
            .map(|entry| (entry.title.clone(), entry.extra.contains_key("lock")))
            .unwrap_or_default();
        let result = (|| -> anyhow::Result<()> {
            if let Some(note) = self.notifications.service.replied(
                &key,
                &title,
                text,
                private,
                &self.t("chat.locked"),
            )? {
                self.notifications.native.show(note)?;
            }
            Ok(())
        })();
        if let Err(error) = result
            && !self.background_status.contains_key(chat)
        {
            self.background_status.insert(
                chat.to_owned(),
                format!("Notification could not be shown: {error}"),
            );
        }
    }
    pub(super) fn save_parked_conversation(&mut self, chat: &str, conversation: &Conversation) {
        if self.read_only || self.protection_changing.load(Ordering::Acquire) {
            return;
        }
        let Some(entry) = self.library.chats.iter().find(|entry| entry.id == chat) else {
            return;
        };
        let temporary = entry.temporary;
        let locked = entry.extra.contains_key("lock");
        let preview = self.sidebar_preview_for(&conversation.messages);
        if let Some(entry) = self.library.chats.iter_mut().find(|entry| entry.id == chat) {
            if !locked {
                entry.extra.insert("preview".into(), preview);
            }
            entry.updated = chrono::Utc::now().timestamp_millis();
        }
        let result = if temporary {
            Ok(())
        } else if locked {
            match self.unlocked.get(chat) {
                None => Err(anyhow::anyhow!("Chat is locked")),
                Some((key, _)) => serde_json::to_value(conversation)
                    .map_err(anyhow::Error::from)
                    .and_then(|value| key.seal(&value))
                    .and_then(|sealed| {
                        self.store.write(
                            &format!("chats/{chat}"),
                            &json!({"version":1,"sealed":sealed}),
                        )
                    }),
            }
        } else {
            self.library
                .save_conversation(&self.store, chat, conversation)
        };
        if let Err(error) = result {
            self.background_status.insert(
                chat.to_owned(),
                format!("Could not save the background reply: {error}"),
            );
        }
        if let Err(error) = self.library.save(&self.store) {
            self.background_status.insert(
                chat.to_owned(),
                format!("Could not save the chat list: {error}"),
            );
        }
    }

    /// Move the visible running turn into the parked map so its chat can keep
    /// receiving events while another workspace/chat is shown.
    fn park_active_turn(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.busy || self.routine_worker || self.quick.is_quick {
            return false;
        }
        let Some(chat) = self.active.clone() else {
            return false;
        };
        self.persist();
        let pending_question = self.park_question(cx);
        let cancel = std::mem::replace(&mut self.cancel, Arc::new(AtomicBool::new(false)));
        let conversation = std::mem::take(&mut self.conversation);
        let pending_approval = self.pending_approval.take();
        let turn_queue =
            std::mem::replace(&mut self.turn_queue, scoria::turn_queue::TurnQueue::new());
        self.parked.insert(
            chat.clone(),
            ParkedTurn {
                chat,
                temporary: self.temporary,
                conversation,
                cancel,
                pending_approval,
                pending_question,
                status: std::mem::take(&mut self.status),
                turn_queue,
            },
        );
        self.reset_ephemeral_chat_surfaces();
        self.active = None;
        self.temporary = false;
        self.busy = false;
        true
    }
    fn active_message_edit_exists(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|owner| self.message_edits.keys().any(|(chat, _)| chat == owner))
    }
    fn active_message_edit_key(&self) -> Option<String> {
        let owner = self.active.as_ref()?;
        self.message_edits
            .iter()
            .find(|((chat, _), _)| chat == owner)
            .map(|(_, edit)| edit.key.clone())
    }
    fn focus_active_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ask.active() {
            window.focus(&self.ask.input.focus_handle(cx), cx);
        } else if let Some(key) = self.active_message_edit_key()
            && let Some(input) = self.inputs.get(&key)
        {
            window.focus(&input.read(cx).focus_handle(cx), cx);
        } else {
            window.focus(&self.composer.read(cx).focus_handle(cx), cx);
        }
    }
    fn parked_reply_should_notify(text: &str, rule_stop: bool) -> bool {
        !rule_stop && !text.trim().is_empty()
    }

    fn promote_parked_chat(
        &mut self,
        turn: ParkedTurn,
        previous: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = turn.chat.clone();
        self.save_scroll_memory(cx);
        self.follow_workspace_record(&id, previous);
        self.ensure_helper_chat(&id);
        self.active = Some(id.clone());
        self.mark_chat_unread(&id, false);
        self.load_active_settings();
        self.load_note_done();
        self.refresh_notes_count(cx);
        self.conversation = turn.conversation;
        self.temporary = turn.temporary;
        self.cancel = turn.cancel;
        self.busy = true;
        self.turn_queue = turn.turn_queue;
        self.pending_approval = turn.pending_approval;
        self.status = self.background_status.remove(&id).unwrap_or(turn.status);
        self.view = self.workspace_mode.state.mode.view().into();
        self.overlay = None;
        self.password_target = None;
        self.notes = notes_panel::NotesUi::default();
        self.chrome.peek = false;
        self.composer
            .update(cx, |input, cx| input.clear(window, cx));
        self.clear_attachments();
        self.restore_workspace_draft(window, cx);
        self.resolve_mode_approval();
        if let Some(question) = turn.pending_question {
            self.restore_parked_question(question, window, cx);
        }
        self.routines.dismiss_panel();
        self.restore_thread_scroll(&id, window, cx);
        self.reset_pill_motion();
        self.focus_active_editor(window, cx);
        cx.notify();
    }

    fn open_chat(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.open_chat_mode(id, window, cx, true);
    }

    pub(super) fn open_chat_mode(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
        save_current: bool,
    ) {
        match self.claim_quick_owner(&id, cx) {
            Ok(true) => return,
            Ok(false) => {}
            Err(error) => {
                self.status = error.to_string();
                return;
            }
        }
        if self.routines.chat_busy(&id) {
            self.status =
                "A routine is running in this chat. Its reply will appear when finished.".into();
            return;
        }
        if self
            .helpers
            .background
            .get(&id)
            .is_some_and(|worker| worker.read(cx).busy)
        {
            self.status =
                "A helper report is being read in this chat. Try again in a moment.".into();
            return;
        }
        if self.focus_other_pane(&id, window, cx) {
            return;
        }
        if self.active.as_deref() == Some(&id) {
            let previous = self.current_workspace_id().map(str::to_owned);
            self.follow_workspace_record(&id, previous.as_deref());
            self.mark_chat_unread(&id, false);
            self.view = self.workspace_mode.state.mode.view().into();
            self.overlay = None;
            self.routines.dismiss_panel();
            if self.split_open {
                self.remember_split_pair(cx);
            }
            self.focus_active_editor(window, cx);
            cx.notify();
            return;
        }
        self.save_scroll_memory(cx);
        // Source `SplitView.select`: a new unpaired selection closes any open split
        // without forgetting its saved pair, then restores the target's pair if any.
        if !self.is_pane && !self.restoring_pair && self.split_open {
            self.close_split_keep_pair();
        }
        if !self.is_pane && self.restore_split_pair(&id, window, cx, save_current) {
            return;
        }
        let previous = self.current_workspace_id().map(str::to_owned);
        if save_current {
            if let Err(error) = self.save_workspace_draft(cx) {
                self.status = error.to_string();
                return;
            }
            if self.busy && !self.park_active_turn(cx) {
                self.status = "End the current reply before switching chats.".into();
                return;
            }
        } else if self.busy {
            self.status = "End the current reply before switching chats.".into();
            return;
        }
        if let Some(turn) = self.parked.remove(&id) {
            if self.active.is_some() {
                self.invalidate_photo_media(window, cx);
                self.password_target = None;
                self.notes = notes_panel::NotesUi::default();
                self.persist();
                if self.active.as_ref().is_some_and(|id| {
                    self.library
                        .chats
                        .iter()
                        .any(|chat| &chat.id == id && chat.extra.contains_key("lock"))
                }) {
                    self.clear_locked_chat(window, cx);
                }
            }
            self.promote_parked_chat(turn, previous.as_deref(), window, cx);
            return;
        }
        self.invalidate_photo_media(window, cx);
        self.password_target = None;
        self.notes = notes_panel::NotesUi::default();
        self.reset_ephemeral_chat_surfaces();
        self.persist();
        if self.active.as_ref().is_some_and(|id| {
            self.library
                .chats
                .iter()
                .any(|chat| &chat.id == id && chat.extra.contains_key("lock"))
        }) {
            self.clear_locked_chat(window, cx);
        }
        if self
            .library
            .chats
            .iter()
            .any(|c| c.id == id && c.extra.contains_key("lock"))
            && !self.unlocked.contains_key(&id)
        {
            self.chrome.peek = false;
            self.follow_workspace_record(&id, previous.as_deref());
            self.workspace_mode.pending = Some(id.clone());
            self.reset_thread_scroll();
            self.reset_pill_motion();
            self.routines.dismiss_panel();
            self.active = None;
            self.conversation = Conversation::default();
            self.view = self.workspace_mode.state.mode.view().into();
            self.composer
                .update(cx, |input, cx| input.clear(window, cx));
            self.clear_attachments();
            self.password_target = Some(id);
            self.overlay = Some("unlock".into());
            self.inputs["password"].update(cx, |i, cx| i.clear(window, cx));
            return;
        }
        let result = if let Some((key, _)) = self.unlocked.get(&id) {
            self.store.read(&format!("chats/{id}")).and_then(|value| {
                let value = value.unwrap_or_else(|| json!({"messages":[],"tokens":0}));
                let body = if let Some(sealed) = value.get("sealed") {
                    key.open(&serde_json::from_value(sealed.clone())?)?
                } else {
                    value
                };
                Ok(serde_json::from_value(body)?)
            })
        } else {
            self.library.conversation(&self.store, &id)
        };
        match result {
            Ok(conversation) => {
                self.chrome.peek = false;
                self.follow_workspace_record(&id, previous.as_deref());
                self.ensure_helper_chat(&id);
                self.mark_chat_unread(&id, false);
                self.active = Some(id.clone());
                self.load_active_settings();
                self.load_note_done();
                self.refresh_notes_count(cx);
                self.conversation = conversation;
                self.temporary = false;
                self.view = self.workspace_mode.state.mode.view().into();
                self.overlay = None;
                self.routines.dismiss_panel();
                self.status.clear();
                self.composer.update(cx, |i, cx| i.clear(window, cx));
                self.clear_attachments();
                self.restore_workspace_draft(window, cx);
                self.restore_thread_scroll(&id, window, cx);
                self.reset_pill_motion();
                self.focus_active_editor(window, cx);
                if self.is_pane {
                    if let Some(parent) = self.parent.as_ref().and_then(WeakEntity::upgrade) {
                        window.defer(cx, move |_, cx| {
                            parent.update(cx, |parent, cx| {
                                parent.remember_split_pair(cx);
                                cx.notify();
                            });
                        });
                    }
                } else if self.split_open {
                    self.remember_split_pair(cx);
                }
            }
            Err(error) => self.status = error.to_string(),
        }
    }
    pub(super) fn save_scroll_memory(&self, _cx: &Context<Self>) {
        if self.quick.is_quick {
            return;
        }
        let Some(id) = self.active.clone() else {
            return;
        };
        let offset = self.thread_handle.offset();
        let max = self.thread_handle.max_offset();
        let zoom = self.size_state.zoom.max(0.1);
        let top = (-f32::from(offset.y) / zoom).max(0.);
        let max_top = (f32::from(max.y) / zoom).max(0.);
        let distance = (max_top - top).max(0.);
        let mut state = self.thread_scroll.get();
        state.sync_bottom(f64::from(distance));
        self.thread_scroll.set(state);
        if let Ok(mut memory) = self.scroll_memory.lock() {
            memory.remember(&id, f64::from(top), state.follow);
        }
    }
    fn restore_thread_scroll(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let zoom = size_ui::zoom(window);
        let remembered = self
            .scroll_memory
            .lock()
            .ok()
            .and_then(|memory| memory.get(id));
        let mut state = scoria::thread_scroll::ThreadScrollState::default();
        match remembered {
            Some(entry) if !entry.follow => {
                state.restore(Some(entry.scroll_top), false);
                self.thread_handle
                    .set_offset(point(px(0.), px(-(entry.scroll_top as f32) * zoom)));
            }
            _ => {
                state.follow = true;
                self.thread_handle.scroll_to_bottom();
            }
        }
        self.thread_scroll.set(state);
        cx.notify();
    }
    pub(super) fn reset_thread_scroll(&mut self) {
        self.thread_scroll
            .set(scoria::thread_scroll::ThreadScrollState::default());
        self.thread_handle.set_offset(point(px(0.), px(0.)));
    }
    fn thread_scrolled(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let zoom = size_ui::zoom(window);
        let offset = self.thread_handle.offset();
        let max = self.thread_handle.max_offset();
        let top = (-f32::from(offset.y) / zoom.max(0.1)).max(0.);
        let max_top = (f32::from(max.y) / zoom.max(0.1)).max(0.);
        let distance = (max_top - top).max(0.);
        let mut state = self.thread_scroll.get();
        let changed = state.on_scroll(f64::from(top), f64::from(distance));
        self.thread_scroll.set(state);
        if let Some(id) = self.active.clone()
            && let Ok(mut memory) = self.scroll_memory.lock()
        {
            memory.remember(&id, f64::from(top), state.follow);
        }
        if changed {
            cx.notify();
        }
    }
    fn thread_bottom_button(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let light = p.surface == 0xffffff;
        let fill = if light { 0xffffffe0 } else { 0x303036e0 };
        let rim = if light { 0x141e3c1a } else { 0xffffff29 };
        div()
            .id(SharedString::from(format!(
                "thread-bottom-{}-{}",
                if self.is_pane { "pane" } else { "main" },
                self.active.as_deref().unwrap_or("draft")
            )))
            .focusable()
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(self.t("thread.bottom"))
            .absolute()
            .bottom(design(14.))
            .left(relative(0.5))
            .ml(design(-22.))
            .w(design(44.))
            .h(design(30.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .bg(rgba(fill))
            .border(design(0.6))
            .border_color(rgba(rim))
            .shadow_lg()
            .on_click(cx.listener(|this, _, _, cx| this.jump_thread_to_bottom(cx)))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    this.jump_thread_to_bottom(cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                svg()
                    .path("thread-bottom.svg")
                    .size(design(17.))
                    .text_color(rgba((p.text << 8) | 204)),
            )
            .into_any_element()
    }

    fn jump_thread_to_bottom(&mut self, cx: &mut Context<Self>) {
        let mut state = self.thread_scroll.get();
        state.jump();
        self.thread_scroll.set(state);
        self.thread_handle.scroll_to_bottom();
        cx.notify();
    }

    pub fn command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        self.release_chrome(window, cx);
        if matches!(command, Command::Close)
            && self.chrome.peek
            && self.settings.is_none()
            && self.overlay.is_none()
        {
            self.chrome.peek = false;
            cx.notify();
            return;
        }
        self.settings_scroll
            .update(cx, |scroll, cx| scroll.cancel(cx));
        if matches!(command, Command::Close) && self.ask.active() {
            self.ask.request_focus();
        }
        self.cancel_rules_drag(cx);
        if matches!(
            command,
            Command::Close | Command::Page(_) | Command::Provider(_) | Command::Settings(_)
        ) {
            self.conceal_opencode(cx);
            self.conceal_copilot(cx);
            self.conceal_provider_cards(cx);
        }
        if matches!(command, Command::Close) && self.photo.active() {
            self.close_photo(true, cx);
            cx.notify();
            return;
        }
        if self.protection_changing.load(Ordering::Acquire) {
            return;
        }
        if matches!(command, Command::Relock) && self.active_message_edit_exists() {
            self.cancel_message_edit(window, cx);
        }
        if self.overlay.as_deref() == Some("protect")
            && !matches!(
                command,
                Command::SetPassword | Command::Unlock | Command::Close
            )
        {
            self.password_first = None;
            self.password_step = 1;
            for key in ["password", "confirm-password"] {
                self.inputs[key].update(cx, |input, cx| input.clear(window, cx));
            }
        }
        match command {
            Command::Rules(command) => self.rules_command(command, window, cx),
            Command::Workspace(mode) => self.switch_workspace(mode, window, cx),
            Command::UsageStep(delta) => self.usage_step(delta),
            Command::UsageRefresh => self.refresh_usage(cx),
            Command::Message(action) => self.message_action(action, window, cx),
            Command::Sidebar(action) => self.sidebar_command(action, window, cx),
            Command::Quick(command) => self.quick_command(command, cx),
            Command::NotificationListen => self.listen_notification(),
            Command::BackdropFiles => self.choose_backdrops(cx),
            Command::BackdropPick(id) => self.pick_backdrop(id),
            Command::BackdropRemove(id) => self.remove_backdrop(id, window, cx),
            Command::ContextFiles => self.choose_context_files(window, cx),
            Command::RemoveContextFile(id) => {
                self.remove_context_file(id, cx);
                // The removed row owns the focused button; keep shortcuts in the live tree.
                window.focus(&self.focus, cx);
            }
            Command::PasswordMenu => {
                if !self.parked.is_empty() {
                    self.status =
                        "Wait for the background reply to finish before changing a password."
                            .into();
                } else {
                    self.password_menu(window, cx);
                }
            }
            Command::SetPassword => {
                if !self.parked.is_empty() {
                    self.status =
                        "Wait for the background reply to finish before changing a password."
                            .into();
                } else {
                    self.change_password(false, window, cx);
                }
            }
            Command::RemovePassword => {
                if !self.parked.is_empty() {
                    self.status =
                        "Wait for the background reply to finish before changing a password."
                            .into();
                } else {
                    self.change_password(true, window, cx);
                }
            }
            Command::Economy => self.overlay = Some("economy".into()),
            Command::EconomySize(value, ghost) => self.set_economy(value, ghost),
            Command::CompactNow => self.compact_now(cx),
            Command::Routine(command) => self.routine_command(command, window, cx),
            Command::Auth(command) => {
                if matches!(
                    command,
                    auth_panel::AuthCommand::Login | auth_panel::AuthCommand::Logout
                ) {
                    self.invalidate_usage();
                }
                self.auth_command(command, cx)
            }
            Command::Copilot(command) => self.copilot_command(command, cx),
            Command::Antigravity(command) => {
                if matches!(
                    command,
                    antigravity_panel::AntigravityCommand::Login(_)
                        | antigravity_panel::AntigravityCommand::Disconnect
                ) {
                    self.invalidate_usage();
                }
                self.antigravity_command(command, cx)
            }
            Command::HarnessSlash(name) => {
                self.composer.update(cx, |input, cx| {
                    input.set_text(format!("/{name} "), window, cx)
                });
            }
            Command::Skill(command) => self.skill_command(command, window, cx),
            Command::LanguageMenu => self.overlay = Some("language".into()),
            Command::Language(language) => {
                if scoria::localization::Locale::from_code(&language).is_some() {
                    match scoria::localization::Localizer::new(&language) {
                        Ok(locale) => {
                            self.dictionaries = locale.merged_dictionary();
                            self.prefs.language = language;
                            self.save_preferences();
                            self.overlay = None;
                        }
                        Err(error) => self.status = error.to_string(),
                    }
                }
            }
            Command::Browser(command) => self.browser_command(command, cx),
            Command::About(command) => self.about_command(command, cx),
            Command::Attach => self.choose_attachments(window, cx),
            Command::RemoveAttachment(index) => {
                if index < self.attachments.len() {
                    self.attachments.remove(index);
                }
            }
            Command::Split => self.toggle_split(window, cx),
            Command::Look(part, id) => self.set_look(&part, &id),
            Command::Menu => self.overlay = Some("chat-menu".into()),
            Command::Note(command) => self.note_command(command, window, cx),
            Command::Unlock => {
                if self.overlay.as_deref() == Some("protect") {
                    self.change_password(false, window, cx)
                } else {
                    self.unlock_chat(window, cx)
                }
            }
            Command::Relock => {
                if !self.busy {
                    if let Err(error) = self.save_workspace_draft(cx) {
                        self.status = format!("Could not save the draft before locking: {error}");
                    }
                    self.persist();
                    self.clear_locked_chat(window, cx);
                }
            }
            Command::Approval(id, allowed) => {
                self.answer_approval(Some(id), allowed);
            }
            Command::ApprovalAlways(id) => self.remember_approval(id, cx),
            Command::ApprovalDetails(id) => self.toggle_approval_details(id),
            Command::ResetPermissions => self.reset_permissions(),
            Command::ChooseFolder => {
                let paths = cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some("Choose a workspace folder".into()),
                });
                cx.spawn(async move|this,cx|{match paths.await{Ok(Ok(Some(paths)))=>{if let Some(path)=paths.first(){let path=path.clone();let _=this.update(cx,|this,cx|{this.prefs.workspace=path.to_string_lossy().into_owned();if !this.library.folders.iter().any(|f|f["path"].as_str()==path.to_str()){this.library.folders.push(json!({"path":path,"name":path.file_name().map(|s|s.to_string_lossy().into_owned()).unwrap_or_default(),"collapsed":false}));}this.save_preferences();this.persist();cx.notify();});}},Ok(Ok(None))=>{},result=>{let _=this.update(cx,|this,cx|{this.status=format!("Could not open folder picker: {result:?}");cx.notify();});}}}).detach();
            }
            Command::Calendar(command) => self.calendar_command(command, window, cx),
            Command::Mcp(command) => self.mcp_command(command, window, cx),
            Command::Basalt(command) => self.basalt_command(command, cx),
            Command::New(temporary) => {
                if self.quick.is_quick {
                    self.quick_command(quick_panel::QuickCommand::Renew, cx);
                    return;
                }
                if self.busy {
                    self.status = "End the current reply before starting a new chat.".into();
                } else {
                    if let Err(error) = self.save_workspace_draft(cx) {
                        self.status = error.to_string();
                        return;
                    }
                    self.persist();
                    self.start_new_workspace_chat(temporary, window, cx);
                }
            }
            Command::Open(id) => self.open_chat(id, window, cx),
            Command::ToggleSidebar => self.toggle_sidebar_chrome(),
            Command::Settings(page) => {
                if self.quick.is_quick {
                    self.quick_command(quick_panel::QuickCommand::Settings(page), cx);
                    return;
                }
                self.commit_memory_edit(cx);
                let opening = self.settings.is_none();
                if page == "providers" && self.provider_page.is_some() {
                    self.settings_scroll.read(cx).reset();
                }
                self.settings_scroll
                    .update(cx, |scroll, _| scroll.select(&page));
                if page == "rules" {
                    self.open_rules(window, cx);
                }
                if page == "notifications" {
                    self.begin_notification_preview();
                }
                if page == "usage" {
                    self.begin_usage(cx);
                }
                if opening || page != "memory" {
                    self.memory_clear_confirm = false;
                    self.memory_edit = None;
                }
                self.settings = Some(page);
                if opening {
                    self.sync_copilot(cx);
                }
                self.provider_page = None;
                self.overlay = None;
                window.focus(&self.focus, cx);
            }
            Command::Page(page) => {
                if page == "providers" && self.provider_page.is_some() {
                    self.settings_scroll.read(cx).reset();
                }
                self.settings_scroll
                    .update(cx, |scroll, _| scroll.select(&page));
                if page == "rules" {
                    self.open_rules(window, cx);
                }
                if page == "notifications" {
                    self.begin_notification_preview();
                }
                if page == "usage" {
                    self.begin_usage(cx);
                }
                self.settings = Some(page);
                self.provider_page = None;
                window.focus(&self.focus, cx);
            }
            Command::Close => {
                if self.settings.is_none() && self.overlay.is_none() && self.close_plan(window, cx)
                {
                    return;
                }
                if self.overlay.as_deref() == Some("routines") {
                    if self.routines.editing
                        && self.routines.panel_mode == Some(routine_panel::RoutinePanelMode::Chat)
                    {
                        self.routine_command(routine_panel::RoutineCommand::Back, window, cx);
                    } else {
                        self.close_routine_panel(window, cx);
                    }
                    return;
                }
                if self.settings.as_deref() == Some("rules")
                    && (self.rules_ui.editing.is_some()
                        || self.rules_ui.menu.is_some()
                        || self.rules_ui.library.is_some())
                {
                    self.rules_command(rules_panel::RulesCommand::Back, window, cx);
                    return;
                }
                if self.active_message_edit_exists()
                    && self.overlay.is_none()
                    && self.settings.is_none()
                {
                    self.cancel_message_edit(window, cx);
                    return;
                }
                if self.quick.is_quick && self.overlay.is_none() && self.settings.is_none() {
                    self.quick_command(quick_panel::QuickCommand::Hide, cx);
                    return;
                }
                if self.overlay.as_deref() == Some("notes") {
                    self.leave_note();
                }
                if matches!(
                    self.overlay.as_deref(),
                    Some("protect" | "protection" | "unlock")
                ) {
                    for key in ["password", "confirm-password"] {
                        self.inputs[key].update(cx, |input, cx| input.clear(window, cx));
                    }
                    self.password_remove_confirm = false;
                    self.password_first = None;
                    self.password_step = 1;
                }
                if self.overlay.as_deref() == Some("skills") {
                    self.dismiss_skills(cx);
                }
                let context_focus = if self.overlay.as_deref() == Some("chat-menu") {
                    self.take_chat_menu_focus()
                } else {
                    None
                };
                if self.overlay.take().is_none() {
                    self.settings = None;
                }
                self.answer_approval(None, false);
                self.password_target = None;
                self.status.clear();
                if self.settings.is_some() {
                    window.focus(&self.focus, cx);
                } else if let Some(focus) = context_focus {
                    window.focus(&focus, cx);
                } else {
                    window.focus(&self.composer.read(cx).focus_handle(cx), cx);
                }
            }
            Command::Search => self.overlay = Some("search".into()),
            Command::Theme(theme) => {
                self.prefs.theme = theme;
                self.save_preferences();
            }
            Command::Width(width) => {
                self.prefs.width = width;
                self.save_preferences();
            }
            Command::Compact(value) => {
                self.prefs.compact_at = value;
                if let Ok(mut economy) = scoria::economy::Economy::load(&self.store) {
                    economy.compact_at = value;
                    if let Err(error) = economy.save(&self.store) {
                        self.status = error.to_string();
                    }
                }
                self.save_preferences();
            }
            Command::Toggle(key) => {
                match key.as_str() {
                    "awake" => self.toggle_awake(false, cx),
                    "awake-lid" => self.toggle_awake(true, cx),
                    "web" => self.toggle_web(cx),
                    "predictions" => self.prefs.predictions = !self.prefs.predictions,
                    "notifications" => self.toggle_notification(false),
                    "sound" => self.toggle_notification(true),
                    "memory" => {
                        self.commit_memory_edit(cx);
                        if let Err(error) = scoria::memory::Memory::mutate(&self.store, |memory| {
                            memory.on = !memory.on;
                            true
                        }) {
                            self.status = error.to_string();
                        }
                    }
                    "transparency" => self.prefs.transparency = !self.prefs.transparency,
                    _ => {}
                }
                self.save_preferences();
            }
            Command::Send => self.send(window, cx),
            Command::Model => self.open_model_picker(window, cx),
            Command::Effort => {
                if !self.busy {
                    self.overlay = if self.overlay.as_deref() == Some("effort") {
                        None
                    } else {
                        Some("effort".into())
                    };
                }
            }
            Command::SelectEffort(effort) => {
                if !self.busy && self.effort_levels().contains(&effort) {
                    self.pane_effort = effort;
                    self.prefs.effort = self.pane_effort.clone();
                    self.persist();
                    self.save_preferences();
                }
            }
            Command::Speed => {
                if !self.busy
                    && self
                        .models
                        .iter()
                        .find(|model| model["id"] == self.pane_model)
                        .is_some_and(|model| model["fast"] == true)
                {
                    self.pane_speed = if self.pane_speed == "fast" {
                        "standard"
                    } else {
                        "fast"
                    }
                    .into();
                    self.prefs
                        .extra
                        .insert("speed".into(), json!(self.pane_speed));
                    self.persist();
                    self.save_preferences();
                }
            }
            Command::Mode => {
                self.mode_dock_open = !self.mode_dock_open;
            }
            Command::SetMode(mode) => {
                self.pane_mode = match mode.as_str() {
                    "auto" => "auto",
                    "full" => "full",
                    _ => "ask",
                }
                .into();
                self.mode_dock_open = false;
                self.prefs.mode = self.pane_mode.clone();
                self.sync_permission_mode();
                self.resolve_mode_approval();
                self.persist();
                self.save_preferences();
            }
            Command::SelectModel(model) => self.request_model_switch(&model, cx),
            Command::AcceptModelSwitch => self.confirm_model_switch(cx),
            Command::ProviderPreset(address) => self.provider_preset(address, cx),
            Command::View(view) => {
                if view == "skills" {
                    self.overlay = Some("skills".into());
                    self.skill_command(skills_panel::SkillCommand::Refresh, window, cx);
                    return;
                }
                self.view = if view == "consumer" {
                    self.switch_workspace(scoria::workspace_mode::Mode::Chat, window, cx);
                    return;
                } else if view == "chats" {
                    self.workspace_mode.state.mode.view().into()
                } else {
                    view
                };
                self.overlay = None;
            }
            Command::Provider(id) => {
                if self.provider_page.as_deref() != Some(id.as_str()) {
                    self.settings_scroll.read(cx).reset();
                }
                self.settings_scroll
                    .update(cx, |scroll, _| scroll.select("providers"));
                self.start_model_credentials(cx);
                if let Ok(shared) = self.shared_providers.lock()
                    && let Some(config) = shared.get(&id)
                {
                    self.providers.insert(id.clone(), config.clone());
                }
                let api_key_placeholder = self.t("settings.provider.key");
                if let Some(config) = self.providers.get(&id) {
                    for (name, value) in [
                        ("base_url", config.base_url.clone()),
                        ("provider_model", config.model.clone()),
                        ("api_key", config.api_key.clone()),
                    ] {
                        if let Some(entity) = self.inputs.get(name) {
                            entity.update(cx, |i, cx| {
                                if matches!(name, "api_key" | "provider_model") {
                                    i.set_external_text(value, cx);
                                    if name == "api_key" {
                                        i.set_placeholder(api_key_placeholder.clone(), cx);
                                    }
                                } else {
                                    i.set_text(value, window, cx);
                                }
                            });
                        }
                    }
                }
                if matches!(id.as_str(), "openai" | "chatgpt") {
                    self.auth_command(auth_panel::AuthCommand::Status, cx);
                }
                if id == "antigravity" {
                    self.open_antigravity(cx);
                }
                self.provider_page = Some(id.clone());
                if id == "copilot" {
                    self.open_copilot(cx);
                }
                if scoria::provider_card::managed(&id) {
                    self.open_provider_card(&id, cx);
                }
                let context = self.manual_context(&id);
                self.inputs["provider_context"]
                    .update(cx, |input, cx| input.set_external_text(context, cx));
                if let Some(names) = self.manual_models(&id) {
                    self.inputs["provider_model"]
                        .update(cx, |input, cx| input.set_external_text(names, cx));
                }
                if matches!(id.as_str(), "opencode" | "opencode-go") {
                    self.open_opencode(&id, cx);
                }
                if self.provider_page.as_deref() == Some("basalt") {
                    for (key, name) in [("basalt-dir", "dir"), ("basalt-config", "config")] {
                        let value = self.basalt.info[name].as_str().unwrap_or("").to_owned();
                        self.inputs[key].update(cx, |i, cx| i.set_text(value, window, cx));
                    }
                }
            }
            Command::SaveProvider => self.save_provider(cx),
            Command::DiscoverModels => self.discover_models(cx),
            Command::Remember => {
                let value = self.input_text("memory", cx).trim().to_string();
                if !value.is_empty() {
                    match scoria::memory::Memory::mutate(&self.store, |memory| {
                        memory.on && memory.add(&value, "user").is_some()
                    }) {
                        Ok(true) => {
                            self.inputs["memory"].update(cx, |i, cx| i.clear(window, cx));
                        }
                        Ok(false) => {}
                        Err(error) => self.status = error.to_string(),
                    }
                }
            }
            Command::AddRule => {
                let value = self.input_text("rule", cx).trim().to_string();
                if !value.is_empty() {
                    self.prefs.rules.push(value);
                    self.save_preferences();
                    self.inputs["rule"].update(cx, |i, cx| i.clear(window, cx));
                }
            }
            Command::RemoveMemory(id) => {
                if self.memory_edit.as_deref() == Some(id.as_str()) {
                    self.commit_memory_edit(cx);
                }
                if let Err(error) = scoria::memory::Memory::mutate(&self.store, |memory| {
                    memory.on && memory.remove(&id).is_some()
                }) {
                    self.status = error.to_string();
                }
            }
            Command::EditMemory(id) => {
                if self.memory_edit.as_deref() != Some(id.as_str()) {
                    self.commit_memory_edit(cx);
                }
                if let Ok(memory) = scoria::memory::Memory::load(&self.store)
                    && memory.on
                    && let Some(record) = memory.find(&id)
                {
                    let text = record["text"].as_str().unwrap_or_default().to_owned();
                    self.memory_edit = Some(id);
                    self.inputs["memory-edit"]
                        .update(cx, |input, cx| input.set_text(text, window, cx));
                    let focus = self.inputs["memory-edit"].read(cx).focus_handle(cx);
                    window.focus(&focus, cx);
                }
            }
            Command::CommitMemoryEdit => {
                self.commit_memory_edit(cx);
                window.focus(&self.focus, cx);
            }
            Command::ClearMemory => self.memory_clear_confirm = true,
            Command::ConfirmClearMemory(clear) => {
                if clear
                    && let Err(error) = scoria::memory::Memory::mutate(&self.store, |memory| {
                        let had_items = !memory.items.is_empty();
                        memory.clear();
                        had_items
                    })
                {
                    self.status = error.to_string();
                }
                self.memory_clear_confirm = false;
            }
            Command::OpenNoteFromPill(id) => {
                self.open_notes();
                self.overlay = Some("notes".into());
                if self.note_exists(&id) {
                    self.note_command(notes_panel::NoteCommand::Edit(id), window, cx);
                }
            }
            Command::OpenMemoryFromPill => {
                self.command(Command::Settings("memory".into()), window, cx);
            }
            Command::OpenRoutineFromPill(id) => {
                let exists = self
                    .routines
                    .service
                    .as_ref()
                    .and_then(|service| service.list().ok())
                    .is_some_and(|items| items.iter().any(|item| item.id == id));
                if exists {
                    self.settings = None;
                    self.view = self.workspace_mode.state.mode.view().into();
                    self.overlay = Some("routines".into());
                    self.routines.panel_mode = Some(routine_panel::RoutinePanelMode::Chat);
                    self.routines.panel_bounds.set(None);
                    self.routine_command(routine_panel::RoutineCommand::Edit(id), window, cx);
                }
            }
            Command::OpenCalendarFromPill(id, key) => {
                self.open_calendar_pill(&id, &key, window, cx);
            }
            Command::Copy(value) => cx.write_to_clipboard(ClipboardItem::new_string(value)),
            Command::Starter(value) => self
                .composer
                .update(cx, |input, cx| input.set_text(value, window, cx)),
            Command::DeleteAll(confirmed) => {
                if !confirmed {
                    self.confirm_delete = true;
                } else if !self.busy && self.parked.is_empty() {
                    if self.read_only
                        || self.split.as_ref().is_some_and(|pane| pane.read(cx).busy)
                        || self
                            .routines
                            .busy
                            .lock()
                            .map(|busy| !busy.is_empty())
                            .unwrap_or(true)
                    {
                        self.status =
                            "End running replies and routines before deleting chats.".into();
                        return;
                    }
                    let helper_chats: Vec<String> = self
                        .library
                        .chats
                        .iter()
                        .filter(|c| !c.temporary)
                        .map(|c| c.id.clone())
                        .collect();
                    for id in helper_chats {
                        self.revoke_helpers(&id);
                    }
                    for chat in self.library.chats.iter().filter(|c| !c.temporary) {
                        if let Some(service) = &self.routines.service
                            && let Err(error) = service.forget_chat(&chat.id)
                        {
                            self.status = error.to_string();
                            return;
                        }
                        if let Err(error) = self.store.remove(&format!("chats/{}", chat.id)) {
                            self.status = error.to_string();
                            return;
                        }
                    }
                    self.library.chats.clear();
                    self.active = None;
                    self.conversation = Conversation::default();
                    self.persist();
                    self.confirm_delete = false;
                }
            }
            Command::Notes => {
                self.open_notes();
                self.overlay = Some("notes".into());
            }
            Command::Archive | Command::Trash | Command::Pin | Command::Restore => {
                if let Some(chat) = self
                    .library
                    .chats
                    .iter_mut()
                    .find(|c| Some(&c.id) == self.active.as_ref())
                {
                    match command {
                        Command::Archive => chat.archived = !chat.archived,
                        Command::Trash => chat.trashed = true,
                        Command::Pin => chat.pinned = !chat.pinned,
                        Command::Restore => {
                            chat.trashed = false;
                            chat.archived = false;
                        }
                        _ => {}
                    }
                    self.persist();
                }
            }
            Command::ToggleFold(chat_id, index) => {
                self.folded_messages.toggle(&format!("{chat_id}:{index}"));
            }
            Command::QueueSendNow(id) => {
                if let Some(turn) = self.turn_queue.prepare_send_now(Some(&id), &self.cancel) {
                    self.composer
                        .update(cx, |input, cx| input.set_text(turn.text, window, cx));
                }
            }
            Command::QueueRemove(id) => {
                self.turn_queue.remove(&id);
            }
            Command::OpenWhatsNew => {
                self.whats_new_open = true;
            }
            Command::CloseWhatsNew => {
                self.whats_new_open = false;
            }
            Command::ToggleUsagePeek => {
                self.usage_peek_open = !self.usage_peek_open;
            }
            Command::InstallUpdate => {
                self.about_command(about_panel::AboutCommand::InstallUpdate, cx);
                return;
            }
            Command::PostStats => {
                let mut turns = Vec::new();
                let mut total: u64 = 0;
                let mut cached: u64 = 0;
                for msg in &self.conversation.messages {
                    if msg["role"] == "assistant" {
                        let t = msg["usage"]["total_tokens"]
                            .as_u64()
                            .or_else(|| {
                                let i = msg["usage"]["input_tokens"].as_u64().unwrap_or(0);
                                let o = msg["usage"]["output_tokens"].as_u64().unwrap_or(0);
                                (i + o > 0).then_some(i + o)
                            })
                            .unwrap_or_else(|| {
                                (msg["text"].as_str().unwrap_or("").len() / 4) as u64
                            });
                        let c = msg["usage"]["cached_tokens"]
                            .as_u64()
                            .or_else(|| msg["usage"]["cache_read_input_tokens"].as_u64())
                            .unwrap_or(0);
                        total += t;
                        cached += c;
                        turns.push(
                            json!({ "t": t, "c": c, "m": msg["model"].as_str().unwrap_or("") }),
                        );
                    }
                }
                let replies = turns.len() as u64;
                self.conversation.messages.push(json!({
                    "role": "stats",
                    "total": total,
                    "cached": cached,
                    "replies": replies,
                    "turns": turns,
                }));
                self.overlay = None;
                self.persist();
            }
            Command::RemoveStats(at) => {
                if self
                    .conversation
                    .messages
                    .get(at)
                    .is_some_and(|m| m["role"] == "stats")
                {
                    self.conversation.messages.remove(at);
                    self.persist();
                }
            }
            Command::TourNext => {
                self.welcome_tour.next();
                if self.welcome_tour.completed {
                    let _ = self
                        .welcome_tour
                        .finish(&self.store, chrono::Utc::now().timestamp_millis());
                }
            }
            Command::TourClose => {
                let _ = self
                    .welcome_tour
                    .finish(&self.store, chrono::Utc::now().timestamp_millis());
            }
            Command::MultiTogglePicker => {
                self.multi_picker_open = !self.multi_picker_open;
                self.overlay = None;
            }
            Command::MultiAddModel(model_id) => {
                let _ = self
                    .multi_selection
                    .add(model_id, &self.pane_effort, &self.pane_speed);
            }
            Command::MultiRemoveSlot(slot_id) => {
                self.multi_selection.slots.retain(|s| s.id != slot_id);
            }
            Command::MultiDismiss => {
                self.multi_results = None;
                self.multi_picker_open = false;
            }
            Command::MultiPick(idx) => {
                if let Some(entry) = &self.multi_results
                    && let Some(resp) = entry.responses.get(idx)
                    && !resp.content.is_empty()
                {
                    let text = resp.content.clone();
                    self.conversation
                        .messages
                        .push(json!({"role": "assistant", "content": text, "text": text}));
                    self.multi_results = None;
                    self.persist();
                }
            }
            Command::MultiRun => {
                self.run_multi_compare(window, cx);
            }
            Command::MultiFuse => {
                self.run_multi_fuse(cx);
            }
            Command::ToggleMiniChat => {
                self.mini_chat_open = !self.mini_chat_open;
                self.overlay = None;
                if self.mini_chat_open
                    && let Some(chat_id) = &self.active
                    && let Ok(loaded) =
                        scoria::multi_chat::MiniChatStore::new(self.store.clone(), chat_id, None)
                            .load()
                {
                    self.mini_chat_state = loaded;
                }
            }
            Command::ClearMiniChat => {
                self.mini_chat_state = scoria::multi_chat::MiniChatState::default();
                if let Some(chat_id) = &self.active {
                    let _ =
                        scoria::multi_chat::MiniChatStore::new(self.store.clone(), chat_id, None)
                            .remove();
                }
            }
            Command::SendMiniChat => {
                self.send_mini_chat(window, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn reset_ephemeral_chat_surfaces(&mut self) {
        self.turn_queue = scoria::turn_queue::TurnQueue::new();
        self.multi_picker_open = false;
        self.multi_busy = false;
        self.multi_results = None;
        self.mini_chat_open = false;
        self.mini_chat_busy = false;
        self.mini_chat_state = scoria::multi_chat::MiniChatState::default();
    }

    fn run_multi_compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.multi_busy || self.multi_selection.slots.len() < 2 {
            return;
        }
        let prompt = self.composer.read(cx).text().trim().to_string();
        if prompt.is_empty() {
            self.status = "Type a prompt in the composer to compare models.".into();
            return;
        }
        let offered = self.offered_models();
        let providers = match self.shared_providers.lock() {
            Ok(p) => p.clone(),
            Err(_) => return,
        };
        let mut requests = Vec::new();
        for slot in &self.multi_selection.slots {
            if let Some(m) = offered
                .iter()
                .find(|m| m["id"].as_str() == Some(&slot.model))
                && let Some(pid) = m["provider"].as_str()
                && let Some(mut cfg) = providers.get(pid).cloned()
            {
                cfg.model = m["api"]
                    .as_str()
                    .or_else(|| m["id"].as_str())
                    .unwrap_or(&slot.model)
                    .to_owned();
                requests.push(scoria::multi_chat::MultiSlotRequest {
                    slot_id: slot.id.clone(),
                    config: cfg,
                    options: scoria::providers::CompletionOptions::default(),
                });
            }
        }
        if requests.len() < 2 {
            self.status = "Select at least 2 connected models to compare.".into();
            return;
        }
        self.conversation
            .messages
            .push(json!({"role": "user", "content": prompt, "text": prompt}));
        self.composer
            .update(cx, |input, cx| input.clear(window, cx));
        self.multi_busy = true;
        self.multi_picker_open = false;
        let origin_chat = self.active.clone();
        let history = scoria::compaction::history(&self.conversation.messages);
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let res = scoria::multi_chat::run_multi(&requests, &history, "", |_, _| {}, &cancel);
            let _ = tx.send(res);
        });
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(25))
                    .await;
                if let Ok(res) = rx.try_recv() {
                    let _ = this.update(cx, |this, cx| {
                        if this.active == origin_chat {
                            this.multi_busy = false;
                            match res {
                                Ok(entry) => this.multi_results = Some(entry),
                                Err(e) => this.status = e.to_string(),
                            }
                            cx.notify();
                        }
                    });
                    break;
                }
            }
        })
        .detach();
    }

    fn run_multi_fuse(&mut self, cx: &mut Context<Self>) {
        if self.multi_busy {
            return;
        }
        let Some(entry) = self.multi_results.clone() else {
            return;
        };
        let Some(resolved_model) = self.resolved_model() else {
            return;
        };
        let pid = resolved_model["provider"].as_str().unwrap_or("");
        let Some(mut cfg) = self
            .shared_providers
            .lock()
            .ok()
            .and_then(|p| p.get(pid).cloned())
        else {
            return;
        };
        cfg.model = resolved_model["api"]
            .as_str()
            .or_else(|| resolved_model["id"].as_str())
            .unwrap_or("")
            .to_owned();
        let prompt = self
            .conversation
            .messages
            .iter()
            .rev()
            .find(|m| m["role"] == "user")
            .and_then(|m| m["text"].as_str().or_else(|| m["content"].as_str()))
            .unwrap_or("")
            .to_owned();
        self.multi_busy = true;
        let origin_chat = self.active.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let res = scoria::multi_chat::run_fuse(
                &cfg,
                &scoria::providers::CompletionOptions::default(),
                &prompt,
                &entry,
                |_| {},
                &cancel,
            );
            let _ = tx.send(res);
        });
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(25))
                    .await;
                if let Ok(res) = rx.try_recv() {
                    let _ = this.update(cx, |this, cx| {
                        if this.active == origin_chat {
                            this.multi_busy = false;
                            if let Some(entry) = &mut this.multi_results {
                                match res {
                                    Ok(fused) => entry.fused = Some(Box::new(fused)),
                                    Err(e) => this.status = e.to_string(),
                                }
                            }
                            cx.notify();
                        }
                    });
                    break;
                }
            }
        })
        .detach();
    }

    fn send_mini_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mini_chat_busy {
            return;
        }
        let text = self.mini_chat_input.read(cx).text().trim().to_string();
        if text.is_empty() {
            return;
        }
        let Some(resolved_model) = self.resolved_model() else {
            self.status = "Select a model before using Side chat.".into();
            return;
        };
        let pid = resolved_model["provider"].as_str().unwrap_or("");
        let Some(mut cfg) = self
            .shared_providers
            .lock()
            .ok()
            .and_then(|p| p.get(pid).cloned())
        else {
            return;
        };
        cfg.model = resolved_model["api"]
            .as_str()
            .or_else(|| resolved_model["id"].as_str())
            .unwrap_or("")
            .to_owned();
        self.mini_chat_state
            .messages
            .push(json!({"role": "user", "content": text}));
        self.mini_chat_input
            .update(cx, |input, cx| input.clear(window, cx));
        self.mini_chat_busy = true;
        let mut history = self.mini_chat_state.messages.clone();
        let store = self.store.clone();
        let chat_id = self.active.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let thread_history = history.clone();
        std::thread::spawn(move || {
            let res = scoria::providers::complete_with_options(
                &cfg,
                &thread_history,
                "",
                &scoria::providers::CompletionOptions::default(),
                |_| {},
                &cancel,
            );
            let _ = tx.send(res);
        });
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(25))
                    .await;
                if let Ok(res) = rx.try_recv() {
                    let _ = this.update(cx, |this, cx| {
                        if this.active == chat_id {
                            this.mini_chat_busy = false;
                            match res {
                                Ok(val) => {
                                    let reply = val["content"].as_str().unwrap_or("").to_owned();
                                    this.mini_chat_state
                                        .messages
                                        .push(json!({"role": "assistant", "content": reply}));
                                    if let Some(cid) = &chat_id {
                                        let _ = scoria::multi_chat::MiniChatStore::new(
                                            store.clone(),
                                            cid,
                                            None,
                                        )
                                        .save(&this.mini_chat_state);
                                    }
                                }
                                Err(e) => this.status = e.to_string(),
                            }
                            cx.notify();
                        } else if let Ok(val) = res
                            && let Some(cid) = &chat_id
                        {
                            let reply = val["content"].as_str().unwrap_or("").to_owned();
                            history.push(json!({"role": "assistant", "content": reply}));
                            let _ =
                                scoria::multi_chat::MiniChatStore::new(store.clone(), cid, None)
                                    .save(&scoria::multi_chat::MiniChatState {
                                        messages: history,
                                        ..Default::default()
                                    });
                        }
                    });
                    break;
                }
            }
        })
        .detach();
    }

    fn save_provider(&mut self, cx: &mut Context<Self>) {
        self.invalidate_usage();
        if self.read_only {
            return;
        }
        let Some(id) = self.provider_page.clone() else {
            return;
        };
        let address = self.input_text("base_url", cx);
        let api_key = self.input_text("api_key", cx);
        let model = self.input_text("provider_model", cx);
        if !matches!(id.as_str(), "copilot" | "antigravity")
            && !address.starts_with("http://")
            && !address.starts_with("https://")
        {
            self.status = "Server address must start with http:// or https://".into();
            return;
        }
        self.mark_model_credential_changed(&id);
        let no_secret = id == "antigravity"
            || id == "copilot"
                && api_key.trim().is_empty()
                && self
                    .providers
                    .get(&id)
                    .is_none_or(|config| config.kind != "copilot-token");
        if !no_secret {
            self.save_model_credential(id.clone(), api_key.clone(), cx);
        }
        if let Some(config) = self.providers.get_mut(&id) {
            config.base_url = address;
            if id == "copilot" {
                config.kind = if api_key.trim().is_empty() {
                    "copilot"
                } else {
                    "copilot-token"
                }
                .into();
            }
            config.api_key = if id == "antigravity" {
                String::new()
            } else {
                api_key
            };
            config.model = model.clone();
            let mut saved = config.clone();
            saved.api_key.clear();
            match serde_json::to_value(saved)
                .map_err(anyhow::Error::from)
                .and_then(|v| self.store.write(&format!("providers/{id}"), &v))
            {
                Ok(()) => {
                    if let Ok(mut configured) = self.model_picker.configured.lock() {
                        configured.insert(id.clone());
                    }
                    self.status = if no_secret {
                        "Provider saved."
                    } else {
                        "Provider saved. Saving credentials…"
                    }
                    .into();
                }
                Err(error) => self.status = error.to_string(),
            }
        }
        if let Ok(mut providers) = self.shared_providers.lock() {
            *providers = self.providers.clone();
        }
    }
    fn unlock_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.unlocking {
            return;
        }
        let Some(id) = self.password_target.clone() else {
            return;
        };
        let Some(lock) = self
            .library
            .chats
            .iter()
            .find(|c| c.id == id)
            .and_then(|c| c.extra.get("lock"))
            .cloned()
        else {
            return;
        };
        let password = zeroize::Zeroizing::new(self.input_text("password", cx));
        self.inputs["password"].update(cx, |i, cx| i.clear(window, cx));
        self.unlocking = true;
        let store = self.store.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = (|| -> anyhow::Result<_> {
                let salt = lock["salt"]
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("Chat password salt is missing"))?;
                let iterations = lock["iterations"]
                    .as_u64()
                    .unwrap_or(scoria::crypto::ITERATIONS as u64);
                let iterations = u32::try_from(iterations)?;
                let key = scoria::crypto::SecretKey::derive(&password, salt, iterations)?;
                let title = key.open(&serde_json::from_value(lock["title"].clone())?)?["title"]
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("Encrypted chat title is invalid"))?
                    .to_owned();
                let value = store
                    .read(&format!("chats/{id}"))?
                    .unwrap_or_else(|| json!({"messages":[],"tokens":0}));
                let body = if let Some(sealed) = value.get("sealed") {
                    key.open(&serde_json::from_value(sealed.clone())?)?
                } else {
                    value
                };
                let conversation: Conversation = serde_json::from_value(body)?;
                Ok((id, key, title, conversation))
            })()
            .map_err(|e| e.to_string());
            let _ = tx.send(result);
        });
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
                match rx.try_recv() {
                    Ok(result) => {
                        let _ = this.update_in(cx, |this, window, cx| {
                            this.unlocking = false;
                            match result {
                                Ok((id, key, title, conversation)) => {
                                    if this.password_target.as_deref() != Some(id.as_str()) {
                                        return;
                                    }
                                    this.unlocked.insert(id.clone(), (key, title));
                                    let previous = this.current_workspace_id().map(str::to_owned);
                                    this.follow_workspace_record(&id, previous.as_deref());
                                    this.active = Some(id.clone());
                                    this.mark_chat_unread(&id, false);
                                    this.ensure_helper_chat(&id);
                                    this.load_active_settings();
                                    this.refresh_notes_count(cx);
                                    this.conversation = conversation;
                                    this.overlay = None;
                                    this.status.clear();
                                    this.view = this.workspace_mode.state.mode.view().into();
                                    this.restore_workspace_draft(window, cx);
                                    this.password_target = None;
                                    window.focus(&this.composer.read(cx).focus_handle(cx), cx);
                                }
                                Err(e) => this.status = e,
                            };
                            cx.notify();
                        });
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        let _ = this.update(cx, |this, cx| {
                            this.unlocking = false;
                            this.status = "Password check ended unexpectedly.".into();
                            cx.notify();
                        });
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
        })
        .detach();
    }
    fn discover_models(&mut self, cx: &mut Context<Self>) {
        if self.provider_page.as_deref() == Some("antigravity") {
            self.antigravity_command(antigravity_panel::AntigravityCommand::Models, cx);
            return;
        }
        if self.provider_page.as_deref() == Some("chatgpt") {
            self.auth_command(auth_panel::AuthCommand::Models, cx);
            return;
        }
        if self.provider_page.as_deref() == Some("copilot") {
            self.copilot_command(copilot_panel::CopilotCommand::Models, cx);
            return;
        }
        self.save_provider(cx);
        let Some(id) = &self.provider_page else {
            return;
        };
        let Some(config) = self.providers.get(id).cloned() else {
            return;
        };
        self.status = self.t("settings.provider.looking");
        let (tx, rx) = mpsc::channel();
        let provider_id = config.id.clone();
        let generations = self.model_picker.catalogues.clone();
        let generation = Self::begin_catalogue(&generations, &provider_id);
        let requested = config.clone();
        let epoch = usage_panel::credential_epoch();
        std::thread::spawn(move || {
            let _ = tx.send(providers::models(&config).map_err(|error| {
                (
                    error.to_string(),
                    scoria::provider_catalog::CatalogueError::from_error(&error),
                )
            }));
        });
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
                match rx.try_recv() {
                    Ok(result) => {
                        let _ = this.update(cx, |this, cx| {
                            let current = this
                                .shared_providers
                                .lock()
                                .ok()
                                .and_then(|configs| configs.get(&provider_id).cloned());
                            if !Self::catalogue_current(&generations, &provider_id, generation)
                                || usage_panel::credential_epoch() != epoch
                                || !current.is_some_and(|config| {
                                    config.api_key == requested.api_key
                                        && config.base_url == requested.base_url
                                        && config.kind == requested.kind
                                })
                            {
                                return;
                            }
                            match result {
                                Ok(models) => {
                                    this.status = format!("{} models found", models.len());
                                    this.replace_model_catalogue(&provider_id, models);
                                    this.provider_card_catalogue_checked(&provider_id);
                                    this.sync_picker_sections(cx);
                                }
                                Err((error, problem)) => {
                                    this.status = error;
                                    this.provider_card_catalogue_failed(&provider_id, &problem);
                                }
                            };
                            cx.notify();
                        });
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => break,
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
        })
        .detach();
    }
    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.send_prepared(None, window, cx);
    }

    fn send_prepared(
        &mut self,
        resend: Option<scoria::message_edit::Resend>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_prepared_with(resend, false, window, cx);
    }

    fn send_prepared_with(
        &mut self,
        resend: Option<scoria::message_edit::Resend>,
        resume: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let resume = resume && resend.is_none();
        cx.notify();
        if self.quick.deleting || self.protection_changing.load(Ordering::Acquire) {
            return;
        }
        if self.pending_approval.is_some() && !self.busy {
            self.status =
                "Respond to the pending tool approval before sending a new message.".into();
            return;
        }
        if !self.routine_worker
            && self
                .active
                .as_ref()
                .is_some_and(|id| self.routines.chat_busy(id))
        {
            self.status = "Wait for this chat’s routine to finish, or stop it in Routines.".into();
            return;
        }
        if self.read_only {
            self.status="This profile could not be loaded completely. Resolve its data error before sending or saving changes.".into();
            return;
        }
        if self.busy {
            if resume {
                return;
            }
            if resend.is_some() {
                self.status = "Wait for this chat’s reply to finish before regenerating.".into();
                return;
            }
            let queued_text = self.composer.read(cx).text().trim().to_string();
            if !queued_text.is_empty() {
                self.turn_queue.enqueue(
                    queued_text,
                    Vec::new(),
                    chrono::Utc::now().timestamp_millis(),
                );
                self.composer
                    .update(cx, |input, cx| input.clear(window, cx));
                self.status = format!("Queued ({})", self.turn_queue.snapshot().pending);
                return;
            }
            self.cancel.store(true, Ordering::SeqCst);
            self.status = "Stopping…".into();
            return;
        }
        if resume && self.active.is_none() {
            return;
        }
        let text = if resume {
            String::new()
        } else {
            resend
                .as_ref()
                .map(|plan| plan.entry["text"].as_str().unwrap_or_default().to_owned())
                .unwrap_or_else(|| self.composer.read(cx).text().trim().to_string())
        };
        let fork_entry = if resend.is_none() && !resume {
            match self.prepared_fork_prompt(&text) {
                Ok(entry) => entry,
                Err(error) => {
                    self.status = error.to_string();
                    return;
                }
            }
        } else {
            None
        };
        if !resume && resend.is_none() && self.attachments_loading {
            self.status = "Wait for the selected files to finish loading.".into();
            return;
        }
        if !resume
            && resend.is_none()
            && text.is_empty()
            && self.attachments.is_empty()
            && fork_entry.is_none()
        {
            return;
        }
        let Some(resolved_model) = self.resolved_model() else {
            self.status = "Connect a provider and choose an available model before sending.".into();
            self.overlay = Some("models".into());
            return;
        };
        let resolved_provider = resolved_model["provider"].as_str().unwrap_or("");
        let config = match self.shared_providers.lock() {
            Ok(providers) => providers.get(resolved_provider).cloned(),
            Err(_) => {
                self.status = "Provider settings are unavailable.".into();
                return;
            }
        };
        let Some(mut config) = config else {
            self.status = "Connect a provider in Settings first.".into();
            return;
        };
        config.model = resolved_model["api"]
            .as_str()
            .or_else(|| resolved_model["id"].as_str())
            .unwrap_or("")
            .into();
        if config.id == "chatgpt" {
            config.base_url = "https://chatgpt.com/backend-api/codex".into();
        }
        if self.active.as_ref().is_some_and(|id| {
            self.library
                .chats
                .iter()
                .any(|c| &c.id == id && c.extra.contains_key("lock"))
                && !self.unlocked.contains_key(id)
        }) {
            self.status = "Unlock this chat before sending.".into();
            return;
        }
        if config.id == "fixture" {
            self.status = "Visual fixtures do not make provider requests.".into();
            return;
        }
        if let Err(error) =
            scoria::message_edit::ensure_api_key(&config.id, &config.kind, &config.api_key)
        {
            self.status = error.to_string();
            return;
        }
        if config.model.is_empty() {
            self.settings = Some("providers".into());
            self.status = "Choose a provider and model before sending.".into();
            return;
        }
        if !matches!(config.id.as_str(), "chatgpt" | "copilot" | "antigravity")
            && let Err(error) = providers::validate_api_config(&config)
        {
            self.status = error.to_string();
            return;
        }
        let submitted_draft =
            (!resume && resend.is_none() && !self.temporary_chat() && self.owns_workspace_draft())
                .then(|| self.draft_slot());
        if !resume && let Err(error) = self.save_workspace_draft(cx) {
            self.status = error.to_string();
            return;
        }
        if self.active.is_none() && !resume {
            let folder = scoria::workspace_mode::new_folder(
                self.workspace_mode.state.mode,
                self.temporary,
                &self.prefs.workspace,
            )
            .to_owned();
            self.active = Some(self.library.create(
                if text.is_empty() {
                    &self.attachments[0].name
                } else {
                    &text
                },
                self.temporary,
                &folder,
            ));
            if let Some(chat) = self
                .library
                .chats
                .iter_mut()
                .find(|chat| Some(&chat.id) == self.active.as_ref())
            {
                if let Some(kind) = self.workspace_mode.state.mode.new_kind() {
                    chat.extra.insert("kind".into(), json!(kind));
                }
                if self.temporary {
                    chat.extra.insert("memoryOff".into(), json!(true));
                }
            }
            if self.quick.is_quick
                && let Some(chat) = self
                    .library
                    .chats
                    .iter_mut()
                    .find(|chat| Some(&chat.id) == self.active.as_ref())
            {
                chat.extra.insert("quick".into(), json!(true));
            }
        }
        let plain_mode = self.plain_chat() && config.id != "antigravity";
        let agent_mode = !self.plain_chat() && config.id != "antigravity";
        let workspace = self
            .active
            .as_ref()
            .and_then(|id| self.library.chats.iter().find(|c| &c.id == id))
            .map(|chat| {
                let folder = PathBuf::from(&chat.folder);
                if let Some(space) = &chat.space {
                    folder.join(space)
                } else {
                    folder
                }
            })
            .unwrap_or_default();
        if (agent_mode || config.id == "antigravity")
            && let Err(error) = std::fs::create_dir_all(&workspace)
        {
            self.status = format!("Cannot create chat workspace: {error}");
            return;
        }
        self.sync_permission_mode();
        self.refresh_permission_grants();
        self.pull_mcp_cache();
        let mut scope = scoria::agent::AgentContext {
            plans: None,
            questions: None,
            quiet: self.routine_worker,
            compaction: None,
            rules: None,
            cwd: workspace,
            project: self
                .active
                .as_ref()
                .and_then(|id| self.library.chats.iter().find(|chat| &chat.id == id))
                .is_some_and(|chat| chat.space.is_none()),
            private_root: self.profile.clone(),
            permission_mode: self.permission_mode.clone(),
            permission_grants: self.permission_grants.clone(),
            mcp: self.mcp.clients.clone(),
            skills: Some(self.skills.service.clone()),
            routines: self.active.as_ref().and_then(|id| {
                self.library
                    .chats
                    .iter()
                    .find(|chat| &chat.id == id)
                    .filter(|chat| !chat.temporary && !chat.extra.contains_key("lock"))
                    .and_then(|_| self.routines.service.clone())
                    .map(|service| scoria::agent::RoutineContext {
                        service,
                        chat: id.clone(),
                        effort: self.pane_effort.clone(),
                    })
            }),
            helpers: None,
        };
        if resume {
            // Internal continuation: helper reports are injected by the agent
            // loop as a native note, with no visible user message.
        } else if let Some(resend) = &resend {
            if let Err(error) = resend.apply(&mut self.conversation.messages) {
                self.status = error.to_string();
                return;
            }
            self.conversation.tokens = scoria::compaction::estimate(&scoria::compaction::history(
                &self.conversation.messages,
            ));
            self.conversation.messages[resend.at]["nativeAttachmentAgent"] = json!(agent_mode);
            self.cancel_message_edit_at(resend.at, window, cx);
        } else {
            let mut entry = fork_entry.unwrap_or_else(||json!({"role":"user","text":text,"content":text,"attachments":self.attachments,"nativeAttachmentAgent":agent_mode}));
            if self.routine_worker
                && let Some(pill) = self.pending_routine_entry.take()
            {
                entry["routine"] = pill["routine"].clone();
                entry["at"] = pill["at"].clone();
            }
            self.conversation.messages.push(entry);
            self.clear_attachments();
        }
        // Source Chat.send persists modelOf(conv), including its unavailable-model
        // fallback. Keep the global preference unchanged, but give this chat the
        // effective canonical choice before its first and subsequent saves.
        self.pane_model = resolved_model["id"].as_str().unwrap_or("").into();
        self.pane_provider = config.id.clone();
        let messages = self.conversation.messages.clone();
        self.conversation
            .messages
            .push(json!({"role":"assistant","text":"","content":""}));
        if resend.is_none() && !resume {
            self.composer
                .update(cx, |input, cx| input.clear(window, cx));
        }
        self.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.cancel.clone();
        let ui_turn = cancel.clone();
        if agent_mode && !self.routine_worker && !self.read_only {
            scope.plans = self.plan_context();
        }
        let canonical_model = resolved_model["id"]
            .as_str()
            .unwrap_or(&config.model)
            .to_owned();
        let compaction_rules = match self.compaction_rules(cancel.clone(), cx) {
            Ok(rules) => rules,
            Err(error) => {
                self.status = error.to_string();
                return;
            }
        };
        if agent_mode
            && !self.read_only
            && let (Some(app), Some(chat)) = (
                cx.try_global::<crate::rule_app::RuleApp>(),
                self.active.as_ref(),
            )
        {
            let mut context = scoria::agent::RuleContext::new(
                app.runtime.clone(),
                chat.clone(),
                self.prefs.language.clone(),
                cancel.clone(),
            );
            context.eligible = true;
            context.model = Some(canonical_model.clone());
            context.pending_notes = self
                .pending_rule_notes
                .entry(chat.clone())
                .or_default()
                .clone();
            if self
                .library
                .chats
                .iter()
                .find(|entry| &entry.id == chat)
                .and_then(|entry| entry.extra.get("forkOf"))
                .is_some_and(scoria::localization::js_truthy)
            {
                context.source = "fork".into();
            }
            scope.rules = Some(context);
        }
        let ui_mode = self.permission_mode.clone();
        let ui_grants = self.permission_grants.clone();
        let ui_chat = self.active.clone();
        let memory_off = scoria::workspace_mode::memory_off(
            self.active
                .as_ref()
                .and_then(|id| self.library.chats.iter().find(|chat| &chat.id == id))
                .and_then(|chat| chat.extra.get("memoryOff")),
        );
        let note_events: Arc<Mutex<Vec<scoria::agent::PlainNoteEvent>>> =
            Arc::new(Mutex::new(Vec::new()));
        let memory = scoria::memory::Memory::load(&self.store).unwrap_or_default();
        let plain_context = if plain_mode {
            let active_chat = self
                .active
                .as_ref()
                .and_then(|id| self.library.chats.iter().find(|chat| &chat.id == id));
            let locked = active_chat.is_some_and(|chat| chat.extra.contains_key("lock"));
            let mut plain =
                scoria::agent::PlainContext::new(self.active.clone().unwrap_or_default());
            plain.tools = resolved_model.get("tools").and_then(Value::as_bool) != Some(false);
            plain.notepad = self.active.is_some() && !self.temporary_chat();
            plain.calendar = !self.read_only;
            plain.memory_on = memory.on;
            plain.memory_off = self.temporary_chat() || memory_off;
            plain.memory_locked = locked;
            plain.protected = locked;
            plain.chat_key = self
                .active
                .as_ref()
                .and_then(|id| self.unlocked.get(id))
                .map(|(key, _)| key.clone());
            plain.locale = self.prefs.language.clone();
            plain.note_events = Some(note_events.clone());
            Some(plain)
        } else {
            None
        };
        let mut system = if let Some(plain) = &plain_context {
            let tools = plain.tools;
            scoria::agent::plain_tools::system_prompt(
                tools,
                tools && plain.notepad,
                tools && scope.routines.is_some(),
                tools && plain.calendar,
                tools && plain.memory_on,
            )
        } else {
            String::new()
        };
        if plain_context.is_none() {
            if scoria::workspace_mode::memory_enabled(memory.on, self.temporary_chat(), memory_off)
                && !memory.items.is_empty()
            {
                system.push_str("\n\nMemory:\n");
                system.push_str(&memory.lines());
            }
            if !self.prefs.rules.is_empty() {
                system.push_str("\n\nRules:\n");
                system.push_str(&self.prefs.rules.join("\n"));
            }
        }
        let (tx, rx) = mpsc::channel();
        // Native question bridge: retained by this existing model worker.
        if agent_mode && !self.routine_worker && !self.read_only {
            let question_tx = tx.clone();
            let owner = cancel.clone();
            scope.questions = Some(Arc::new(move |request| {
                let (reply, answer) = mpsc::channel();
                if request.cancel.load(Ordering::Acquire) || owner.load(Ordering::Acquire) {
                    return Ok(scoria::agent::QuestionReply::Interrupted(
                        scoria::ask_user::error("cancelled").unwrap().into(),
                    ));
                }
                if question_tx
                    .send(StreamEvent::Question(request.questions, reply))
                    .is_err()
                {
                    return Ok(scoria::agent::QuestionReply::Interrupted(
                        scoria::ask_user::error("side").unwrap().into(),
                    ));
                }
                loop {
                    if request.cancel.load(Ordering::Acquire) || owner.load(Ordering::Acquire) {
                        return Ok(scoria::agent::QuestionReply::Interrupted(
                            scoria::ask_user::error("cancelled").unwrap().into(),
                        ));
                    }
                    match answer.recv_timeout(Duration::from_millis(20)) {
                        Ok(reply) => return Ok(reply),
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            return Ok(scoria::agent::QuestionReply::Interrupted(
                                scoria::ask_user::error("side").unwrap().into(),
                            ));
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                }
            }));
        }
        // End native question bridge.
        self.busy = true;
        self.status.clear();
        match self.persist_checked() {
            Ok(()) => {
                if let Some(id) = submitted_draft {
                    if let Err(error) = self.finish_fork_prompt(&id) {
                        self.status =
                            format!("Question saved, but fork draft cleanup failed: {error}");
                    } else {
                        self.clear_submitted_draft(&id);
                    }
                }
            }
            Err(error) => self.status = error.to_string(),
        }
        let model_metadata = Some(&resolved_model);
        let stale_tx = tx.clone();
        let stale_provider = config.id.clone();
        let completion = providers::CompletionOptions {
            served_stale: matches!(config.id.as_str(), "local" | "custom" | "basalt").then(|| {
                scoria::served_inference::ModelsStale::new(move || {
                    let _ = stale_tx.send(StreamEvent::ModelsStale(stale_provider.clone()));
                })
            }),
            session: self.active.clone().unwrap_or_default(),
            window: Some(scoria::model_catalog::window_tokens(
                std::slice::from_ref(&resolved_model),
                resolved_model["id"].as_str().unwrap_or(""),
            )),
            route: model_metadata.and_then(|model| model.get("route")).cloned(),
            usage: Some(scoria::usage::Usage(self.store.clone())),
            usage_name: model_metadata
                .and_then(|model| model["name"].as_str())
                .map(str::to_owned),
            antigravity_context: (config.id == "antigravity").then(|| {
                let chat = self
                    .active
                    .as_ref()
                    .and_then(|id| self.library.chats.iter().find(|chat| &chat.id == id));
                scoria::antigravity::SessionContext {
                    key: format!(
                        "{}:{}",
                        self.profile.display(),
                        self.active.as_deref().unwrap_or("")
                    ),
                    cwd: scope.cwd.clone(),
                    mode: self.pane_mode.clone(),
                    temporary: self.temporary,
                    saved: chat.map(|chat| json!(chat.extra)).unwrap_or_default(),
                    mcp_servers: self.mcp.acp_servers(),
                    additional_directories: Vec::new(),
                }
            }),
            antigravity_progress: (config.id == "antigravity").then(|| {
                let tx = tx.clone();
                scoria::antigravity::Progress(Arc::new(move |event| {
                    let _ = tx.send(StreamEvent::Harness(event));
                }))
            }),
            copilot_session: (config.id == "copilot")
                .then(|| scoria::copilot::Turn::with_cancel(cancel.clone())),
            effort: if matches!(config.id.as_str(), "openai" | "chatgpt")
                || config.kind == "responses"
                || model_metadata.is_some_and(|model| model["efforts"].is_array())
            {
                Some(self.pane_effort.clone())
            } else {
                None
            },
            ultra_effort: model_metadata
                .and_then(|model| model["ultraEffort"].as_str())
                .map(str::to_owned),
            fast: model_metadata.is_some_and(|model| model["fast"] == true),
            speed: Some(self.pane_speed.clone()),
            vision: model_metadata.and_then(|model| model["vision"].as_bool()),
            thinking: model_metadata
                .and_then(|model| model["thinking"].as_str())
                .map(str::to_owned),
            output_limit: model_metadata
                .and_then(|model| model["output"].as_u64())
                .and_then(|value| u32::try_from(value).ok()),
            fast_beta: model_metadata
                .and_then(|model| model["fastBeta"].as_str())
                .map(str::to_owned),
            ..Default::default()
        };
        let auth = self.auth.service.clone();
        let user_context = self.user_context.service.clone();
        let economy = self.economy_plan();
        let window_size = scoria::model_catalog::window_tokens(
            std::slice::from_ref(&resolved_model),
            resolved_model["id"].as_str().unwrap_or(""),
        );
        let output_size = model_metadata
            .and_then(|model| model["output"].as_u64())
            .unwrap_or(0);
        if agent_mode && !self.quick.is_quick {
            scope.helpers = self.bind_helpers(&scope, &config, &system, &completion, !resume);
        }
        let agent_extras = if agent_mode {
            let browser = self
                .browser
                .manager
                .lock()
                .ok()
                .and_then(|guard| guard.clone())
                .map(|b| {
                    scoria::browser_agent::BrowserAgentSession::with_takeover(
                        b,
                        self.browser.session.clone(),
                        self.browser.takeover.clone(),
                    )
                });
            let record = self.active.as_ref().map(|chat_id| {
                scoria::fact_keeper::RecordStore::new(self.store.clone(), chat_id, None)
            });
            let openai_key = self
                .providers
                .get("openai")
                .map(|p| p.api_key.clone())
                .filter(|k| !k.is_empty());
            let memory_on = self
                .store
                .read("memory-on")
                .ok()
                .flatten()
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let desk_actor = self.active.as_ref().and_then(|chat_id| {
                let title = self
                    .library
                    .chats
                    .iter()
                    .find(|c| &c.id == chat_id)
                    .map(|c| c.title.clone())
                    .unwrap_or_else(|| "Chat".to_owned());
                self.desk
                    .enter(scoria::desk::Brief {
                        chat: chat_id.clone(),
                        helper: None,
                        title,
                        task: String::new(),
                        cwd: scope.cwd.to_string_lossy().into_owned(),
                    })
                    .ok()
            });
            scoria::agent::AgentExtras {
                browser,
                record,
                memory: Some(self.store.clone()),
                memory_on,
                openai_key,
                media_endpoints: scoria::agent_extra_tools::MediaEndpoints::default(),
                queue: Some(self.turn_queue.clone()),
                desk_actor,
            }
        } else {
            scoria::agent::AgentExtras::default()
        };
        std::thread::spawn(move || {
            let mut messages = messages;
            let mut system = system;
            let mut completion = completion;
            let preparation = if plain_context.is_some() {
                // Source plain Chat has no skills, skill catalog or `/skill`
                // instructions even when the mention names an installed skill.
                Ok(false)
            } else if let Some(skills) = &scope.skills {
                skills.prepare_turn(
                    &mut messages,
                    &mut system,
                    if agent_mode { Some(&scope.cwd) } else { None },
                    agent_mode,
                )
            } else {
                Ok(false)
            };
            let result = preparation
                .and_then(|changed| {
                    let context = Arc::new(user_context.snapshot()?);
                    let own = context.prompt();
                    if !own.is_empty() {
                        system = format!("{own}\n\n{system}");
                    }
                    if let Some(rules) = &mut scope.rules {
                        rules.effort = completion.effort.clone().map(Value::String);
                        rules.prompt = Some(crate::rule_app::prompt_with_auth(
                            config.clone(),
                            completion.clone(),
                            auth.clone(),
                        ));
                    }
                    let mut prompted_originals = messages.clone();
                    let mut prompt_error = None;
                    scoria::agent::prepare_rule_prompt(
                        &mut messages,
                        &canonical_model,
                        &scope,
                        |event| {
                            let event = match event {
                                scoria::agent::AgentEvent::Rule { event, outcome } => {
                                    Some(StreamEvent::Rule(event, outcome))
                                }
                                scoria::agent::AgentEvent::RulePrompt { note, blocked } => {
                                    match scoria::agent::apply_rule_prompt(
                                        &mut prompted_originals,
                                        &note,
                                        blocked,
                                    ) {
                                        Ok(_) => Some(StreamEvent::Checkpoint(
                                            prompted_originals.clone(),
                                        )),
                                        Err(error) => {
                                            prompt_error = Some(error);
                                            cancel.store(true, Ordering::Release);
                                            None
                                        }
                                    }
                                }
                                _ => None,
                            };
                            if let Some(event) = event {
                                let _ = tx.send(event);
                            }
                        },
                    )?;
                    if let Some(error) = prompt_error {
                        return Err(error);
                    }
                    if let Some(rules) = &mut scope.rules {
                        rules.prompt_prepared = true;
                    }
                    let plan = economy
                        .as_ref()
                        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
                    if !plan.0.manual && plan.0.limit > 0 {
                        let estimate = scoria::compaction::estimate(
                            &context.with_pictures(&scoria::compaction::history(&messages)),
                        ) + (system.encode_utf16().count() as f64 / 3.2).ceil()
                            as u64;
                        let at = rule_compaction::insertion(&messages);
                        if estimate >= plan.0.limit && at > 0 {
                            let prepared = compaction_rules.summarize(
                                config.clone(),
                                messages.clone(),
                                window_size,
                                output_size,
                                plan.1,
                                completion.clone(),
                                auth.clone(),
                                "auto",
                            )?;
                            let (accepted, answer) = mpsc::channel();
                            tx.send(StreamEvent::Compact(Box::new(prepared), accepted))
                                .map_err(|_| anyhow::anyhow!("Compaction owner closed"))?;
                            loop {
                                anyhow::ensure!(
                                    !cancel.load(Ordering::Acquire),
                                    "Compaction cancelled"
                                );
                                match answer.recv_timeout(Duration::from_millis(20)) {
                                    Ok(result) => {
                                        messages = result.map_err(anyhow::Error::msg)?;
                                        break;
                                    }
                                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                                    Err(mpsc::RecvTimeoutError::Disconnected) => anyhow::bail!(
                                        "Compaction owner closed before saving the summary"
                                    ),
                                }
                            }
                        }
                    }
                    if config.id == "chatgpt" {
                        let auth = auth
                            .as_ref()
                            .ok_or_else(|| anyhow::anyhow!("ChatGPT sign-in is unavailable"))?;
                        completion.account =
                            Some(auth.credentials(&cancel)?.responses_credentials());
                    }
                    plan_panel::prepare_reader(
                        &mut scope,
                        &config,
                        &completion,
                        &messages,
                        cancel.clone(),
                    )?;
                    if changed {
                        let _ = tx.send(StreamEvent::Checkpoint(messages.clone()));
                    }
                    let wire = context.with_pictures(&scoria::compaction::history(&messages));
                    let wire_len = wire.len();
                    let originals = Arc::new(messages.clone());
                    let mut ruled_originals = messages.clone();
                    if (agent_mode || plain_mode) && !plan.0.manual && plan.0.limit > 0 {
                        scope.compaction = Some(scoria::agent::CompactionPolicy {
                            originals: originals.clone(),
                            user_context: Some(context.clone()),
                            limit: plan.0.limit,
                            window: window_size,
                            output: output_size,
                            level: plan.1,
                        });
                    }
                    if agent_mode {
                        let mut result = scoria::agent::run_with_extras(
                            &config,
                            &wire,
                            &system,
                            &scope,
                            &completion,
                            &agent_extras,
                            |event| {
                                let event = match event {
                                    scoria::agent::AgentEvent::Delta(text) => {
                                        StreamEvent::Delta(text)
                                    }
                                    scoria::agent::AgentEvent::Rule { event, outcome } => {
                                        StreamEvent::Rule(event, outcome)
                                    }
                                    scoria::agent::AgentEvent::RulePrompt { note, blocked } => {
                                        match scoria::agent::apply_rule_prompt(
                                            &mut ruled_originals,
                                            &note,
                                            blocked,
                                        ) {
                                            Ok(_) => {
                                                StreamEvent::Checkpoint(ruled_originals.clone())
                                            }
                                            Err(error) => {
                                                cancel.store(true, Ordering::Release);
                                                StreamEvent::Finished(Err(error.to_string()))
                                            }
                                        }
                                    }
                                    scoria::agent::AgentEvent::Checkpoint(messages) => {
                                        StreamEvent::Checkpoint(scoria::compaction::append_steps(
                                            &ruled_originals,
                                            &messages,
                                            wire_len,
                                        ))
                                    }
                                    scoria::agent::AgentEvent::Approval {
                                        name,
                                        arguments,
                                        cwd,
                                        annotations,
                                        about,
                                        reply,
                                    } => StreamEvent::Approval(
                                        name,
                                        arguments,
                                        cwd,
                                        annotations,
                                        about,
                                        reply,
                                    ),
                                };
                                let _ = tx.send(event);
                            },
                            &cancel,
                        )?;
                        if let Some(history) = result["messages"].as_array() {
                            result["messages"] = json!(scoria::compaction::append_steps(
                                &ruled_originals,
                                history,
                                wire_len
                            ));
                        }
                        Ok(result)
                    } else if let Some(plain) = plain_context.as_ref() {
                        let mut result = scoria::agent::run_plain_with_options(
                            &config,
                            &wire,
                            &system,
                            &scope,
                            plain,
                            &completion,
                            |event| {
                                let event = match event {
                                    scoria::agent::AgentEvent::Delta(text) => {
                                        StreamEvent::Delta(text)
                                    }
                                    scoria::agent::AgentEvent::Checkpoint(messages) => {
                                        StreamEvent::Checkpoint(scoria::compaction::append_steps(
                                            &ruled_originals,
                                            &messages,
                                            wire_len,
                                        ))
                                    }
                                    scoria::agent::AgentEvent::Approval {
                                        name,
                                        arguments,
                                        cwd,
                                        annotations,
                                        about,
                                        reply,
                                    } => StreamEvent::Approval(
                                        name,
                                        arguments,
                                        cwd,
                                        annotations,
                                        about,
                                        reply,
                                    ),
                                    _ => return,
                                };
                                let _ = tx.send(event);
                            },
                            &cancel,
                        )?;
                        if let Some(history) = result["messages"].as_array() {
                            result["messages"] = json!(scoria::compaction::append_steps(
                                &ruled_originals,
                                history,
                                wire_len
                            ));
                        }
                        Ok(result)
                    } else {
                        providers::complete_with_options(
                            &config,
                            &wire,
                            &system,
                            &completion,
                            |delta| {
                                let _ = tx.send(StreamEvent::Delta(delta));
                            },
                            &cancel,
                        )
                    }
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(StreamEvent::Finished(result));
        });
        let ui_note_events = note_events;
        cx.spawn_in(window,async move |this,cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(25)).await;
                let mut done = false;
                let result = this.update_in(cx, |this,window,cx| {
                    let active_turn = !this.read_only
                        && this.active == ui_chat
                        && Arc::ptr_eq(&this.cancel, &ui_turn);
                    let mut parked_turn = if !active_turn && !this.read_only {
                        ui_chat.as_ref().and_then(|chat| {
                            this.parked
                                .remove(chat)
                                .filter(|turn| Arc::ptr_eq(&turn.cancel, &ui_turn))
                        })
                    } else {
                        None
                    };
                    if !active_turn && parked_turn.is_none() {
                        ui_turn.store(true,Ordering::Release);
                        if this.pending_approval.as_ref().is_some_and(|pending|Arc::ptr_eq(&pending.owner,&ui_turn)){this.answer_approval(None,false);}
                        this.cancel_ask_for_owner(&ui_turn,scoria::ask_user::error("cancelled").unwrap(),cx);
                        if Arc::ptr_eq(&this.cancel,&ui_turn){this.busy=false;}
                        done=true;return;
                    }
                    let chat = ui_chat.clone().unwrap_or_default();
                    let mut finished_parked = false;
                    loop {
                        let event=match rx.try_recv(){
                            Ok(event)=>event,
                            Err(mpsc::TryRecvError::Empty)=>break,
                            Err(mpsc::TryRecvError::Disconnected)=>{
                                if !done{
                                    if let Some(turn)=parked_turn.as_mut(){
                                        turn.status="The model worker ended without completing the reply.".into();
                                        this.background_status.insert(chat.clone(),turn.status.clone());
                                        let temporary=turn.temporary || this.library.chats.iter().any(|c|c.id==chat&&c.temporary);
                                        if !temporary { this.set_chat_unread(&chat,true); }
                                        this.save_parked_conversation(&chat,&turn.conversation);
                                        finished_parked=true;
                                    } else {
                                        this.busy=false;this.pending_approval=None;this.status="The model worker ended without completing the reply.".into();this.persist();
                                    }
                                }
                                done=true;break;
                            }
                        };
                        if let Some(turn)=parked_turn.as_mut(){
                            match event {
                                StreamEvent::Question(questions,reply)=>{
                                    if ui_turn.load(Ordering::Acquire) {
                                        let _=reply.send(scoria::agent::QuestionReply::Interrupted(scoria::ask_user::error("cancelled").unwrap().into()));
                                    } else if !ask_panel::valid_questions(&questions) {
                                        let _=reply.send(scoria::agent::QuestionReply::Interrupted(scoria::ask_user::error("side").unwrap().into()));
                                    } else {
                                        if let Some(old)=turn.pending_question.take() {
                                            let _=old.reply.send(scoria::agent::QuestionReply::Interrupted(scoria::ask_user::error("cancelled").unwrap().into()));
                                        }
                                        let text=this.t("notify.asks").replace("{text}",&questions[0].question);
                                        turn.pending_question=Some(ask_panel::ParkedQuestion::new(questions,reply,ui_turn.clone()));
                                        this.mark_chat_unread(&chat,true);
                                        this.notify_parked_chat(&chat,&text,window,cx);
                                    }
                                }
                                StreamEvent::Rule(event,outcome)=>{
                                    let lines=crate::rule_app::activity(&event,&outcome,|key,params|{
                                        let mut text=this.t(key);
                                        for(key,value)in params.as_object().into_iter().flatten(){text=text.replace(&format!("{{{key}}}"),&scoria::rules::editor::display(value));}text
                                    });
                                    if let Some(at)=turn.conversation.messages.iter().rposition(|m|m["role"]=="assistant"){
                                        let notes=this.rule_notes.entry((chat.clone(),at)).or_default();
                                        for line in lines{if !notes.contains(&line){notes.push(line)}}
                                    }
                                }
                                StreamEvent::ModelsStale(provider)=>{if !ui_turn.load(Ordering::Acquire){this.refresh_served_catalogue(&provider,cx);}},
                                StreamEvent::Approval(name,args,cwd,annotations,about,reply)=>{
                                    if ui_turn.load(Ordering::Acquire) {let _=reply.send(false);continue;}
                                    let first=turn.pending_approval.is_none();
                                    let text=first.then(||this.t("notify.approve").replace("{text}",&this.approval_title(&name,&args,&about)));
                                    let always_rule=if about.get("rule").is_none()&&ui_mode.get()==scoria::permissions::Mode::Ask {scoria::permissions::approval::rule(scoria::permissions::Platform::native(),scoria::permissions::native_name(&name),&args,&cwd.to_string_lossy())}else{None};
                                    turn.pending_approval=Some(permission_panel::PendingApproval{id:uuid::Uuid::new_v4(),name,arguments:args,cwd,annotations,about,grants:ui_grants.clone(),saving:false,save_cancel:Arc::new(AtomicBool::new(false)),always_rule,reply,owner:ui_turn.clone(),mode:ui_mode.clone()});
                                    if let Some(text)=text { this.notify_parked_chat(&chat,&text,window,cx); }
                                }
                                StreamEvent::Compact(prepared,reply)=>{
                                    let prepared=*prepared;
                                    let unchanged=prepared.originals().to_vec();
                                    let before=turn.conversation.clone();
                                    let current=before.messages.clone();
                                    let mut committed=before.clone();
                                    let library=this.library.clone();
                                    let store=this.store.clone();
                                    let chat_key=chat.clone();
                                    let unlocked_key=this.unlocked.get(&chat).map(|(key,_)|key.clone());
                                    let locked=this.library.chats.iter().any(|c|c.id==chat&&c.extra.contains_key("lock"));
                                    let temporary=turn.temporary || this.library.chats.iter().any(|c|c.id==chat&&c.temporary);
                                    let result=prepared.commit(&current,|messages|{
                                        committed.messages=messages;
                                        committed.tokens=scoria::compaction::estimate(&scoria::compaction::history(&committed.messages));
                                        if temporary { return Ok(()); }
                                        if locked {
                                            let key=unlocked_key.as_ref().ok_or_else(||anyhow::anyhow!("Chat is locked"))?;
                                            let value=serde_json::to_value(&committed)?;
                                            let sealed=key.seal(&value)?;
                                            store.write(&format!("chats/{chat_key}"),&json!({"version":1,"sealed":sealed}))
                                        } else {
                                            library.save_conversation(&store,&chat_key,&committed)
                                        }
                                    });
                                    let result=match result{
                                        Ok(true)=>{turn.conversation=committed;Ok(turn.conversation.messages.clone())},
                                        Ok(false)=>{turn.conversation=before;Ok(unchanged)},
                                        Err(error)=>{turn.conversation=before;Err(error.to_string())},
                                    };
                                    let _=reply.send(result);
                                }
                                StreamEvent::Checkpoint(messages)=>{
                                    turn.conversation.messages=messages;
                                    this.save_parked_conversation(&chat,&turn.conversation);
                                }
                                StreamEvent::Harness(event)=>{
                                    if event["type"].as_str()==Some("reasoning")
                                        && let Some(message)=turn.conversation.messages.last_mut(){
                                            let mut reasoning=message["reasoning"].as_str().unwrap_or_default().to_owned();
                                            reasoning.push_str(event["delta"].as_str().unwrap_or(""));
                                            message["reasoning"]=json!(reasoning);
                                        }
                                }
                                StreamEvent::Delta(text)=>if let Some(message)=turn.conversation.messages.last_mut(){
                                    if message["role"]!="assistant"{turn.conversation.messages.push(json!({"role":"assistant","content":text.clone(),"text":text}));continue;}
                                    let mut content=message["content"].as_str().unwrap_or_default().to_owned();content.push_str(&text);
                                    message["content"]=content.clone().into();message["text"]=content.into();
                                },
                                StreamEvent::Finished(result)=>{
                                    done=true;finished_parked=true;
                                    let temporary=turn.temporary || this.library.chats.iter().any(|c|c.id==chat&&c.temporary);
                                    match result {
                                        Ok(value)=>{
                                            if let Some(messages)=value["messages"].as_array(){turn.conversation.messages=messages.clone();}
                                            if value["nativeRuleStop"].is_string() && turn.conversation.messages.last().is_none_or(|message|message["role"]!="assistant"){
                                                turn.conversation.messages.push(json!({"role":"assistant","content":"","text":""}));
                                            }
                                            if let Some(message)=turn.conversation.messages.last_mut(){
                                                if let Some(content)=value["content"].as_str(){message["content"]=content.into();message["text"]=content.into();}
                                                message["usage"]=value["usage"].clone();
                                                message["reasoning"]=value["reasoning"].clone();
                                                message["native"]=value["native"].clone();
                                                if let Some(reason)=value["nativeRuleStop"].as_str(){message["nativeRuleStop"]=json!(reason);}
                                                message["images"]=value["images"].clone();
                                            }
                                            if let Some(entry)=this.library.chats.iter_mut().find(|entry|entry.id==chat){
                                                for name in ["agySessionId","agyHash","agyCount","agySystemHash"]{if let Some(value)=value.get(name){entry.extra.insert(name.into(),value.clone());}}
                                            }
                                            if let Some(used)=value["contextUsed"].as_u64(){turn.conversation.tokens=used;}
                                            if !temporary && let Some(images)=value["images"].as_array().filter(|images|!images.is_empty()){
                                                let mut blocks=vec![json!({"type":"text","text":"This message comes from the app, not from the user: the pictures your last tool calls returned, in order."})];
                                                for image in images{blocks.push(json!({"type":"text","text":image["label"].as_str().unwrap_or("")}));blocks.push(json!({"type":"image_url","image_url":{"url":image["url"]}}));}
                                                turn.conversation.messages.push(json!({"role":"user","content":blocks,"nativeGeneratedImages":images}));
                                            }
                                            apply_plain_events(&mut turn.conversation.messages, &ui_note_events);
                                            if let Some(tokens)=value["usage"]["total_tokens"].as_u64(){turn.conversation.tokens+=tokens;}
                                            let status=value["nativeUsageError"].as_str().map(|error|format!("Usage could not be saved: {error}")).unwrap_or_default();
                                            this.background_status.insert(chat.clone(),status);
                                            let text=value["content"].as_str().unwrap_or_default().trim().to_owned();
                                            let rule_stop=value["nativeRuleStop"].is_string();
                                            if !temporary { this.set_chat_unread(&chat,true); }
                                            this.save_parked_conversation(&chat,&turn.conversation);
                                            if Self::parked_reply_should_notify(&text,rule_stop) {
                                                this.notify_parked_chat(&chat,&text,window,cx);
                                            }
                                        }
                                        Err(error)=>{
                                            this.background_status.insert(chat.clone(),error);
                                            apply_plain_events(&mut turn.conversation.messages, &ui_note_events);
                                            if !temporary { this.set_chat_unread(&chat,true); }
                                            this.save_parked_conversation(&chat,&turn.conversation);
                                        }
                                    }
                                }
                            }
                            continue;
                        }
                        match event {
                            StreamEvent::Question(questions,reply)=>this.accept_question(questions,reply,ui_turn.clone(),window,cx),
                            StreamEvent::Rule(event,outcome)=>{
                                let lines=crate::rule_app::activity(&event,&outcome,|key,params|{
                                    let mut text=this.t(key);
                                    for(key,value)in params.as_object().into_iter().flatten(){text=text.replace(&format!("{{{key}}}"),&scoria::rules::editor::display(value));}text
                                });
                                if let (Some(chat),Some(at))=(this.active.clone(),this.conversation.messages.iter().rposition(|m|m["role"]=="assistant")){
                                    let notes=this.rule_notes.entry((chat,at)).or_default();
                                    for line in lines{if !notes.contains(&line){notes.push(line)}}
                                }
                            },
                            StreamEvent::ModelsStale(provider)=>{if !ui_turn.load(Ordering::Acquire){this.refresh_served_catalogue(&provider,cx);}},
                            StreamEvent::Approval(name,args,cwd,annotations,about,reply)=>{
                                if ui_turn.load(Ordering::Acquire) {let _=reply.send(false);continue;}
                                let text=this.t("notify.approve").replace("{text}",&this.approval_title(&name,&args,&about));
                                this.approval_error=None;
                                let always_rule=if about.get("rule").is_none()&&ui_mode.get()==scoria::permissions::Mode::Ask {scoria::permissions::approval::rule(scoria::permissions::Platform::native(),scoria::permissions::native_name(&name),&args,&cwd.to_string_lossy())}else{None};
                                this.pending_approval=Some(permission_panel::PendingApproval{id:uuid::Uuid::new_v4(),name,arguments:args,cwd,annotations,about,grants:ui_grants.clone(),saving:false,save_cancel:Arc::new(AtomicBool::new(false)),always_rule,reply,owner:ui_turn.clone(),mode:ui_mode.clone()});
                                this.resolve_mode_approval();
                                if this.pending_approval.is_some(){this.notify_reply(&text,window,cx);}
                            },
                            StreamEvent::Compact(prepared,reply)=>{
                                let prepared=*prepared;
                                let unchanged=prepared.originals().to_vec();
                                this.compaction_activity(prepared.activity.as_ref());
                                let before=this.conversation.clone();let current=before.messages.clone();
                                let result=prepared.commit(&current,|messages|{
                                    this.conversation.messages=messages;
                                    this.conversation.tokens=scoria::compaction::estimate(&scoria::compaction::history(&this.conversation.messages));
                                    this.persist_checked()
                                });
                                let result=match result{
                                    Ok(true)=>Ok(this.conversation.messages.clone()),
                                    Ok(false)=>Ok(unchanged),
                                    Err(error)=>{this.conversation=before;Err(error.to_string())},
                                };
                                let _=reply.send(result);
                            },
                            StreamEvent::Checkpoint(messages)=>{this.conversation.messages=messages;this.persist();},
                            StreamEvent::Harness(event)=>{
                                match event["type"].as_str().unwrap_or("") {
                                    "reasoning"=>if let Some(message)=this.conversation.messages.last_mut(){let mut reasoning=message["reasoning"].as_str().unwrap_or_default().to_owned();reasoning.push_str(event["delta"].as_str().unwrap_or(""));message["reasoning"]=json!(reasoning);},
                                    "commands"=>this.antigravity.commands=event["commands"].as_array().cloned().unwrap_or_default(),
                                    "activity"=>this.status=event["tool"]["title"].as_str().or_else(||event["tool"]["name"].as_str()).unwrap_or("Antigravity is working…").to_owned(),
                                    _=>{}
                                }
                            },
                            StreamEvent::Delta(text) => if let Some(message) = this.conversation.messages.last_mut() {
                                if message["role"]!="assistant"{this.conversation.messages.push(json!({"role":"assistant","content":text.clone(),"text":text}));continue;}
                                let mut content = message["content"].as_str().unwrap_or_default().to_owned(); content.push_str(&text);
                                message["content"] = content.clone().into(); message["text"] = content.into();
                            },
                            StreamEvent::Finished(result) => {
                                this.busy = false; done = true;
                                if this.quick.is_quick && this.quick.hidden { this.quick.unseen = true; }
                                this.pending_approval=None;
                                this.cancel_ask(scoria::ask_user::error("cancelled").unwrap(),cx);
                                match result {
                                    Ok(value) => {
                                        if let Some(messages)=value["messages"].as_array(){this.conversation.messages=messages.clone();}
                                         if value["nativeRuleStop"].is_string()
                                             && this.conversation.messages.last().is_none_or(|message|message["role"]!="assistant") {
                                             this.conversation.messages.push(json!({"role":"assistant","content":"","text":""}));
                                         }
                                        if let Some(message) = this.conversation.messages.last_mut() {
                                            if let Some(content) = value["content"].as_str() { message["content"] = content.into(); message["text"] = content.into(); }
                                            message["usage"] = value["usage"].clone();
                                            message["reasoning"] = value["reasoning"].clone();
                                            message["native"] = value["native"].clone();
                                             if let Some(reason)=value["nativeRuleStop"].as_str(){message["nativeRuleStop"]=json!(reason);}
                                             message["images"] = value["images"].clone();
                                        }
                                         if let Some(chat)=this.active.as_ref().and_then(|id|this.library.chats.iter_mut().find(|chat|&chat.id==id)) {
                                             for name in ["agySessionId","agyHash","agyCount","agySystemHash"] {if let Some(value)=value.get(name){chat.extra.insert(name.into(),value.clone());}}
                                         }
                                         if let Some(used)=value["contextUsed"].as_u64(){this.conversation.tokens=used;}
                                         if !this.temporary && let Some(images)=value["images"].as_array().filter(|images|!images.is_empty()) {
                                             let mut blocks=vec![json!({"type":"text","text":"This message comes from the app, not from the user: the pictures your last tool calls returned, in order."})];
                                             for image in images {blocks.push(json!({"type":"text","text":image["label"].as_str().unwrap_or("")}));blocks.push(json!({"type":"image_url","image_url":{"url":image["url"]}}));}
                                             this.conversation.messages.push(json!({"role":"user","content":blocks,"nativeGeneratedImages":images}));
                                         }
                                        if let Some(tokens) = value["usage"]["total_tokens"].as_u64() { this.conversation.tokens += tokens; }
                                        this.status=value["nativeUsageError"].as_str().map(|error|format!("Usage could not be saved: {error}")).unwrap_or_default();
                                        let text=value["content"].as_str().unwrap_or_default().to_owned();
                                        this.notify_reply(&text,window,cx);
                                    },
                                    Err(error) => this.status = error,
                                }
                                let note_changed =
                                    apply_plain_events(&mut this.conversation.messages, &ui_note_events);
                                let background_turn=this.in_helper_worker()||this.routine_worker;
                                if let Some(id)=this.active.clone() {
                                    if background_turn {
                                        if !this.read_only { this.set_chat_unread(&id,true); }
                                    } else if !this.read_only {
                                        this.set_chat_unread(&id,false);
                                    }
                                }
                                this.finish_helper_turn();
                                this.persist();
                                if note_changed {
                                    this.open_notes();
                                }
                                this.refresh_notes_count(cx);
                                if !this.cancel.load(Ordering::Acquire)
                                    && let Some(next) = this.turn_queue.pop_next_turn()
                                {
                                    this.composer
                                        .update(cx, |input, cx| input.set_text(next.text, window, cx));
                                    this.send(window, cx);
                                }
                            },
                        }
                    }
                    if let Some(turn)=parked_turn.take()
                        && !done && !finished_parked
                    {
                        this.parked.insert(chat.clone(), turn);
                    }
                    if finished_parked {
                        this.after_parked_turn_finished(&chat,window,cx);
                    }
                    cx.notify();
                });
                if done || result.is_err() { break; }
            }
        }).detach();
    }

    fn button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        command: Command,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.button_colored(id, label, command, self.palette().muted, cx)
    }
    fn button_colored(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        command: Command,
        foreground: u32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let id = id.into();
        let label = label.into();
        let accessible = if label.chars().count() <= 2 {
            SharedString::from(id.replace('-', " "))
        } else {
            label.clone()
        };
        div()
            .id(ElementId::Name(id))
            .focusable()
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(accessible)
            .flex()
            .items_center()
            .justify_center()
            .px(design(12.))
            .h(design(32.))
            .rounded(design(18.))
            .cursor_pointer()
            .text_size(design(14.))
            .text_color(rgb(foreground))
            .hover(move |s| s.bg(rgb(p.raised)).text_color(rgb(p.text)))
            .on_click(
                cx.listener(move |this, _, window, cx| this.command(command.clone(), window, cx)),
            )
            .child(label)
            .into_any_element()
    }
    fn icon_button(
        &self,
        id: impl Into<SharedString>,
        aria_label: impl Into<SharedString>,
        icon_path: &'static str,
        icon_size: f32,
        command: Command,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let id = id.into();
        let aria_label = aria_label.into();
        let accessible = if aria_label.is_empty() {
            SharedString::from(id.replace('-', " "))
        } else {
            aria_label
        };
        div()
            .id(ElementId::Name(id))
            .focusable()
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(accessible)
            .flex()
            .items_center()
            .justify_center()
            .size(design(30.))
            .rounded(design(15.))
            .cursor_pointer()
            .text_color(rgb(p.muted))
            .hover(move |s| s.bg(rgb(p.raised)).text_color(rgb(p.text)))
            .on_click(
                cx.listener(move |this, _, window, cx| this.command(command.clone(), window, cx)),
            )
            .child(
                svg()
                    .path(icon_path)
                    .size(design(icon_size))
                    .text_color(rgb(p.muted)),
            )
            .into_any_element()
    }
    fn hint(&self, text: impl Into<SharedString>) -> AnyElement {
        div()
            .text_size(design(13.))
            .line_height(design(19.))
            .text_color(rgb(self.palette().muted))
            .child(text.into())
            .into_any_element()
    }
    fn label(&self, text: impl Into<SharedString>) -> AnyElement {
        div()
            .text_size(design(15.))
            .font_weight(FontWeight::MEDIUM)
            .child(text.into())
            .into_any_element()
    }
    fn block(&self, children: Vec<AnyElement>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(design(4.))
            .py(design(20.))
            .border_b(design(1.))
            .border_color(rgb(self.palette().border))
            .children(children)
            .into_any_element()
    }
    fn field(&self, key: &str, height: f32) -> AnyElement {
        self.field_named(key, height)
    }
    fn field_named(&self, key: &str, height: f32) -> AnyElement {
        let p = self.palette();
        div()
            .h(design(height))
            .w_full()
            .px(design(15.))
            .py(design(((height - 26.) * 0.5).clamp(0., 12.)))
            .bg(rgb(p.raised))
            .border(design(1.))
            .border_color(rgb(p.border))
            .rounded(design(16.))
            .child(self.inputs[key].clone())
            .into_any_element()
    }
    fn switch(&self, key: &str, on: bool, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let name = key.to_owned();
        let focus = self.switch_focus[key].clone();
        div()
            .id(SharedString::from(format!("switch-{key}")))
            .track_focus(&focus)
            .tab_stop(true)
            .role(Role::Switch)
            .aria_label(self.t(match key {
                "awake" => "settings.awake",
                "awake-lid" => "settings.awake.lid",
                "web" => "settings.web",
                "sound" => "settings.notifications.sound",
                _ => key,
            }))
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .flex()
            .items_center()
            .w(design(36.))
            .h(design(22.))
            .px(design(3.))
            .rounded_full()
            .cursor_pointer()
            .bg(rgb(if on { p.accent } else { p.border }))
            .when(on, |s| s.justify_end())
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&focus, cx);
                this.command(Command::Toggle(name.clone()), window, cx)
            }))
            .child(div().size(design(16.)).rounded_full().bg(rgb(if on {
                p.on_accent
            } else {
                p.muted
            })))
            .into_any_element()
    }
    fn switch_row(&self, title: &str, key: &str, on: bool, cx: &Context<Self>) -> AnyElement {
        div()
            .flex()
            .justify_between()
            .items_center()
            .child(self.label(title.to_owned()))
            .child(self.switch(key, on, cx))
            .into_any_element()
    }

    fn sidebar(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let mut items = Vec::new();
        let icon = |id, kind, key: &str, command| {
            self.chrome_button(
                id,
                header_chrome::ChromeAction::new(kind, &self.t(key), command),
                false,
                false,
                window,
                cx,
            )
        };
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(design(6.))
            .h(design(32.))
            .flex_shrink_0()
            .child(icon(
                "search",
                scoria::header_chrome::Icon::Search,
                "search",
                Command::Search,
            ))
            .child(self.workspace_switch(cx))
            .child(icon(
                "new",
                scoria::header_chrome::Icon::Add,
                "chat.new",
                Command::New(false),
            ))
            .child(icon(
                "temporary",
                scoria::header_chrome::Icon::Temporary,
                "chat.temporary.new",
                Command::New(true),
            ));
        let query = self.input_text("search", cx).to_lowercase();
        for (name, icon, title) in [
            ("skills", "skill.svg", self.t("skills.title")),
            ("calendar", "calendar.svg", self.t("cal.title")),
        ] {
            if !query.trim().is_empty()
                || name == "skills"
                    && self.workspace_mode.state.mode == scoria::workspace_mode::Mode::Chat
            {
                continue;
            }
            let p = self.palette();
            let active_nav = self.view == name && self.settings.is_none();
            let icon_color = if active_nav && name == "calendar" {
                0xff4d57
            } else {
                p.muted
            };
            items.push(
                div()
                    .id(SharedString::from(name))
                    .h(design(32.))
                    .px(design(10.))
                    .rounded(design(8.))
                    .when(active_nav, |s| s.bg(rgb(p.raised)))
                    .flex()
                    .items_center()
                    .gap(design(10.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.raised)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.command(Command::View(name.into()), window, cx)
                    }))
                    .child(
                        svg()
                            .path(icon)
                            .size(design(16.))
                            .text_color(rgb(icon_color)),
                    )
                    .child(
                        div()
                            .text_size(design(13.5))
                            .text_color(rgb(p.text))
                            .child(title),
                    )
                    .into_any_element(),
            );
        }
        items.extend(self.sidebar_chats(&query, cx));
        items.extend(self.sidebar_archived(&query, cx));
        div()
            .relative()
            .w(design(self.sidebar_width()))
            .tab_group()
            .h_full()
            .flex_shrink_0()
            .px(design(10.))
            .pt(design(10.))
            .pb(design(if self.chrome.peek { 10. } else { 18. }))
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .id("sidebar-list")
                    .flex_1()
                    .overflow_y_scroll()
                    .children(items),
            )
            .when(self.usage_peek_open, |s| {
                s.child(self.usage_peek_popover(cx))
            })
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(icon(
                        "settings",
                        scoria::header_chrome::Icon::Settings,
                        "settings",
                        Command::Settings("general".into()),
                    ))
                    .child(icon(
                        "usage",
                        scoria::header_chrome::Icon::Usage,
                        "settings.usage",
                        Command::ToggleUsagePeek,
                    )),
            )
            .into_any_element()
    }

    fn composer(&self, cx: &Context<Self>) -> AnyElement {
        if self.ask.active() {
            return self.ask_view(cx);
        }
        if self.pending_approval.is_some() {
            return self.approval_view(cx);
        }
        let p = self.chat_palette();
        let slash = self
            .composer
            .read(cx)
            .text()
            .trim_start()
            .strip_prefix('/')
            .filter(|text| !text.contains(char::is_whitespace));
        let commands = if self.pane_provider == "antigravity" {
            slash
                .map(|prefix| {
                    self.antigravity
                        .commands
                        .iter()
                        .filter(|command| {
                            command["name"]
                                .as_str()
                                .is_some_and(|name| name.starts_with(prefix))
                        })
                        .take(8)
                        .enumerate()
                        .filter_map(|(at, command)| {
                            let name = command["name"].as_str()?;
                            Some(self.button(
                                format!("agy-slash-{at}"),
                                format!(
                                    "/{name} · {}",
                                    command["description"].as_str().unwrap_or("")
                                ),
                                Command::HarnessSlash(name.into()),
                                cx,
                            ))
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let model = self.chosen_model_name();
        div()
            .w_full()
            .max_w(design(if self.prefs.width == "narrow" {
                680.
            } else {
                1320.
            }))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(design(10.))
            .when(self.temporary, |s| {
                s.child(self.hint(self.t("chat.temporary.badge")))
            })
            .when(!self.turn_queue.list().is_empty(), |s| {
                let queued = self.turn_queue.list();
                s.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(design(4.))
                        .children(queued.into_iter().map(|item| {
                            let preview: String = item.text.chars().take(64).collect();
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(design(8.))
                                .px(design(10.))
                                .py(design(5.))
                                .rounded(design(10.))
                                .border(design(1.))
                                .border_color(rgb(p.border))
                                .bg(rgb(p.raised))
                                .child(
                                    div()
                                        .text_size(design(12.5))
                                        .text_color(rgb(p.muted))
                                        .child(format!("Queued: {preview}")),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(design(6.))
                                        .child(self.button(
                                            format!("q-send-{}", item.id),
                                            self.t("queued.nowLabel"),
                                            Command::QueueSendNow(item.id.clone()),
                                            cx,
                                        ))
                                        .child(self.icon_button(
                                            format!("q-del-{}", item.id),
                                            self.t("chat.delete"),
                                            "settings-close.svg",
                                            13.,
                                            Command::QueueRemove(item.id),
                                            cx,
                                        )),
                                )
                                .into_any_element()
                        })),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .when(
                        !self.plain_chat()
                            && !self.temporary_chat()
                            && (self.conversation.messages.is_empty()
                                || !self.prefs.workspace.is_empty()),
                        |row| {
                            let icon = if self.prefs.workspace.is_empty() {
                                "composer-chat.svg"
                            } else {
                                "composer-folder.svg"
                            };
                            let label = if self.prefs.workspace.is_empty() {
                                self.t("chats.home")
                            } else {
                                PathBuf::from(&self.prefs.workspace)
                                    .file_name()
                                    .map(|s| s.to_string_lossy().into_owned())
                                    .unwrap_or_default()
                            };
                            row.child(
                                div()
                                    .id("folder")
                                    .h(design(32.))
                                    .px(design(12.))
                                    .rounded_full()
                                    .border(design(1.))
                                    .border_color(rgb(p.border))
                                    .bg(rgb(p.raised))
                                    .flex()
                                    .items_center()
                                    .gap(design(7.))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(p.surface)))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.command(Command::ChooseFolder, window, cx)
                                    }))
                                    .child(
                                        svg().path(icon).size(design(15.)).text_color(rgb(p.muted)),
                                    )
                                    .child(
                                        div()
                                            .text_size(design(13.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(p.text))
                                            .child(label),
                                    ),
                            )
                        },
                    )
                    .when(
                        !self.multi_selection.slots.is_empty()
                            || self.multi_picker_open
                            || self.multi_results.is_some()
                            || self.mini_chat_open
                            || !self.mini_chat_state.messages.is_empty(),
                        |r| {
                            r.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(design(6.))
                                    .child(self.button(
                                        "multi-compare",
                                        if self.multi_selection.slots.is_empty() {
                                            "Compare".to_owned()
                                        } else {
                                            format!(
                                                "Compare ({})",
                                                self.multi_selection.slots.len()
                                            )
                                        },
                                        Command::MultiTogglePicker,
                                        cx,
                                    ))
                                    .child(self.button(
                                        "mini-chat-btn",
                                        "Side chat",
                                        Command::ToggleMiniChat,
                                        cx,
                                    )),
                            )
                        },
                    ),
            )
            .when(self.mode_dock_open, |s| {
                let modes = [
                    ("ask", "mode-ask.svg", "mode.ask", "mode.ask.hint", false),
                    (
                        "auto",
                        "mode-auto.svg",
                        "mode.auto",
                        "mode.auto.hint",
                        false,
                    ),
                    ("full", "mode-full.svg", "mode.full", "mode.full.hint", true),
                ];
                s.child(
                    div()
                        .p(design(8.))
                        .rounded(design(16.))
                        .border(design(1.))
                        .border_color(rgb(p.border))
                        .bg(rgb(p.raised))
                        .flex()
                        .flex_col()
                        .gap(design(4.))
                        .children(
                            modes
                                .into_iter()
                                .map(|(id, icon, name_key, hint_key, warn)| {
                                    let active = self.pane_mode == id;
                                    let icon_color = if warn {
                                        0xff9f0a
                                    } else if active {
                                        p.accent
                                    } else {
                                        p.muted
                                    };
                                    div()
                                        .id(format!("mode-pick-{id}"))
                                        .px(design(10.))
                                        .py(design(7.))
                                        .rounded(design(10.))
                                        .when(active, |r| r.bg(rgb(p.surface)))
                                        .hover(|r| r.bg(rgb(p.surface)))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .gap(design(10.))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.command(Command::SetMode(id.into()), window, cx)
                                        }))
                                        .child(
                                            svg()
                                                .path(icon)
                                                .size(design(18.))
                                                .text_color(rgb(icon_color)),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(design(1.))
                                                .child(
                                                    div()
                                                        .text_size(design(13.))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(rgb(p.text))
                                                        .child(self.t(name_key)),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(design(11.5))
                                                        .text_color(rgb(p.muted))
                                                        .child(self.t(hint_key)),
                                                ),
                                        )
                                        .into_any_element()
                                }),
                        ),
                )
            })
            .when(self.multi_picker_open, |s| {
                let offered = self.offered_models();
                let slots = self.multi_selection.slots.clone();
                s.child(
                    div()
                        .p(design(10.))
                        .rounded(design(14.))
                        .border(design(1.))
                        .border_color(rgb(p.border))
                        .bg(rgb(p.raised))
                        .flex()
                        .flex_col()
                        .gap(design(8.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(self.hint(format!(
                                    "Compare up to {} models ({} selected)",
                                    scoria::multi_chat::MAX_MODELS,
                                    slots.len()
                                )))
                                .child(
                                    div()
                                        .flex()
                                        .gap(design(6.))
                                        .when(slots.len() >= 2 && !self.multi_busy, |r| {
                                            r.child(self.button(
                                                "multi-run-btn",
                                                "Run Compare",
                                                Command::MultiRun,
                                                cx,
                                            ))
                                        })
                                        .child(self.icon_button(
                                            "multi-close-btn",
                                            "",
                                            "settings-close.svg",
                                            13.,
                                            Command::MultiTogglePicker,
                                            cx,
                                        )),
                                ),
                        )
                        .when(!slots.is_empty(), |r| {
                            r.child(div().flex().flex_wrap().gap(design(6.)).children(
                                slots.into_iter().map(|slot| {
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(design(4.))
                                        .pl(design(10.))
                                        .pr(design(4.))
                                        .h(design(28.))
                                        .rounded(design(14.))
                                        .bg(rgb(p.surface))
                                        .border(design(1.))
                                        .border_color(rgb(p.border))
                                        .child(
                                            div()
                                                .text_size(design(12.5))
                                                .text_color(rgb(p.text))
                                                .child(slot.model.clone()),
                                        )
                                        .child(self.icon_button(
                                            format!("rm-slot-{}", slot.id),
                                            "",
                                            "settings-close.svg",
                                            11.,
                                            Command::MultiRemoveSlot(slot.id),
                                            cx,
                                        ))
                                        .into_any_element()
                                }),
                            ))
                        })
                        .child(div().flex().flex_wrap().gap(design(6.)).children(
                            offered.into_iter().take(8).enumerate().map(|(i, m)| {
                                let id = m["id"].as_str().unwrap_or_default().to_owned();
                                let name = m["name"].as_str().unwrap_or(&id).to_owned();
                                self.button(
                                    format!("add-slot-{i}"),
                                    format!("+ {name}"),
                                    Command::MultiAddModel(id),
                                    cx,
                                )
                            }),
                        )),
                )
            })
            .child(
                div()
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                        cx.stop_propagation();
                        this.load_attachments(paths.paths().to_vec(), cx);
                    }))
                    .w_full()
                    .flex()
                    .flex_col()
                    .bg(rgb(p.raised))
                    .border(design(1.))
                    .border_color(rgb(p.border))
                    .rounded(design(24.))
                    .px(design(18.))
                    .pt(design(13.))
                    .pb(design(10.))
                    .when(self.attachments_loading, |s| {
                        s.child(self.hint(self.t("cal.feeds.reading")))
                    })
                    .when(!self.attachments.is_empty(), |s| {
                        s.child(self.attachment_chips(cx))
                    })
                    .children(self.fork_prompt_preview(cx))
                    .children(commands)
                    .child(
                        div()
                            .min_h(design(26.))
                            .max_h(design(160.))
                            .child(self.composer.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .mt(design(6.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(design(6.))
                                    .child(
                                        div()
                                            .id("attach")
                                            .size(design(34.))
                                            .rounded_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(p.surface)))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.command(Command::Attach, window, cx)
                                            }))
                                            .child(
                                                svg()
                                                    .path("composer-plus.svg")
                                                    .size(design(18.))
                                                    .text_color(rgb(p.muted)),
                                            ),
                                    )
                                    .child({
                                        let mode_icon = match self.pane_mode.as_str() {
                                            "auto" => "mode-auto.svg",
                                            "full" => "mode-full.svg",
                                            _ => "mode-ask.svg",
                                        };
                                        let mode_color = if self.pane_mode == "full" {
                                            0xff9f0a
                                        } else {
                                            p.muted
                                        };
                                        div()
                                            .h(design(34.))
                                            .px(design(6.))
                                            .rounded_full()
                                            .border(design(1.))
                                            .border_color(rgb(p.border))
                                            .bg(rgb(p.surface))
                                            .flex()
                                            .items_center()
                                            .gap(design(2.))
                                            .child(
                                                div()
                                                    .id("mode")
                                                    .size(design(28.))
                                                    .rounded_full()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(rgb(p.raised)))
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.command(Command::Mode, window, cx)
                                                    }))
                                                    .child(
                                                        svg()
                                                            .path(mode_icon)
                                                            .size(design(17.))
                                                            .text_color(rgb(mode_color)),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("economy")
                                                    .size(design(28.))
                                                    .rounded_full()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(rgb(p.raised)))
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.command(Command::Economy, window, cx)
                                                    }))
                                                    .child(
                                                        svg()
                                                            .path("economy-leaf.svg")
                                                            .size(design(17.))
                                                            .text_color(rgb(p.muted)),
                                                    ),
                                            )
                                    }),
                            )
                            .child({
                                let effort_dots = match self.pane_effort.as_str() {
                                    "low" => 1,
                                    "medium" => 2,
                                    "high" => 3,
                                    "max" | "xhigh" => 4,
                                    _ => 3,
                                };
                                let effort_label = {
                                    let mut chars = self.pane_effort.chars();
                                    match chars.next() {
                                        Some(first) => {
                                            format!("{}{}", first.to_uppercase(), chars.as_str())
                                        }
                                        None => "High".into(),
                                    }
                                };
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(design(5.))
                                    .child(self.button(
                                        "model",
                                        model.to_owned(),
                                        Command::Model,
                                        cx,
                                    ))
                                    .child(
                                        div()
                                            .id("effort")
                                            .px(design(8.))
                                            .py(design(4.))
                                            .rounded(design(8.))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(p.surface)))
                                            .flex()
                                            .flex_col()
                                            .items_center()
                                            .gap(design(2.))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.command(Command::Effort, window, cx)
                                            }))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(design(2.))
                                                    .children((0..4).map(|i| {
                                                        div()
                                                            .w(design(4.))
                                                            .h(design(2.))
                                                            .rounded_full()
                                                            .bg(rgb(if i < effort_dots {
                                                                p.text
                                                            } else {
                                                                p.border
                                                            }))
                                                    })),
                                            )
                                            .child(
                                                div()
                                                    .text_size(design(11.))
                                                    .text_color(rgb(p.muted))
                                                    .child(effort_label),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("send")
                                            .h(design(34.))
                                            .min_w(design(34.))
                                            .px(design(10.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded_full()
                                            .cursor_pointer()
                                            .bg(rgb(if self.busy { 0xff4d57 } else { p.accent }))
                                            .text_color(rgb(p.on_accent))
                                            .text_size(design(20.))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.command(Command::Send, window, cx)
                                            }))
                                            .child(if self.busy {
                                                div()
                                                    .size(design(10.))
                                                    .rounded(design(2.))
                                                    .bg(rgb(p.on_accent))
                                                    .into_any_element()
                                            } else {
                                                svg()
                                                    .path("ask-send.svg")
                                                    .size(design(16.))
                                                    .text_color(rgb(p.on_accent))
                                                    .into_any_element()
                                            }),
                                    )
                            }),
                    ),
            )
            .into_any_element()
    }
    fn chat_view(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let p = self.chat_palette();
        let empty = self.conversation.messages.is_empty();
        let mut content = div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .relative()
            .child(self.plan_measure(0, cx));
        if self.quick.is_quick {
            content = content.child(self.quick_header(cx));
        }
        if empty {
            content = content.child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .items_center()
                    .px(design(32.))
                    .pb(design(54.))
                    .when(!self.is_pane && !self.split_open, |s| {
                        s.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .justify_center()
                                .max_w_full()
                                .gap(design(8.))
                                .mb(design(24.))
                                .children(
                                    [
                                        "Explain something clearly",
                                        "Help me draft a message",
                                        "Summarize a document I attach",
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, text)| {
                                        div()
                                            .border(design(1.))
                                            .border_color(rgb(p.border))
                                            .rounded_full()
                                            .bg(rgb(p.raised))
                                            .child(self.button(
                                                format!("starter-{i}"),
                                                text,
                                                Command::Starter(text.into()),
                                                cx,
                                            ))
                                            .into_any_element()
                                    }),
                                ),
                        )
                    })
                    .child(
                        img(SharedString::from(format!(
                            "welcome-{}.svg",
                            if self.prefs.theme == "system" {
                                if self.system_dark { "dark" } else { "light" }
                            } else {
                                &self.prefs.theme
                            }
                        )))
                        .size(design(96.))
                        .mb(design(16.)),
                    )
                    .child(self.composer(cx)),
            );
        } else {
            let mut messages = Vec::new();
            let day_marks = scoria::transcript_ux::day_boundaries(
                &self.conversation.messages,
                chrono::Local::now().date_naive(),
                &self.prefs.language,
            );
            let active_chat_id = self.active.clone().unwrap_or_default();
            for (at, message) in self.conversation.messages.iter().enumerate() {
                if let Some((_, _, label)) = day_marks.iter().find(|(idx, _, _)| *idx == at) {
                    messages.push(
                        div()
                            .w_full()
                            .flex()
                            .justify_center()
                            .py(design(8.))
                            .child(
                                div()
                                    .px(design(10.))
                                    .py(design(3.))
                                    .rounded_full()
                                    .bg(rgb(p.raised))
                                    .text_size(design(11.5))
                                    .text_color(rgb(p.muted))
                                    .child(label.clone()),
                            )
                            .into_any_element(),
                    );
                }
                if message["nativeAgentNote"] == true {
                    continue;
                }
                match message["role"].as_str() {
                    Some("noted" | "reminder") => {
                        messages.push(self.note_pill(at, message, cx));
                        continue;
                    }
                    Some("memory") => {
                        messages.push(self.memory_pill(at, message, cx));
                        continue;
                    }
                    Some("routine") => {
                        messages.push(self.routine_pill(at, message, cx));
                        continue;
                    }
                    Some("calendar") => {
                        messages.push(self.calendar_pill(at, message, cx));
                        continue;
                    }
                    _ => {}
                }
                if message["role"] == "user" && message["routine"].is_object() {
                    let entry = json!({
                        "role": "routine",
                        "kind": "ran",
                        "routine": message["routine"],
                        "text": message["text"],
                        "at": message.get("at").cloned().unwrap_or(Value::Null)
                    });
                    messages.push(self.routine_pill(at, &entry, cx));
                    continue;
                }
                if message["role"] == "fork" {
                    messages.push(self.fork_marker(at, message, cx));
                    continue;
                }
                if message["role"] == "compact" {
                    let count = message["count"].as_u64().unwrap_or(0);
                    let category = scoria::localization::Locale::from_code(&self.prefs.language)
                        .unwrap_or(scoria::localization::Locale::En)
                        .plural_category(count as f64)
                        .as_str();
                    let key = format!("compact.count.{category}");
                    let count_text = self
                        .dictionaries
                        .get(&key)
                        .unwrap_or(&self.dictionaries["compact.count.other"])
                        .replace("{n}", &count.to_string());
                    messages.push(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(design(8.))
                            .py(design(2.))
                            .text_size(design(13.))
                            .line_height(design(20.))
                            .text_color(rgba((p.text << 8) | 102))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap(design(3.))
                                    .children([(20., 38), (30., 70), (40., 128)].map(
                                        |(width, alpha)| {
                                            div()
                                                .w(design(width))
                                                .h(design(2.))
                                                .rounded(design(2.))
                                                .bg(rgba((p.text << 8) | alpha))
                                        },
                                    )),
                            )
                            .child(if count == 0 {
                                div().child(self.t("compact.done"))
                            } else {
                                div()
                                    .flex()
                                    .gap(design(3.))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgba((p.text << 8) | 158))
                                            .child(count_text),
                                    )
                                    .child(self.t("compact.folded"))
                            })
                            .into_any_element(),
                    );
                    continue;
                }
                if message["role"] == "stats" {
                    let total = message["total"].as_u64().unwrap_or(0);
                    let cached = message["cached"].as_u64().unwrap_or(0);
                    let replies = message["replies"].as_u64().unwrap_or(0);
                    let turns = message["turns"].as_array().cloned().unwrap_or_default();
                    let max_t = turns
                        .iter()
                        .filter_map(|t| t["t"].as_u64())
                        .max()
                        .unwrap_or(1)
                        .max(1);
                    messages.push(
                        div()
                            .w_full()
                            .p(design(14.))
                            .rounded(design(16.))
                            .bg(rgb(p.raised))
                            .border(design(1.))
                            .border_color(rgb(p.border))
                            .flex()
                            .flex_col()
                            .gap(design(10.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(design(8.))
                                            .child(
                                                svg()
                                                    .path("bars.svg")
                                                    .size(design(15.))
                                                    .text_color(rgb(p.accent)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(design(14.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(p.text))
                                                    .child(self.t("stats.title")),
                                            ),
                                    )
                                    .child(self.icon_button(
                                        format!("stats-close-{at}"),
                                        "",
                                        "settings-close.svg",
                                        13.,
                                        Command::RemoveStats(at),
                                        cx,
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap(design(18.))
                                    .child(self.hint(format!("Total: {total} tokens")))
                                    .child(self.hint(format!("Cached: {cached}")))
                                    .child(self.hint(format!("Replies: {replies}"))),
                            )
                            .when(!turns.is_empty(), |s| {
                                s.child(
                                    div()
                                        .flex()
                                        .items_end()
                                        .h(design(48.))
                                        .gap(design(3.))
                                        .children(turns.iter().take(40).map(|t| {
                                            let val = t["t"].as_u64().unwrap_or(0);
                                            let h = ((val as f32 / max_t as f32) * 44.).max(4.);
                                            div()
                                                .flex_1()
                                                .h(design(h))
                                                .rounded_t(design(2.))
                                                .bg(rgb(p.accent))
                                        })),
                                )
                            })
                            .into_any_element(),
                    );
                    continue;
                }
                if message["role"] == "asked" && message["items"].is_array() {
                    messages.push(self.asked_record(&message["items"], at));
                    continue;
                }
                if message["role"] == "tool" {
                    if message["nativeAsked"].is_array() {
                        messages.push(self.asked_record(&message["nativeAsked"], at));
                        continue;
                    }
                    if self.prefs.transparency {
                        let tool = message["name"]
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| self.t("transparency.tool"));
                        messages.push(
                            div()
                                .py(design(8.))
                                .child(
                                    self.hint(format!(
                                        "{} · {tool}",
                                        self.t("transparency.activity"),
                                    )),
                                )
                                .into_any_element(),
                        );
                    }
                    continue;
                }
                let user = message["role"] == "user";
                if let Some(images) = message["nativeGeneratedImages"].as_array() {
                    let photos = photo_panel::message_items(message);
                    for (index, image) in images.iter().enumerate() {
                        if index < photos.len() {
                            messages.push(
                                div()
                                    .w_full()
                                    .py(design(8.))
                                    .child(self.photo_inline(
                                        photos.clone(),
                                        index,
                                        format!("generated-photo-{at}-{index}"),
                                        cx,
                                    ))
                                    .child(
                                        self.hint(image["label"].as_str().unwrap_or("").to_owned()),
                                    )
                                    .into_any_element(),
                            );
                        }
                    }
                    continue;
                }
                let text = message["text"]
                    .as_str()
                    .or_else(|| message["content"].as_str())
                    .unwrap_or_default();
                let bubble = div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .when(user, |s| s.items_end().mb(design(20.)))
                    .when(!user, |s| s.py(design(12.)))
                    .when(user, |s| {
                        let names = message["attachments"]
                            .as_array()
                            .map(|items| {
                                items
                                    .iter()
                                    .filter_map(|a| a["name"].as_str())
                                    .collect::<Vec<_>>()
                                    .join(" · ")
                            })
                            .unwrap_or_default();
                        s.when(!names.is_empty(), |s| {
                            s.child(self.hint(self.t("attach.attached").replace("{names}", &names)))
                        })
                        .when(
                            !photo_panel::message_items(message).is_empty(),
                            |s| {
                                s.child(self.photo_gallery(
                                    photo_panel::message_items(message),
                                    format!("message-photos-{at}"),
                                    cx,
                                ))
                            },
                        )
                    })
                    .child(
                        div()
                            .when(user, |s| s.max_w(relative(0.8)))
                            .when(!user, |s| s.w_full())
                            .child(if self.editing_message(at) {
                                self.message_editor(at, cx)
                            } else if user
                                && scoria::transcript_ux::should_fold(text)
                                && !self
                                    .folded_messages
                                    .is_expanded(&format!("{active_chat_id}:{at}"))
                            {
                                let preview = scoria::transcript_ux::fold_preview(text);
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(design(6.))
                                    .child(crate::markdown::render_message(
                                        &preview,
                                        if user { self.bubble_palette() } else { p },
                                        user,
                                        self.size_state.zoom,
                                    ))
                                    .child(self.button(
                                        format!("fold-expand-{at}"),
                                        "Show more",
                                        Command::ToggleFold(active_chat_id.clone(), at),
                                        cx,
                                    ))
                                    .into_any_element()
                            } else {
                                let rendered = crate::markdown::render_message(
                                    text,
                                    if user { self.bubble_palette() } else { p },
                                    user,
                                    self.size_state.zoom,
                                );
                                if user && scoria::transcript_ux::should_fold(text) {
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(design(6.))
                                        .child(rendered)
                                        .child(self.button(
                                            format!("fold-collapse-{at}"),
                                            "Show less",
                                            Command::ToggleFold(active_chat_id.clone(), at),
                                            cx,
                                        ))
                                        .into_any_element()
                                } else {
                                    rendered
                                }
                            }),
                    )
                    .when(!user, |s| {
                        let photos = photo_panel::message_items(message);
                        s.children((0..photos.len()).map(|index| {
                            self.photo_inline(
                                photos.clone(),
                                index,
                                format!("message-photo-{at}-{index}"),
                                cx,
                            )
                        }))
                    })
                    .when(!user, |s| {
                        let notes = self
                            .active
                            .as_ref()
                            .and_then(|chat| self.rule_notes.get(&(chat.clone(), at)));
                        s.children(
                            notes
                                .into_iter()
                                .flatten()
                                .map(String::as_str)
                                .chain(message["nativeRuleStop"].as_str())
                                .map(|note| {
                                    div()
                                        .mt(design(8.))
                                        .flex()
                                        .items_center()
                                        .gap(design(7.))
                                        .text_size(design(13.))
                                        .line_height(design(17.55))
                                        .text_color(rgba((p.text << 8) | 128))
                                        .child(
                                            svg()
                                                .path("message-rule.svg")
                                                .size(design(13.))
                                                .flex_shrink_0()
                                                .text_color(rgba((p.text << 8) | 128)),
                                        )
                                        .child(div().min_w_0().child(note.to_owned()))
                                }),
                        )
                    })
                    .child(self.message_actions(at, message, text, cx));
                messages.push(bubble.into_any_element());
            }
            let mut scroll_state = self.thread_scroll.get();
            if scroll_state.follow {
                self.thread_handle.scroll_to_bottom();
            }
            let zoom = self.size_state.zoom.max(0.1);
            let top = (-f32::from(self.thread_handle.offset().y) / zoom).max(0.);
            let max_top = (f32::from(self.thread_handle.max_offset().y) / zoom).max(0.);
            let distance = (max_top - top).max(0.);
            scroll_state.sync_bottom(f64::from(distance));
            self.thread_scroll.set(scroll_state);
            let thread_id = SharedString::from(format!(
                "thread-{}-{}",
                if self.is_pane { "pane" } else { "main" },
                self.active.as_deref().unwrap_or("draft")
            ));
            let thread_area = div()
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id(thread_id)
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&self.thread_handle)
                        .on_scroll(
                            cx.listener(|this, _, window, cx| this.thread_scrolled(window, cx)),
                        )
                        .px(design(48.))
                        .pt(design(56.))
                        .pb(design(8.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .child(
                            div()
                                .w_full()
                                .max_w(design(if self.prefs.width == "narrow" {
                                    680.
                                } else {
                                    1320.
                                }))
                                .children(messages)
                                .when(self.view != "browser" && self.busy, |s| {
                                    s.when_some(
                                        self.browser.live_card_snapshot(),
                                        |s, (host, thumb)| {
                                            s.child(
                                                div()
                                                    .id("browser-live-card")
                                                    .role(Role::Button)
                                                    .cursor_pointer()
                                                    .p(design(10.))
                                                    .rounded(design(14.))
                                                    .border(design(1.))
                                                    .border_color(rgb(p.border))
                                                    .bg(rgb(p.raised))
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap(design(10.))
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.command(
                                                            Command::View("browser".into()),
                                                            window,
                                                            cx,
                                                        )
                                                    }))
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(design(8.))
                                                            .child(
                                                                svg()
                                                                    .path("approval-globe.svg")
                                                                    .size(design(16.))
                                                                    .text_color(rgb(p.accent)),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_size(design(13.))
                                                                    .text_color(rgb(p.text))
                                                                    .child(host),
                                                            ),
                                                    )
                                                    .when_some(thumb, |s, image| {
                                                        s.child(
                                                            img(image)
                                                                .w(design(96.))
                                                                .h(design(54.))
                                                                .object_fit(ObjectFit::Cover)
                                                                .rounded(design(8.)),
                                                        )
                                                    }),
                                            )
                                        },
                                    )
                                })
                                .when(self.busy, |s| {
                                    let line = self.agent_line_status();
                                    s.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(design(8.))
                                            .py(design(6.))
                                            .child(
                                                svg()
                                                    .path("sidebar-ghost.svg")
                                                    .size(design(15.))
                                                    .text_color(rgb(p.accent)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(design(13.))
                                                    .text_color(rgb(p.muted))
                                                    .child(line),
                                            ),
                                    )
                                }),
                        ),
                )
                .when(scroll_state.bottom_shown, |area| {
                    area.child(self.thread_bottom_button(cx))
                });
            content = content.child(thread_area);
            content = content.child(
                div()
                    .flex_shrink_0()
                    .px(design(24.))
                    .pb(design(16.))
                    .flex()
                    .justify_center()
                    .child(self.composer(cx)),
            );
        }
        content
            .when(!self.quick.is_quick, |s| {
                s.child(self.chat_chrome(window, cx))
            })
            .child(self.plan_island(cx))
            .child(self.helper_island(cx))
            .into_any_element()
    }

    fn usage_peek_popover(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let today = chrono::Local::now().date_naive();
        let ledger = scoria::usage::Usage(self.store.clone()).read().ok();
        let periods = ledger.as_ref().map(|l| l.totals(30, today));
        let mut rows = Vec::new();
        for provider in ["chatgpt", "deepseek", "openrouter"] {
            let tokens = periods
                .as_ref()
                .and_then(|map| map.get(provider))
                .map(|t| t.tokens as u64)
                .unwrap_or(0);
            if tokens > 0 {
                rows.push(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(design(12.5))
                        .child(
                            div()
                                .text_color(rgb(p.text))
                                .child(self.t(&format!("usage.name.{provider}"))),
                        )
                        .child(self.hint(format!("{tokens} tok")))
                        .into_any_element(),
                );
            }
        }
        if rows.is_empty() {
            rows.push(self.hint(self.t("usage.none")));
        }
        div()
            .id("usage-peek")
            .absolute()
            .left(design(8.))
            .bottom(design(48.))
            .w(design(220.))
            .rounded(design(14.))
            .border(design(1.))
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .p(design(12.))
            .flex()
            .flex_col()
            .gap(design(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(design(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text))
                            .child(self.t("settings.usage")),
                    )
                    .child(
                        div()
                            .id("usage-peek-all")
                            .role(Role::Button)
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(design(4.))
                            .text_size(design(12.5))
                            .text_color(rgb(p.muted))
                            .child("All")
                            .child(
                                svg()
                                    .path("chevron-right.svg")
                                    .size(design(11.))
                                    .text_color(rgb(p.muted)),
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.command(Command::Settings("usage".into()), window, cx)
                            })),
                    ),
            )
            .children(rows)
            .into_any_element()
    }

    fn agent_line_status(&self) -> String {
        if let Some(last_tool) = self
            .conversation
            .messages
            .iter()
            .rev()
            .find(|m| m["role"] == "tool")
            && let Some(name) = last_tool["name"].as_str()
        {
            return format!("Running {name}…");
        }
        let thought = self
            .conversation
            .messages
            .last()
            .and_then(|m| m["thinking"].as_str().or_else(|| m["thoughts"].as_str()))
            .unwrap_or("")
            .trim();
        if let Some(start) = thought.rfind("**") {
            let before = &thought[..start];
            if let Some(open) = before.rfind("**") {
                let heading = thought[open + 2..start].trim();
                if !heading.is_empty() {
                    return heading.chars().take(70).collect();
                }
            }
        }
        if let Some(line) = thought.lines().rev().find(|l| !l.trim().is_empty()) {
            let clean = line.trim().trim_matches('*').trim();
            if clean.len() >= 8 {
                return clean.chars().take(70).collect();
            }
        }
        self.t("agent.thinking")
    }

    fn step_settings_focus(&self, reverse: bool, window: &mut Window, cx: &mut Context<Self>) {
        let inside = &self.switch_focus["settings-dialog"];
        let mut seen = Vec::new();
        loop {
            if reverse {
                window.focus_prev(cx)
            } else {
                window.focus_next(cx)
            }
            if inside.contains_focused(window, cx) {
                break;
            }
            let focused = window.focused(cx);
            if seen.contains(&focused) {
                window.focus(&self.switch_focus["settings-tab"], cx);
                break;
            }
            seen.push(focused);
        }
    }
    fn settings_view(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let light = p.surface == 0xffffff;
        let basalt = self.prefs.theme == "basalt";
        let foreground = if light {
            0
        } else if basalt {
            0xe9ecee
        } else {
            0xffffff
        };
        let primary = rgba((foreground << 8) | 235);
        let secondary = rgba((foreground << 8) | 166);
        let contour = if light {
            0xffffff
        } else if basalt {
            0x262e36
        } else {
            0x202020
        };
        let outer = if light {
            rgba(0x1e30581a)
        } else {
            rgba(if basalt { 0x00000094 } else { 0x00000080 })
        };
        let scale = self.size_state.zoom;
        let rim = vec![
            BoxShadow {
                color: rgb(contour).into(),
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(1.5 * scale),
                inset: true,
            },
            BoxShadow {
                color: outer.into(),
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(1.5 * scale),
                inset: false,
            },
        ];
        let active = if light {
            0xeaeaea
        } else if basalt {
            0x2a333c
        } else {
            0x2b2e36
        };
        // Opaque fallback for overlays.css' blurred glass, sampled on the default
        // theme scenes. Sampling the live backdrop remains separate renderer work.
        let ground = if light {
            0xd1d1d1
        } else if basalt {
            0x3b4147
        } else {
            0x3d3d3d
        };
        let page = self.settings.as_deref().unwrap_or("general");
        let nav = div()
            .w(design(180.))
            .flex_shrink_0()
            .px(design(10.))
            .pt(design(18.))
            .flex()
            .flex_col()
            .gap(design(4.))
            .child(
                div()
                    .h(design(32.))
                    .px(design(12.))
                    .mb(design(6.))
                    .flex()
                    .items_center()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(design(15.))
                    .child(self.t("settings")),
            )
            .children(TABS.into_iter().map(|tab| {
                let title = self.t(&format!("settings.{tab}"));
                let name = tab.to_owned();
                div()
                    .id(SharedString::from(format!("tab-{tab}")))
                    .role(Role::Tab)
                    .aria_label(title.clone())
                    .aria_selected(page == tab)
                    .when(page == tab, |s| {
                        s.track_focus(&self.switch_focus["settings-tab"])
                            .tab_stop(true)
                    })
                    .h(design(34.))
                    .pl(design(10.))
                    .pr(design(12.))
                    .flex()
                    .items_center()
                    .gap(design(10.))
                    .rounded(design(17.))
                    .cursor_pointer()
                    .text_size(design(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if page == tab { primary } else { secondary })
                    .when(page == tab, |s| s.bg(rgb(active)))
                    .hover(move |s| s.bg(rgb(p.raised)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.command(Command::Page(name.clone()), window, cx);
                        window.focus(&this.switch_focus["settings-tab"], cx);
                    }))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                        let step = match event.keystroke.key.as_str() {
                            "down" => 1,
                            "up" => -1,
                            _ => return,
                        };
                        cx.stop_propagation();
                        let at = TABS
                            .iter()
                            .position(|tab| Some(*tab) == this.settings.as_deref())
                            .unwrap_or(0) as isize;
                        this.command(
                            Command::Page(
                                TABS[(at + step).rem_euclid(TABS.len() as isize) as usize].into(),
                            ),
                            window,
                            cx,
                        );
                        window.focus(&this.switch_focus["settings-tab"], cx);
                    }))
                    .child(
                        svg()
                            .path(SharedString::from(format!("{tab}.svg")))
                            .size(design(17.))
                            .text_color(if page == tab { primary } else { secondary }),
                    )
                    .child(title)
                    .into_any_element()
            }));
        let body = self.settings_body(page, window, cx);
        let settings_surface = scoria::theme_preview::colors(if light {
            "light"
        } else if basalt {
            "basalt"
        } else {
            "dark"
        })
        .expect("resolved settings theme")
        .ground;
        let scroll_handle = self.settings_scroll.read(cx).handle.clone();
        self.settings_scroll.read(cx).color.set(foreground);
        self.settings_scroll
            .read(cx)
            .background
            .set(settings_surface);
        self.settings_scroll.read(cx).alpha.set(if light {
            (0.32, 0.6)
        } else if basalt {
            (0.38, 0.65)
        } else {
            (0.25, 0.55)
        });
        let scroll_wheel = self.settings_scroll.clone();
        div()
            .id("settings-dialog")
            .role(Role::Dialog)
            .aria_label(self.t("settings"))
            .track_focus(&self.switch_focus["settings-dialog"])
            .tab_group()
            .tab_stop(false)
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(if light {
                0x00000033
            } else if basalt {
                0x080a0c94
            } else {
                0x00000080
            }))
            .occlude()
            .child(
                div()
                    .w(design(780.))
                    .relative()
                    .max_w(relative(0.96))
                    .h(design(640.))
                    .max_h(relative(0.94))
                    .flex()
                    .text_color(primary)
                    .bg(rgb(ground))
                    .rounded(design(20.))
                    .shadow(vec![
                        BoxShadow {
                            color: rgba(if light { 0x141e3c1f } else { 0xffffff29 }).into(),
                            offset: point(px(0.), px(0.)),
                            blur_radius: px(0.),
                            spread_radius: px(0.6 * scale),
                            inset: true,
                        },
                        BoxShadow {
                            color: rgba(if light { 0x00000025 } else { 0x00000073 }).into(),
                            offset: point(px(0.), px(24. * scale)),
                            blur_radius: px(64. * scale),
                            spread_radius: px(0.),
                            inset: false,
                        },
                    ])
                    .overflow_hidden()
                    .child(nav)
                    .child(
                        div()
                            .id(SharedString::from(format!("settings-scroll-{page}")))
                            .flex_1()
                            .min_w_0()
                            .m(design(8.))
                            .ml_0()
                            .px(design(24.))
                            .pt(design(10.))
                            .pb(design(24.))
                            .overflow_y_scroll()
                            .track_scroll(&scroll_handle)
                            .on_scroll(move |event, window, cx| {
                                scroll_wheel
                                    .update(cx, |scroll, cx| scroll.wheel(event, window, cx))
                            })
                            .bg(rgb(settings_surface))
                            .rounded(design(12.))
                            .shadow(rim)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .h(design(32.))
                                    .mb(design(8.))
                                    .mr(design(-14.))
                                    .child(
                                        div()
                                            .text_size(design(17.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(self.t(&format!("settings.{page}"))),
                                    )
                                    .child(
                                        div()
                                            .id("close-settings")
                                            .focusable()
                                            .tab_stop(true)
                                            .role(Role::Button)
                                            .aria_label(self.t("button.close"))
                                            .size(design(32.))
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded_full()
                                            .cursor_pointer()
                                            .text_color(secondary)
                                            .hover(move |s| s.text_color(primary))
                                            .focus_visible(move |s| {
                                                s.shadow(vec![BoxShadow {
                                                    color: rgba((foreground << 8) | 89).into(),
                                                    offset: point(px(0.), px(0.)),
                                                    blur_radius: px(0.),
                                                    spread_radius: px(2. * scale),
                                                    inset: true,
                                                }])
                                            })
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.command(Command::Close, window, cx)
                                            }))
                                            .on_key_down(cx.listener(
                                                |this, event: &KeyDownEvent, window, cx| {
                                                    if matches!(
                                                        event.keystroke.key.as_str(),
                                                        "enter" | "space"
                                                    ) {
                                                        cx.stop_propagation();
                                                        this.command(Command::Close, window, cx)
                                                    }
                                                },
                                            ))
                                            .child(
                                                svg()
                                                    .path("settings-close.svg")
                                                    .size(design(22.))
                                                    .text_color(secondary),
                                            ),
                                    ),
                            )
                            .children(body),
                    )
                    .child(self.settings_scroll.clone()),
            )
            .when(page == "rules", |dialog| {
                dialog.children(self.rules_popover(window, cx))
            })
            .into_any_element()
    }

    fn settings_body(&self, page: &str, window: &Window, cx: &Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let p = self.palette();
        match page {
            "general" => {
                out.push(self.hint(self.t("settings.general.lead")));
                out.push(self.block(vec![
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(self.label(self.t("settings.language")))
                            .child(
                                div()
                                    .id("language")
                                    .focusable()
                                    .tab_stop(true)
                                    .role(Role::Button)
                                    .h(design(34.))
                                    .px(design(14.))
                                    .rounded(design(999.))
                                    .border(design(1.))
                                    .border_color(rgb(p.border))
                                    .bg(rgb(p.raised))
                                    .flex()
                                    .items_center()
                                    .gap(design(8.))
                                    .text_size(design(13.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .hover(move |s| s.border_color(rgb(p.muted)))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.command(Command::LanguageMenu, window, cx)
                                    }))
                                    .child(
                                        scoria::localization::LANGUAGES
                                            .iter()
                                            .find(|language| language.code == self.prefs.language)
                                            .map(|language| language.name)
                                            .unwrap_or("English"),
                                    )
                                    .child(
                                        svg()
                                            .path("rules/arrows.svg")
                                            .size(design(12.))
                                            .text_color(rgb(p.muted)),
                                    ),
                            )
                            .into_any_element(),
                        self.hint(self.t("settings.language.hint")),
                    ]));
                out.push(self.block(vec![
                        self.label(self.t("settings.compact")),
                        self.hint(self.t("settings.compact.hint")),
                        div()
                            .flex()
                            .gap(design(6.))
                            .children(
                                [0.75, 0.8, 0.85, 0.9, 0.95, 0.]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, value)| {
                                        div()
                                            .id(SharedString::from(format!("compact-{i}")))
                                            .h(design(30.))
                                            .flex()
                                            .items_center()
                                            .px(design(12.))
                                            .cursor_pointer()
                                            .text_size(design(13.))
                                            .border(design(1.))
                                            .border_color(rgb(if self.prefs.compact_at == value {
                                                p.muted
                                            } else {
                                                p.border
                                            }))
                                            .rounded(design(8.))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.command(Command::Compact(value), window, cx)
                                            }))
                                            .child(if value > 0. {
                                                format!("{}%", (value * 100.) as i32)
                                            } else {
                                                self.t("settings.compact.manual")
                                            })
                                            .into_any_element()
                                    }),
                            )
                            .into_any_element(),
                    ]));
                out.push(self.block(vec![
                    self.label(self.t("settings.instructions")),
                    self.hint(self.t("settings.instructions.hint")),
                    self.field("instructions", 116.),
                ]));
                out.push(self.context_files_view(cx));
                out.push(self.quick_settings(cx));
                out.push(self.awake_settings(cx));
                out.push(self.web_settings(cx));
                out.push(self.block(vec![
                    self.label(self.t("settings.danger")),
                    self.hint(self.t("settings.danger.hint")),
                    div()
                        .pt(design(4.))
                        .flex()
                        .child(
                            div()
                                .id("delete-all")
                                .role(Role::Button)
                                .focusable()
                                .tab_stop(true)
                                .h(design(34.))
                                .px(design(16.))
                                .rounded_full()
                                .bg(rgb(p.raised))
                                .flex()
                                .items_center()
                                .text_size(design(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(p.text))
                                .cursor_pointer()
                                .child(self.t("settings.danger.deleteAll"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.command(Command::DeleteAll(false), window, cx)
                                })),
                        )
                        .into_any_element(),
                ]));
                if self.confirm_delete {
                    out.push(self.block(vec![
                        self.label(self.t("settings.danger.ask")),
                        self.button(
                            "confirm-delete",
                            self.t("settings.danger.yes"),
                            Command::DeleteAll(true),
                            cx,
                        ),
                    ]));
                }
            }
            "composer" => {
                out.push(self.hint(self.t("settings.composer.lead")));
                out.push(self.block(vec![
                        self.switch_row(
                            &self.t("settings.composer.predictions"),
                            "predictions",
                            self.prefs.predictions,
                            cx,
                        ),
                        div()
                            .bg(rgb(p.raised))
                            .rounded(design(16.))
                            .border(design(1.))
                            .border_color(rgb(p.border))
                            .p(design(18.))
                            .flex()
                            .flex_col()
                            .gap(design(16.))
                            .child(
                                div()
                                    .flex()
                                    .items_start()
                                    .gap(design(10.))
                                    .child(
                                        svg()
                                            .path("sidebar-ghost.svg")
                                            .size(design(14.))
                                            .mt(design(2.))
                                            .text_color(rgb(p.muted)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .flex()
                                            .flex_col()
                                            .gap(design(8.))
                                            .child(
                                                div()
                                                    .w(relative(0.86))
                                                    .h(design(6.))
                                                    .rounded(design(999.))
                                                    .bg(rgb(p.border)),
                                            )
                                            .child(
                                                div()
                                                    .w(relative(0.72))
                                                    .h(design(6.))
                                                    .rounded(design(999.))
                                                    .bg(rgb(p.border)),
                                            )
                                            .child(
                                                div()
                                                    .w(relative(0.38))
                                                    .h(design(6.))
                                                    .rounded(design(999.))
                                                    .bg(rgb(p.border)),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .rounded(design(14.))
                                    .border(design(1.))
                                    .border_color(rgb(p.border))
                                    .bg(rgb(p.surface))
                                    .p(design(12.))
                                    .flex()
                                    .flex_col()
                                    .gap(design(12.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(design(8.))
                                            .child(
                                                div()
                                                    .text_size(design(13.))
                                                    .text_color(rgb(p.muted))
                                                    .child("Now add the rear pads too"),
                                            )
                                            .child(
                                                div()
                                                    .px(design(6.))
                                                    .py(design(2.))
                                                    .rounded(design(5.))
                                                    .border(design(1.))
                                                    .border_color(rgb(p.border))
                                                    .text_size(design(10.5))
                                                    .text_color(rgb(p.muted))
                                                    .child("Tab"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                svg()
                                                    .path("composer-plus.svg")
                                                    .size(design(15.))
                                                    .text_color(rgb(p.muted)),
                                            )
                                            .child(
                                                div()
                                                    .size(design(24.))
                                                    .rounded(design(999.))
                                                    .bg(rgba((p.accent << 8) | 0x66))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(
                                                        svg()
                                                            .path("ask-send.svg")
                                                            .size(design(12.))
                                                            .text_color(rgb(p.accent)),
                                                    ),
                                            ),
                                    ),
                            )
                            .into_any_element(),
                        self.hint(self.t("settings.composer.predictions.hint")),
                        self.hint(self.t("settings.composer.predictions.cost")),
                    ]));
            }
            "notifications" => {
                out.push(self.notification_settings(cx));
            }
            "memory" => {
                let memory = scoria::memory::Memory::load(&self.store).unwrap_or_default();
                out.push(self.hint(self.t("settings.memory.lead")));
                out.push(self.block(vec![
                    self.switch_row(&self.t("settings.memory.switch"), "memory", memory.on, cx),
                    self.hint(self.t("settings.memory.hint")),
                ]));
                if memory.items.is_empty() {
                    out.push(self.block(vec![self.hint(self.t("settings.memory.empty"))]));
                }
                let mut rows = Vec::new();
                for record in memory.items.iter() {
                    let id = record["id"].as_str().unwrap_or_default().to_owned();
                    let text = record["text"].as_str().unwrap_or_default().to_owned();
                    let row = div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(design(8.))
                        .py(design(10.))
                        .when(!memory.on, |s| s.opacity(0.4));
                    rows.push(if memory.on {
                        let content = if self.memory_edit.as_deref() == Some(id.as_str()) {
                            div()
                                .flex_1()
                                .min_w_0()
                                .h(design(34.))
                                .flex()
                                .items_center()
                                .child(self.inputs["memory-edit"].clone())
                                .into_any_element()
                        } else {
                            let edit_id = id.clone();
                            div()
                                .id(SharedString::from(format!("edit-memory-{id}")))
                                .focusable()
                                .tab_stop(true)
                                .role(Role::Button)
                                .aria_label(format!("{}: {text}", self.t("settings.memory.record")))
                                .flex_1()
                                .min_w_0()
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.command(Command::EditMemory(edit_id.clone()), window, cx)
                                }))
                                .child(text.clone())
                                .into_any_element()
                        };
                        row.child(content)
                            .child(self.icon_button(
                                format!("remove-memory-{id}"),
                                self.t("chat.delete"),
                                "settings-close.svg",
                                13.,
                                Command::RemoveMemory(id),
                                cx,
                            ))
                            .into_any_element()
                    } else {
                        row.child(text).into_any_element()
                    });
                }
                if !rows.is_empty() {
                    out.push(div().flex().flex_col().children(rows).into_any_element());
                }
                if memory.on && !memory.full() {
                    out.push(self.field("memory", 60.));
                    if !self.input_text("memory", cx).trim().is_empty() {
                        out.push(self.button(
                            "add-memory",
                            self.t("button.add"),
                            Command::Remember,
                            cx,
                        ));
                    }
                }
                if memory.items.is_empty() {
                    out.push(
                        div()
                            .pt(design(6.))
                            .child(
                                div()
                                    .px(design(14.))
                                    .h(design(34.))
                                    .rounded(design(999.))
                                    .bg(rgb(p.raised))
                                    .opacity(0.45)
                                    .flex()
                                    .items_center()
                                    .w(design(150.))
                                    .justify_center()
                                    .text_size(design(13.))
                                    .text_color(rgb(p.muted))
                                    .child(self.t("settings.memory.clear")),
                            )
                            .into_any_element(),
                    );
                } else {
                    if self.memory_clear_confirm {
                        out.push(
                            div()
                                .flex()
                                .items_center()
                                .flex_wrap()
                                .gap(design(8.))
                                .py(design(6.))
                                .child(
                                    div()
                                        .text_size(design(13.5))
                                        .font_weight(FontWeight(500.))
                                        .child(self.t("settings.memory.clear.ask")),
                                )
                                .child(self.button(
                                    "clear-memory-yes",
                                    self.t("settings.memory.clear.yes"),
                                    Command::ConfirmClearMemory(true),
                                    cx,
                                ))
                                .child(self.button(
                                    "clear-memory-no",
                                    self.t("settings.memory.clear.no"),
                                    Command::ConfirmClearMemory(false),
                                    cx,
                                ))
                                .into_any_element(),
                        );
                    } else {
                        out.push(self.button(
                            "clear-memory",
                            self.t("settings.memory.clear"),
                            Command::ClearMemory,
                            cx,
                        ));
                    }
                }
            }
            "rules" => {
                out.extend(self.rules_settings(window, cx));
            }
            "providers" => {
                if self.provider_page.as_deref() == Some("copilot") {
                    return self.copilot_settings(cx);
                }
                if self.provider_page.as_deref() == Some("openai") {
                    return self.openai_settings(cx);
                }
                if self.provider_page.as_deref() == Some("antigravity") {
                    return self.antigravity_settings(cx);
                }
                if let Some(id) = self
                    .provider_page
                    .as_deref()
                    .filter(|id| scoria::provider_card::managed(id))
                {
                    return if id == "basalt" {
                        self.basalt_settings(cx)
                    } else {
                        self.provider_card_settings(id, cx)
                    };
                }
                if let Some(id) = self
                    .provider_page
                    .as_deref()
                    .filter(|id| matches!(*id, "opencode" | "opencode-go"))
                {
                    return self.opencode_settings(id, cx);
                }
                if let Some(id) = &self.provider_page {
                    out.push(self.button(
                        "all-providers",
                        format!("‹ {}", self.t("settings.back")),
                        Command::Page("providers".into()),
                        cx,
                    ));
                    if let Some(config) = self.providers.get(id) {
                        out.push(self.block(vec![
                            self.label(config.name.clone()),
                            self.hint(self.t("settings.provider.connectHint")),
                        ]));
                    }
                    if id == "basalt" {
                        out.extend(self.basalt_settings(cx));
                    }
                    if matches!(id.as_str(), "openai" | "chatgpt") {
                        out.extend(self.chatgpt_settings(cx));
                    }
                    if id == "copilot" {
                        out.extend(self.copilot_settings(cx));
                    }
                    if id == "antigravity" {
                        out.extend(self.antigravity_settings(cx));
                    }
                    if id != "chatgpt" {
                        out.push(self.block(vec![
                            self.label(if matches!(id.as_str(), "copilot" | "antigravity") {
                                self.t("settings.provider.cli")
                            } else {
                                self.t("settings.provider.address")
                            }),
                            self.field("base_url", 52.),
                        ]));
                        out.push(self.block(vec![
                            self.label(self.t("settings.provider.key")),
                            self.field("api_key", 52.),
                            self.hint(if id == "antigravity" {
                                self.t("settings.provider.keyHint.cli")
                            } else {
                                self.t("settings.provider.keyHint")
                            }),
                        ]));
                        out.push(self.block(vec![
                            self.label(self.t("settings.provider.model")),
                            self.field("provider_model", 52.),
                        ]));
                        if matches!(id.as_str(), "local" | "basalt" | "custom") {
                            out.push(self.block(vec![
                                self.label(self.t(&format!("settings.{id}.context"))),
                                self.hint(self.t(&format!("settings.{id}.context.hint"))),
                                self.field("provider_context", 52.),
                            ]));
                        }
                        out.push(
                            div()
                                .flex()
                                .gap(design(8.))
                                .child(self.button(
                                    "save-provider",
                                    self.t("style.save"),
                                    Command::SaveProvider,
                                    cx,
                                ))
                                .child(self.button(
                                    "discover-models",
                                    self.t("settings.provider.check"),
                                    Command::DiscoverModels,
                                    cx,
                                ))
                                .into_any_element(),
                        );
                    }
                    for (i, model) in self.models.iter().enumerate() {
                        if model["provider"] != id.as_str() {
                            continue;
                        }
                        if let Some(id) = model["id"].as_str() {
                            out.push(self.button(
                                format!("provider-model-{i}"),
                                id.to_owned(),
                                Command::SelectModel(id.into()),
                                cx,
                            ));
                        }
                    }
                } else {
                    out.push(self.hint(self.t("settings.lead")));
                    let cards = [
                        (
                            "openai",
                            "OpenAI",
                            "ChatGPT or an API key",
                            "openai",
                            p.text,
                        ),
                        (
                            "anthropic",
                            "Anthropic",
                            "Claude with an API key",
                            "anthropic",
                            0xd97757,
                        ),
                        ("deepseek", "DeepSeek", "API key", "deepseek", 0x5786fe),
                        (
                            "openrouter",
                            "OpenRouter",
                            "Hundreds of models, one key",
                            "openrouter",
                            0x94a3b8,
                        ),
                        (
                            "opencode-go",
                            "OpenCode Go",
                            "Subscription",
                            "opencode",
                            p.text,
                        ),
                        (
                            "opencode",
                            "OpenCode",
                            "Paid from your balance",
                            "opencode",
                            p.text,
                        ),
                        (
                            "copilot",
                            "GitHub Copilot",
                            "Through Copilot CLI",
                            "copilot",
                            p.text,
                        ),
                        (
                            "antigravity",
                            "Antigravity",
                            "Through agy CLI",
                            "antigravity",
                            p.text,
                        ),
                        (
                            "basalt",
                            "Basalt",
                            "Local Blackwell engine",
                            "basalt",
                            0xf2662b,
                        ),
                        ("local", "Local models", "Ollama, LM Studio", "", p.text),
                        (
                            "custom",
                            "Custom API",
                            "Any OpenAI-style address",
                            "",
                            p.text,
                        ),
                    ];
                    out.push(
                        div()
                            .grid()
                            .grid_cols(3)
                            .gap(design(4.))
                            .mx(design(-14.))
                            .mt(design(24.))
                            .children(cards.into_iter().map(|(id, name, hint, mark, color)| {
                                let target = id.to_owned();
                                let ordinary = scoria::provider_card::managed(id);
                                let (connected, word) = if id == "copilot" {
                                    self.copilot_word()
                                } else if ordinary {
                                    self.provider_card_word(id)
                                } else {
                                    (false, String::new())
                                };
                                let name = if id == "local" {
                                    self.t("settings.local.name")
                                } else if id == "custom" {
                                    self.t("settings.custom.short")
                                } else {
                                    name.to_owned()
                                };
                                let hint = if connected {
                                    word
                                } else if ordinary {
                                    self.t(&format!("settings.sub.{id}"))
                                } else {
                                    hint.to_owned()
                                };
                                div()
                                    .id(SharedString::from(format!("provider-{id}")))
                                    .focusable()
                                    .tab_stop(true)
                                    .role(Role::Button)
                                    .aria_label(name.clone())
                                    .h(design(114.))
                                    .p(design(14.))
                                    .rounded(design(18.))
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(rgb(p.raised)))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.command(Command::Provider(target.clone()), window, cx)
                                    }))
                                    .child(
                                        div()
                                            .h(design(30.))
                                            .mb(design(12.))
                                            .when(!mark.is_empty(), |s| {
                                                s.child(
                                                    div()
                                                        .relative()
                                                        .size(design(26.))
                                                        .child(
                                                            svg()
                                                                .path(SharedString::from(format!(
                                                                    "brand-{mark}.svg"
                                                                )))
                                                                .size(design(26.))
                                                                .text_color(rgb(color)),
                                                        )
                                                        .when(id == "opencode-go", |s| {
                                                            s.child(
                                                                div()
                                                                    .absolute()
                                                                    .right(design(-6.))
                                                                    .bottom(design(-2.))
                                                                    .px(design(3.))
                                                                    .h(design(11.))
                                                                    .rounded(design(3.))
                                                                    .bg(rgb(p.text))
                                                                    .text_color(rgb(p.surface))
                                                                    .text_size(design(8.))
                                                                    .font_weight(FontWeight::BOLD)
                                                                    .flex()
                                                                    .items_center()
                                                                    .justify_center()
                                                                    .child("Go"),
                                                            )
                                                        }),
                                                )
                                            })
                                            .when(mark.is_empty(), |s| {
                                                s.child(
                                                    svg()
                                                        .path(if id == "local" {
                                                            "approval-terminal.svg"
                                                        } else {
                                                            "approval-globe.svg"
                                                        })
                                                        .size(design(26.))
                                                        .text_color(rgb(color)),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(design(14.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(name),
                                    )
                                    .child(
                                        div()
                                            .mt(design(2.))
                                            .text_size(design(12.))
                                            .line_height(design(17.))
                                            .text_color(rgb(p.muted))
                                            .when(connected, |style| {
                                                style.text_color(rgb(0x69b991))
                                            })
                                            .child(hint),
                                    )
                                    .into_any_element()
                            }))
                            .into_any_element(),
                    );
                }
            }
            "mcp" => {
                out.extend(self.mcp_settings(cx));
            }
            "usage" => {
                out.extend(self.usage_settings(cx));
            }
            "appearance" => {
                out.push(self.hint(self.t("settings.appearance.lead")));
                out.push(self.theme_settings(window, cx));
                out.extend(self.look_settings(cx));
                out.push(self.backdrop_settings(window, cx));
                out.push(self.size_settings(window, cx));
                out.push(self.block(vec![
                        div()
                            .flex()
                            .items_start()
                            .justify_between()
                            .gap(design(18.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(design(4.))
                                    .child(self.label(self.t("settings.width")))
                                    .child(self.hint(self.t("settings.width.hint"))),
                            )
                            .child(div().flex().items_center().gap(design(6.)).children(
                                ["narrow", "wide", "full"].into_iter().map(|w| {
                                    let active = self.prefs.width == w;
                                    let val: SharedString = w.into();
                                    div()
                                        .id(SharedString::from(format!("width-{w}")))
                                        .role(Role::Button)
                                        .focusable()
                                        .tab_stop(true)
                                        .h(design(32.))
                                        .px(design(14.))
                                        .rounded_full()
                                        .bg(rgb(if active { p.accent } else { p.raised }))
                                        .text_color(rgb(if active { p.on_accent } else { p.text }))
                                        .text_size(design(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .child(self.t(&format!("settings.width.{w}")))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.command(
                                                Command::Width(val.to_string()),
                                                window,
                                                cx,
                                            )
                                        }))
                                        .into_any_element()
                                }),
                            ))
                            .into_any_element(),
                    ]));
                out.push(self.block(vec![
                    div()
                        .flex()
                        .items_start()
                        .justify_between()
                        .gap(design(18.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(design(4.))
                                .child(self.label(self.t("settings.transparency")))
                                .child(self.hint(self.t("settings.transparency.hint"))),
                        )
                        .child(
                            div()
                                .id("switch-transparency")
                                .role(Role::Button)
                                .focusable()
                                .tab_stop(true)
                                .h(design(32.))
                                .px(design(14.))
                                .rounded_full()
                                .bg(rgb(p.raised))
                                .text_color(rgb(p.text))
                                .text_size(design(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .child(if self.prefs.transparency {
                                    "Hide"
                                } else {
                                    "Show"
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.command(Command::Toggle("transparency".into()), window, cx)
                                })),
                        )
                        .into_any_element(),
                ]));
            }
            "about" => out.extend(self.about_settings(cx)),
            _ => {}
        }
        if !self.status.is_empty() {
            out.push(self.block(vec![self.hint(self.status.clone())]));
        }
        out
    }

    fn overlay_view(&self, overlay: &str, cx: &Context<Self>) -> AnyElement {
        if matches!(overlay, "protect" | "protection" | "password-changing") {
            return self.protection_view(overlay, cx);
        }
        if overlay == "economy" {
            return self.economy_view(cx);
        }
        if overlay == "skills" {
            return self.skills_view(cx);
        }
        if overlay == "effort" {
            return self.effort_view(cx);
        }
        if overlay == "models" {
            return self.model_picker_view(cx);
        }
        if overlay == "model-confirm" {
            return self.model_confirm_view(cx);
        }
        let p = self.palette();
        let mut children = if overlay == "search" {
            Vec::new()
        } else {
            vec![
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(self.label(match overlay {
                        "search" => self.t("search.label"),
                        "models" => self.t("model"),
                        "notes" => self.t("notes.title"),
                        "unlock" => self.t("unlock.title"),
                        "language" => self.t("settings.language"),
                        _ => overlay.to_owned(),
                    }))
                    .child(self.icon_button(
                        "close-overlay",
                        "",
                        "settings-close.svg",
                        14.,
                        Command::Close,
                        cx,
                    ))
                    .into_any_element(),
            ]
        };
        match overlay {
            "language" => {
                for language in scoria::localization::LANGUAGES {
                    let active = language.code == self.prefs.language;
                    let code: SharedString = language.code.into();
                    children.push(
                        div()
                            .id(SharedString::from(format!("language-{}", language.code)))
                            .role(Role::Button)
                            .h(design(32.))
                            .px(design(10.))
                            .rounded(design(8.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .hover(move |s| s.bg(rgb(p.raised)))
                            .child(div().text_size(design(13.5)).child(language.name))
                            .when(active, |s| {
                                s.child(
                                    svg()
                                        .path("check.svg")
                                        .size(design(14.))
                                        .text_color(rgb(p.accent)),
                                )
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.command(Command::Language(code.to_string()), window, cx)
                            }))
                            .into_any_element(),
                    );
                }
            }
            "chat-menu" => {
                if self.can_reset_permissions() {
                    children.push(self.button(
                        "reset-permissions",
                        self.t("approve.reset"),
                        Command::ResetPermissions,
                        cx,
                    ));
                }
                children.extend([
                    self.button("pin-chat", self.t("chat.menu.pin"), Command::Pin, cx),
                    self.button(
                        "archive-chat",
                        self.t("chat.menu.archive"),
                        Command::Archive,
                        cx,
                    ),
                    self.button("trash-chat", self.t("chat.menu.trash"), Command::Trash, cx),
                    self.button("restore-chat", self.t("chat.restore"), Command::Restore, cx),
                    self.button(
                        "menu-compare",
                        self.t("multi.add"),
                        Command::MultiTogglePicker,
                        cx,
                    ),
                    self.button(
                        "menu-side-chat",
                        self.t("stats.mini"),
                        Command::ToggleMiniChat,
                        cx,
                    ),
                    self.button("menu-stats", self.t("add.stats"), Command::PostStats, cx),
                ]);
                if !self.temporary {
                    let protected = self.active.as_ref().is_some_and(|id| {
                        self.library
                            .chats
                            .iter()
                            .any(|chat| &chat.id == id && chat.extra.contains_key("lock"))
                    });
                    children.push(self.button(
                        "password-menu",
                        self.t(if protected {
                            "chat.protected"
                        } else {
                            "chat.lock"
                        }),
                        Command::PasswordMenu,
                        cx,
                    ));
                }
                if self
                    .active
                    .as_ref()
                    .is_some_and(|id| self.unlocked.contains_key(id))
                {
                    children.push(self.button(
                        "relock-chat",
                        self.t("chat.menu.lock"),
                        Command::Relock,
                        cx,
                    ));
                }
                children.extend(self.chat_export_actions(cx));
                if !self.quick.is_quick && !self.temporary_chat() && self.active.is_some() {
                    children.push(self.button(
                        "fork-chat",
                        self.t("chat.fork"),
                        Command::Message(message_actions::MessageAction::ForkChat),
                        cx,
                    ));
                }
            }
            "search" => {
                children.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(design(8.))
                        .pb(design(8.))
                        .border_b(design(1.))
                        .border_color(rgb(p.border))
                        .child(
                            svg()
                                .path("bubble.svg")
                                .size(design(16.))
                                .text_color(rgb(p.muted)),
                        )
                        .child(div().flex_1().child(self.inputs["search"].clone()))
                        .into_any_element(),
                );
                let q = self.input_text("search", cx).to_lowercase();
                for chat in &self.library.chats {
                    if !chat.temporary
                        && self.workspace_matches(chat)
                        && !chat.archived
                        && !chat.trashed
                        && (!chat.extra.contains_key("lock")
                            || self.unlocked.contains_key(&chat.id))
                        && (q.is_empty() || chat.title.to_lowercase().contains(&q))
                    {
                        let id = chat.id.clone();
                        children.push(
                            div()
                                .id(SharedString::from(format!("search-{}", chat.id)))
                                .role(Role::Button)
                                .h(design(34.))
                                .px(design(8.))
                                .rounded(design(8.))
                                .flex()
                                .items_center()
                                .justify_between()
                                .cursor_pointer()
                                .hover(move |s| s.bg(rgb(p.raised)))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(design(8.))
                                        .child(
                                            svg()
                                                .path("bubble.svg")
                                                .size(design(14.))
                                                .text_color(rgb(p.muted)),
                                        )
                                        .child(
                                            div()
                                                .text_size(design(13.5))
                                                .text_color(rgb(p.text))
                                                .child(chat.title.clone()),
                                        ),
                                )
                                .child(self.hint(self.sidebar_time(chat)))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.command(Command::Open(id.clone()), window, cx)
                                }))
                                .into_any_element(),
                        );
                    }
                }
            }
            "models" => {
                let offered = self.offered_models();
                let models = offered
                    .iter()
                    .enumerate()
                    .filter(|(_, model)| self.opencode_model_available(model))
                    .collect::<Vec<_>>();
                for (i, model) in &models {
                    if let Some(id) = model["id"].as_str() {
                        children.push(self.button(
                            format!("choose-model-{i}"),
                            id.to_owned(),
                            Command::SelectModel(id.into()),
                            cx,
                        ));
                    }
                }
                if models.is_empty() {
                    children.push(self.hint(self.t("model.connectHint")));
                }
                children.push(self.button(
                    "model-settings",
                    self.t("settings.providers"),
                    Command::Settings("providers".into()),
                    cx,
                ));
            }
            "notes" => children.extend(self.notes_view(cx)),
            "unlock" => {
                children.push(self.hint(self.t("lock.enter")));
                children.push(self.field("password", 52.));
                children.push(self.button(
                    "unlock-chat",
                    if self.unlocking {
                        self.t("lock.unlocking")
                    } else {
                        self.t("chat.unlock")
                    },
                    Command::Unlock,
                    cx,
                ));
                if !self.status.is_empty() {
                    children.push(self.hint(self.status.clone()));
                }
            }
            _ => {}
        }
        div()
            .absolute()
            .inset_0()
            .bg(rgba(0x00000070))
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("overlay-panel")
                    .w(design(600.))
                    .max_h(design(600.))
                    .overflow_y_scroll()
                    .p(design(24.))
                    .flex()
                    .flex_col()
                    .gap(design(12.))
                    .rounded(design(20.))
                    .border(design(1.))
                    .border_color(rgb(p.border))
                    .bg(rgb(p.surface))
                    .shadow_lg()
                    .children(children),
            )
            .into_any_element()
    }

    fn secondary_view(&self, cx: &Context<Self>) -> AnyElement {
        if self.view == "browser" {
            return self.browser_view(cx);
        }
        if self.view == "calendar" {
            return self.calendar_view(cx);
        }
        let p = self.palette();
        let title = match self.view.as_str() {
            "calendar" => self.t("cal.title"),
            "skills" => self.t("skills.title"),
            "browser" => self.t("browser.label"),
            "attachments" => self.t("attach.label"),
            "language" => self.t("settings.language"),
            _ => self.t("chats.home"),
        };
        div().flex_1().p(design(32.)).flex().flex_col().gap(design(16.)).text_color(rgb(p.text))
            .child(div().flex().items_center().justify_between().child(div().text_size(design(24.)).child(title.clone())).child(self.button("back-chats",self.t("chats.back"),Command::View("chats".into()),cx)))
            .child(self.hint(format!("The native {title} implementation is pending. The Electron version remains available as the migration reference."))).into_any_element()
    }
}

impl Scoria {
    fn sidebar_shown(&self) -> bool {
        self.sidebar && self.sidebar_docked
    }
}

impl Render for Scoria {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_ask(window, cx);
        self.sync_plan(cx);
        self.sync_mcp_service(cx);
        let previous_zoom = self.size_state.zoom;
        self.size_state.sync(
            window,
            cx,
            !self.is_pane && !self.quick.is_quick,
            self.split_open,
        );
        if previous_zoom != self.size_state.zoom {
            self.rescale_picker();
        }
        self.chrome
            .sidebar_width
            .set(scoria::header_chrome::sidebar_width(
                f32::from(window.viewport_size().width) / self.size_state.zoom,
                None,
            ));
        self.sidebar_docked = f32::from(window.viewport_size().width) / self.size_state.zoom
            - self.sidebar_width()
            - 8.
            >= if self.split_open { 970. } else { 440. };
        if self.sidebar_docked {
            self.chrome.peek = false;
        }
        self.sync_sidebar_routines();
        self.sync_sidebar_privacy(window, cx);
        self.sync_sidebar_split_pairs();
        self.sync_photo_media(window, cx);
        self.sidebar_state.split_room = f32::from(window.viewport_size().width)
            / self.size_state.zoom
            >= 970.
            || !self.split_open
                && f32::from(size_ui::area(window, cx).size.width) / self.size_state.zoom >= 970.;
        if self.settings.is_some() && self.overlay.is_none() && self.focus.is_focused(window) {
            window.focus(&self.switch_focus["settings-tab"], cx);
        }
        let p = self.palette();
        let placeholder = self.t("composer.placeholder");
        self.composer
            .update(cx, |input, cx| input.set_placeholder(placeholder, cx));
        let placeholder = self.t("settings.instructions.placeholder");
        self.inputs["instructions"].update(cx, |input, cx| input.set_placeholder(placeholder, cx));
        for input in self.inputs.values().chain(std::iter::once(&self.composer)) {
            input.update(cx, |input, cx| input.set_colors(p.text, p.muted, cx));
        }
        let main = if matches!(
            self.view.as_str(),
            "chats" | "consumer" | "archive" | "trash"
        ) {
            self.chat_view(window, cx)
        } else {
            self.secondary_view(cx)
        };
        let mut root = div()
            .id("scoria")
            .role(Role::Application)
            .aria_label("Scoria")
            .on_action(cx.listener(|this, _: &SizeLarger, window, cx| {
                cx.stop_propagation();
                this.step_size(1., window, cx)
            }))
            .on_action(cx.listener(|this, _: &SizeSmaller, window, cx| {
                cx.stop_propagation();
                this.step_size(-1., window, cx)
            }))
            .on_action(cx.listener(|this, _: &SizeAuto, _, cx| {
                cx.stop_propagation();
                this.pick_size(scoria::app_size::Choice::Auto, cx)
            }))
            .key_context("Scoria")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .flex()
            .bg(rgb(p.background))
            .text_color(rgb(p.text))
            .font_family(if cfg!(target_os = "linux") {
                "Noto Sans"
            } else if cfg!(target_os = "windows") {
                "Segoe UI"
            } else {
                ".SystemUIFont"
            })
            .text_size(design(15.))
            .on_action(cx.listener(|this, _: &NewChat, w, cx| {
                cx.stop_propagation();
                this.command(Command::New(false), w, cx)
            }))
            .on_action(cx.listener(|this, _: &Settings, w, cx| {
                cx.stop_propagation();
                this.command(Command::Settings("general".into()), w, cx)
            }))
            .on_action(cx.listener(|this, _: &Search, w, cx| {
                cx.stop_propagation();
                this.command(Command::Search, w, cx)
            }))
            .on_action(cx.listener(|this, _: &Dismiss, w, cx| {
                cx.stop_propagation();
                this.command(Command::Close, w, cx)
            }))
            .on_action(cx.listener(|this, _: &FocusNext, w, cx| {
                cx.stop_propagation();
                if this.overlay.as_deref() == Some("models") {
                    this.step_picker(false, w, cx);
                } else if this.settings.is_some() && this.overlay.is_none() {
                    this.step_settings_focus(false, w, cx);
                } else {
                    w.focus_next(cx)
                }
            }))
            .on_action(cx.listener(|this, _: &FocusPrevious, w, cx| {
                cx.stop_propagation();
                if this.overlay.as_deref() == Some("models") {
                    this.step_picker(true, w, cx);
                } else if this.settings.is_some() && this.overlay.is_none() {
                    this.step_settings_focus(true, w, cx);
                } else {
                    w.focus_prev(cx)
                }
            }))
            .child(
                img(SharedString::from(format!(
                    "frame-{}.svg",
                    if self.prefs.theme == "system" {
                        if self.system_dark { "dark" } else { "light" }
                    } else {
                        &self.prefs.theme
                    }
                )))
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ObjectFit::Fill),
            )
            .when(self.sidebar_shown(), |s| s.child(self.sidebar(window, cx)))
            .child(
                div()
                    .id("sidebar-split-target")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .on_drag_move(cx.listener(
                        |this, event: &DragMoveEvent<chat_list::SidebarDrag>, _, cx| {
                            let over = event.event.position.x
                                >= event.bounds.left() + event.bounds.size.width * 0.35
                                && event.bounds.contains(&event.event.position);
                            if this.sidebar_state.drop_over != over {
                                this.sidebar_state.drop_over = over;
                                cx.notify();
                            }
                        },
                    ))
                    .on_drop(
                        cx.listener(|this, drag: &chat_list::SidebarDrag, window, cx| {
                            this.sidebar_drop(drag, window, cx)
                        }),
                    )
                    .drag_over::<chat_list::SidebarDrag>(|style, _, _, _| {
                        style.border(design(2.)).border_color(rgb(0xff8138))
                    })
                    .child(
                        div()
                            .flex_1()
                            .when(self.split_open, |s| {
                                s.flex_basis(relative(self.split_ratio))
                            })
                            .min_w_0()
                            .h_full()
                            .pb(design(8.))
                            .pr(design(8.))
                            .when(!self.sidebar_shown(), |s| s.pl(design(8.)))
                            .child(
                                div()
                                    .size_full()
                                    .relative()
                                    .flex()
                                    .flex_col()
                                    .rounded(design(12.))
                                    .bg(rgb(self.chat_palette().surface))
                                    .overflow_hidden()
                                    .when_some(self.backdrop_image(), |s, image| {
                                        s.child(
                                            div()
                                                .absolute()
                                                .inset_0()
                                                .size_full()
                                                .child(
                                                    img(image)
                                                        .absolute()
                                                        .inset_0()
                                                        .size_full()
                                                        .object_fit(ObjectFit::Cover),
                                                )
                                                .child(div().absolute().inset_0().size_full().bg(
                                                    rgba(
                                                        (self.chat_palette().surface << 8)
                                                            | if self.prefs.theme == "light"
                                                                || (self.prefs.theme == "system"
                                                                    && !self.system_dark)
                                                            {
                                                                158
                                                            } else {
                                                                179
                                                            },
                                                    ),
                                                )),
                                        )
                                    })
                                    .child(main)
                                    .child(self.chrome_main_contour())
                                    .when(!self.status.is_empty(), |s| {
                                        s.child(
                                            div()
                                                .flex_shrink_0()
                                                .px(design(24.))
                                                .py(design(10.))
                                                .text_size(design(13.))
                                                .text_color(rgb(p.muted))
                                                .child(self.status.clone()),
                                        )
                                    }),
                            ),
                    )
                    .when(self.split_open, |s| {
                        s.child(
                            div()
                                .id("split-divider")
                                .w(design(6.))
                                .h_full()
                                .flex_shrink_0()
                                .cursor(CursorStyle::ResizeLeftRight)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.split_dragging = true;
                                        cx.stop_propagation();
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .flex_basis(relative(1. - self.split_ratio))
                                .min_w_0()
                                .h_full()
                                .child(self.split.as_ref().unwrap().clone()),
                        )
                    }),
            );
        root = root
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if this.split_dragging && event.pressed_button == Some(MouseButton::Left) {
                    let left = if this.sidebar_shown() {
                        this.sidebar_width() * this.size_state.zoom
                    } else {
                        0.
                    };
                    let width = f32::from(window.viewport_size().width) - left;
                    this.split_ratio =
                        ((f32::from(event.position.x) - left) / width.max(1.)).clamp(0.25, 0.75);
                    cx.notify();
                } else {
                    this.split_dragging = false;
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.split_dragging {
                        this.split_dragging = false;
                        this.remember_split_pair(cx);
                        cx.notify();
                    }
                }),
            );
        root = root.on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, window, cx| {
                if this.overlay.as_deref() == Some("routines") {
                    let inside = this
                        .routines
                        .panel_bounds
                        .get()
                        .is_some_and(|bounds| bounds.contains(&event.position));
                    if !inside {
                        this.close_routine_panel(window, cx);
                    }
                }
            }),
        );
        if self.chrome.peek && !self.sidebar_docked && !self.quick.is_quick && !self.is_pane {
            root = root.child(self.sidebar_peek(window, cx));
        }
        if self.settings.is_some() {
            root = root.child(self.settings_view(window, cx));
        }
        if let Some(entry) = self.multi_results.clone() {
            let p = self.palette();
            root = root.child(
                div()
                    .absolute()
                    .left(design(24.))
                    .right(design(24.))
                    .bottom(design(110.))
                    .max_h(design(420.))
                    .rounded(design(16.))
                    .border(design(1.))
                    .border_color(rgb(p.border))
                    .bg(rgb(p.surface))
                    .p(design(14.))
                    .flex()
                    .flex_col()
                    .gap(design(10.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(self.hint("Multi-model comparison"))
                            .child(
                                div()
                                    .flex()
                                    .gap(design(8.))
                                    .when(!self.multi_busy, |r| {
                                        r.child(self.button(
                                            "multi-fuse-btn",
                                            "Fuse",
                                            Command::MultiFuse,
                                            cx,
                                        ))
                                    })
                                    .child(self.button(
                                        "multi-dismiss-btn",
                                        "Close",
                                        Command::MultiDismiss,
                                        cx,
                                    )),
                            ),
                    )
                    .child(div().flex().gap(design(10.)).children(
                        entry.responses.iter().enumerate().map(|(idx, resp)| {
                            let body = if !resp.content.is_empty() {
                                resp.content.clone()
                            } else {
                                resp.error.clone().unwrap_or_else(|| "…".into())
                            };
                            div()
                                .flex_1()
                                .min_w_0()
                                .p(design(10.))
                                .rounded(design(12.))
                                .border(design(1.))
                                .border_color(rgb(p.border))
                                .bg(rgb(p.raised))
                                .flex()
                                .flex_col()
                                .gap(design(6.))
                                .child(
                                    div()
                                        .flex()
                                        .justify_between()
                                        .child(self.hint(resp.model.clone()))
                                        .child(self.button(
                                            format!("multi-use-{idx}"),
                                            "Use",
                                            Command::MultiPick(idx),
                                            cx,
                                        )),
                                )
                                .child(crate::markdown::render(
                                    &body,
                                    p,
                                    false,
                                    self.size_state.zoom,
                                ))
                                .into_any_element()
                        }),
                    ))
                    .when_some(entry.fused.as_ref(), |s, fused| {
                        let text = if !fused.content.is_empty() {
                            fused.content.clone()
                        } else {
                            fused.error.clone().unwrap_or_default()
                        };
                        s.child(
                            div()
                                .p(design(10.))
                                .rounded(design(12.))
                                .border(design(1.))
                                .border_color(rgb(p.accent))
                                .bg(rgb(p.raised))
                                .child(self.hint("Fused answer"))
                                .child(crate::markdown::render(
                                    &text,
                                    p,
                                    false,
                                    self.size_state.zoom,
                                )),
                        )
                    }),
            );
        }
        if self.mini_chat_open {
            let p = self.palette();
            root = root.child(
                div()
                    .absolute()
                    .right(design(18.))
                    .bottom(design(86.))
                    .w(design(360.))
                    .max_h(design(460.))
                    .rounded(design(16.))
                    .border(design(1.))
                    .border_color(rgb(p.border))
                    .bg(rgb(p.surface))
                    .p(design(14.))
                    .flex()
                    .flex_col()
                    .gap(design(10.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(self.hint(self.t("stats.mini")))
                            .child(
                                div()
                                    .flex()
                                    .gap(design(6.))
                                    .child(self.button(
                                        "mini-clear",
                                        self.t("mini.clear"),
                                        Command::ClearMiniChat,
                                        cx,
                                    ))
                                    .child(self.icon_button(
                                        "mini-close",
                                        "",
                                        "settings-close.svg",
                                        13.,
                                        Command::ToggleMiniChat,
                                        cx,
                                    )),
                            ),
                    )
                    .child(div().flex().flex_col().gap(design(6.)).children(
                        self.mini_chat_state.messages.iter().map(|m| {
                            let role = m["role"].as_str().unwrap_or("user");
                            let text = m["content"].as_str().unwrap_or("");
                            div()
                                .p(design(8.))
                                .rounded(design(10.))
                                .bg(rgb(if role == "user" { p.accent } else { p.raised }))
                                .child(crate::markdown::render(
                                    text,
                                    p,
                                    role == "user",
                                    self.size_state.zoom,
                                ))
                                .into_any_element()
                        }),
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(design(6.))
                            .child(div().flex_1().child(self.mini_chat_input.clone()))
                            .child(self.button(
                                "mini-send",
                                if self.mini_chat_busy { "…" } else { "Send" },
                                Command::SendMiniChat,
                                cx,
                            )),
                    ),
            );
        }
        if self.whats_new_open {
            let p = self.palette();
            let dark_pics = self.prefs.theme != "light";
            let locale = self.prefs.language.clone();
            let roots: Vec<PathBuf> = [
                Some(PathBuf::from(".")),
                Some(PathBuf::from("../..")),
                std::env::current_exe()
                    .ok()
                    .and_then(|e| e.parent().map(|d| d.join(".."))),
            ]
            .into_iter()
            .flatten()
            .collect();
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(rgba(0x00000099))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .w(design(580.))
                            .max_h(design(620.))
                            .rounded(design(18.))
                            .border(design(1.))
                            .border_color(rgb(p.border))
                            .bg(rgb(p.surface))
                            .p(design(20.))
                            .flex()
                            .flex_col()
                            .gap(design(12.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(design(18.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(p.text))
                                            .child("What's New"),
                                    )
                                    .child(self.button(
                                        "close-whats-new",
                                        "Close",
                                        Command::CloseWhatsNew,
                                        cx,
                                    )),
                            )
                            .child(
                                div()
                                    .id("whats-new-scroll")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .flex()
                                    .flex_col()
                                    .gap(design(10.))
                                    .children(scoria::onboarding::RELEASES.iter().map(|rel| {
                                        let summary = rel
                                            .features
                                            .iter()
                                            .map(|f| self.t(f.key))
                                            .chain(rel.changes.iter().map(|c| self.t(c.key)))
                                            .collect::<Vec<_>>()
                                            .join(" · ");
                                        let pics: Vec<PathBuf> = rel
                                            .features
                                            .iter()
                                            .filter_map(|f| {
                                                roots.iter().find_map(|r| {
                                                    scoria::onboarding::whats_new_picture_path(
                                                        r,
                                                        rel.version,
                                                        f.picture,
                                                        dark_pics,
                                                        &locale,
                                                    )
                                                })
                                            })
                                            .collect();
                                        div()
                                            .p(design(12.))
                                            .rounded(design(12.))
                                            .bg(rgb(p.raised))
                                            .flex()
                                            .flex_col()
                                            .gap(design(8.))
                                            .child(
                                                div()
                                                    .text_size(design(14.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(p.text))
                                                    .child(format!("v{}", rel.version)),
                                            )
                                            .when(!pics.is_empty(), |s| {
                                                s.child(
                                                    div()
                                                        .flex()
                                                        .flex_wrap()
                                                        .gap(design(8.))
                                                        .children(pics.into_iter().map(|pic| {
                                                            img(pic)
                                                                .w(design(240.))
                                                                .h(design(135.))
                                                                .object_fit(ObjectFit::Contain)
                                                                .rounded(design(8.))
                                                        })),
                                                )
                                            })
                                            .child(self.hint(summary))
                                            .into_any_element()
                                    })),
                            ),
                    ),
            );
        }
        if !self.welcome_tour.completed {
            let p = self.palette();
            let step = self.welcome_tour.step;
            let (title, body) = match step {
                0 => (
                    "Meet Scoria",
                    "A fast native workspace for chatting with AI models, running tools, and browsing.",
                ),
                1 => (
                    "Connect your tools & services",
                    "Use built-in browser control, local files, routines, calendar, and MCP integrations.",
                ),
                2 => (
                    "Compare & control access",
                    "Switch between Ask, Auto, and Full access modes, compare models side-by-side, or open a side chat.",
                ),
                _ => (
                    "Ready when you are",
                    "Your chats, keys, notes, and memory stay private on your computer.",
                ),
            };
            let showcase = [
                "brands/gmail.svg",
                "brands/drive.svg",
                "brands/notion.svg",
                "brands/slack.svg",
                "brands/youtube.svg",
                "brands/stripe.svg",
            ];
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(rgba(0x00000099))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .w(design(480.))
                            .rounded(design(20.))
                            .border(design(1.))
                            .border_color(rgb(p.border))
                            .bg(rgb(p.surface))
                            .p(design(24.))
                            .flex()
                            .flex_col()
                            .gap(design(16.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(design(19.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(p.text))
                                            .child(title),
                                    )
                                    .child(self.button(
                                        "tour-skip",
                                        "Skip",
                                        Command::TourClose,
                                        cx,
                                    )),
                            )
                            .child(self.hint(body))
                            .when(step == 1, |s| {
                                s.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(design(12.))
                                        .py(design(6.))
                                        .children(showcase.into_iter().map(|path| {
                                            svg()
                                                .path(path)
                                                .size(design(22.))
                                                .text_color(rgb(p.muted))
                                        })),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(self.hint(format!(
                                        "{} / {}",
                                        step + 1,
                                        self.welcome_tour.total_steps.max(1)
                                    )))
                                    .child(self.button_colored(
                                        "tour-next",
                                        if step + 1 < self.welcome_tour.total_steps {
                                            "Next"
                                        } else {
                                            "Get started"
                                        },
                                        Command::TourNext,
                                        p.accent,
                                        cx,
                                    )),
                            ),
                    ),
            );
        }
        if let Some(overlay) = &self.overlay {
            root = root.child(if overlay == "notes" {
                self.notes_panel(window, cx)
            } else if overlay == "routines" {
                self.routines_panel(window, cx)
            } else {
                self.overlay_view(overlay, cx)
            });
        }
        let root = root.when(self.parent.is_none() && self.window_photo_active(cx), |s| {
            s.child(self.photo_layer(cx))
        });
        let reminder_card = (self.view != "calendar"
            && !self.is_pane
            && !self.quick.is_quick
            && !self.calendar.reminders.is_empty())
        .then(|| self.calendar_reminders_view(cx))
        .flatten();
        let root = root.when_some(reminder_card, |s, card| {
            s.child(
                div()
                    .absolute()
                    .top(design(48.))
                    .right(design(18.))
                    .w(design(360.))
                    .occlude()
                    .child(card),
            )
        });
        #[cfg(target_os = "windows")]
        let root = root.when(
            crate::caption::visible(
                true,
                self.quick.is_quick,
                self.is_pane,
                window.is_fullscreen(),
            ),
            |root| {
                root.pt(design(36.)).child(crate::caption_ui::view(
                    &self.prefs.theme,
                    self.system_dark,
                    window,
                ))
            },
        );
        root
    }
}

impl Drop for Scoria {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
        let parked: Vec<String> = self.parked.keys().cloned().collect();
        for chat in parked {
            if let Some(turn) = self.parked.get(&chat) {
                turn.cancel.store(true, Ordering::SeqCst);
            }
            if let Some(turn) = self.parked.remove(&chat) {
                self.save_parked_conversation(&chat, &turn.conversation);
            }
        }
        self.revoke_permission_grants();
        if let Some(service) = &self.web.service {
            service.stop();
        }
        self.persist();
    }
}

#[cfg(test)]
mod parked_turn_tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn parked_reply_notification_requires_text_and_no_rule_stop() {
        assert!(Scoria::parked_reply_should_notify(
            "A finished reply",
            false
        ));
        assert!(!Scoria::parked_reply_should_notify("", false));
        assert!(!Scoria::parked_reply_should_notify("   \n", false));
        assert!(!Scoria::parked_reply_should_notify("Blocked", true));
    }
    #[::core::prelude::v1::test]
    fn plain_events_append_source_note_and_memory_pills() {
        let sink = Arc::new(Mutex::new(vec![
            scoria::agent::PlainNoteEvent::Added(json!({"id":"n1","text":"Plan\n[ ] First"})),
            scoria::agent::PlainNoteEvent::Edited(json!({"id":"n1","text":"Plan\n- Second"})),
            scoria::agent::PlainNoteEvent::Reminded(json!({"id":"n2","text":"Buy milk"})),
            scoria::agent::PlainNoteEvent::Ticked(json!({"id":"n2","text":"Buy milk","done":true})),
            scoria::agent::PlainNoteEvent::Memory {
                kind: "save",
                text: "Likes tea".into(),
            },
            scoria::agent::PlainNoteEvent::Memory {
                kind: "update",
                text: "Likes green tea".into(),
            },
            scoria::agent::PlainNoteEvent::Memory {
                kind: "forget",
                text: "Likes green tea".into(),
            },
        ]));
        let mut messages = vec![json!({"role":"assistant","content":"Done"})];
        assert!(apply_plain_events(&mut messages, &sink));
        assert!(sink.lock().unwrap().is_empty());
        assert_eq!(messages.len(), 5);
        assert_eq!(
            messages[1],
            json!({"role":"noted","note":"n1","text":"Plan · First"})
        );
        assert_eq!(
            messages[2],
            json!({"role":"noted","edited":true,"note":"n1","text":"Plan · Second"})
        );
        assert_eq!(
            messages[3],
            json!({"role":"reminder","note":"n2","text":"Buy milk"})
        );
        assert_eq!(
            messages[4],
            json!({"role":"memory","text":"+ Likes tea\n→ Likes green tea\n− Likes green tea"})
        );
        let memory_only = Arc::new(Mutex::new(vec![scoria::agent::PlainNoteEvent::Memory {
            kind: "save",
            text: "One record".into(),
        }]));
        let mut only = Vec::new();
        assert!(!apply_plain_events(&mut only, &memory_only));
        assert_eq!(only, vec![json!({"role":"memory","text":"+ One record"})]);
    }
    #[::core::prelude::v1::test]
    fn plain_events_append_source_routine_and_calendar_pills() {
        let sink = Arc::new(Mutex::new(vec![
            scoria::agent::PlainNoteEvent::Routine {
                kind: "changed",
                id: "r1".into(),
                text: "Check prices".into(),
                say: "Every day at 9:00".into(),
            },
            scoria::agent::PlainNoteEvent::Routine {
                kind: "ran",
                id: "r1".into(),
                text: "Check prices".into(),
                say: "Every day at 9:00".into(),
            },
            scoria::agent::PlainNoteEvent::Calendar {
                kind: "added",
                item: "c1".into(),
                key: "2026-12-20T09:00".into(),
                title: "Dentist".into(),
                when: "Tomorrow · 9:00".into(),
                remind: Some(15),
            },
            scoria::agent::PlainNoteEvent::Calendar {
                kind: "removed",
                item: "c1".into(),
                key: "".into(),
                title: "Dentist".into(),
                when: "".into(),
                remind: None,
            },
        ]));
        let mut messages = vec![json!({"role":"user","content":"Hi"})];
        assert!(!apply_plain_events(&mut messages, &sink));
        assert!(sink.lock().unwrap().is_empty());
        assert_eq!(messages.len(), 5);
        assert_eq!(
            messages[1],
            json!({"role":"routine","kind":"changed","routine":"r1","text":"Check prices","say":"Every day at 9:00"})
        );
        assert_eq!(messages[2]["kind"], json!("ran"));
        assert_eq!(
            messages[3],
            json!({"role":"calendar","kind":"added","item":"c1","key":"2026-12-20T09:00","title":"Dentist","when":"Tomorrow · 9:00","remind":15})
        );
        assert_eq!(messages[4]["kind"], json!("removed"));
        assert_eq!(messages[4]["remind"], Value::Null);
    }
}
