//! Localization coverage for the visible labels replaced in the native UI:
//! the new keys must exist in all seven source JS dictionaries and all seven
//! embedded baseline dictionaries, with matching placeholders.
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const LOCALES: [(&str, &str, &str); 7] = [
    (
        "en",
        "src/i18n/i18n.js",
        include_str!("../../visual/baseline/i18n-en.json"),
    ),
    (
        "it",
        "src/i18n/i18n-it.js",
        include_str!("../../visual/baseline/i18n-it.json"),
    ),
    (
        "fr",
        "src/i18n/i18n-fr.js",
        include_str!("../../visual/baseline/i18n-fr.json"),
    ),
    (
        "pt",
        "src/i18n/i18n-pt.js",
        include_str!("../../visual/baseline/i18n-pt.json"),
    ),
    (
        "ru",
        "src/i18n/i18n-ru.js",
        include_str!("../../visual/baseline/i18n-ru.json"),
    ),
    (
        "uk",
        "src/i18n/i18n-uk.js",
        include_str!("../../visual/baseline/i18n-uk.json"),
    ),
    (
        "zh",
        "src/i18n/i18n-zh.js",
        include_str!("../../visual/baseline/i18n-zh.json"),
    ),
];

const NEW_KEYS: [&str; 43] = [
    "chats.back",
    "unlock.title",
    "chat.protectedTitle",
    "chat.menu.pin",
    "chat.menu.archive",
    "chat.menu.trash",
    "chat.menu.lock",
    "settings.activityPanels",
    "settings.provider.address",
    "settings.provider.cli",
    "settings.provider.key",
    "settings.provider.keyHint",
    "settings.provider.keyHint.cli",
    "settings.provider.model",
    "settings.provider.check",
    "settings.provider.connectHint",
    "settings.provider.looking",
    "lock.enter",
    "lock.unlocking",
    "economy.lead",
    "economy.ghostLead",
    "economy.autoOff",
    "economy.level",
    "skills.loading",
    "skills.use",
    "skills.noMatch",
    "skills.addLink",
    "skills.addLinkHint",
    "skills.review",
    "skills.resources",
    "skills.programs",
    "skills.name",
    "skills.refresh",
    "notes.editText",
    "notes.plainHint",
    "notes.deleteForever",
    "settings.mcp.result",
    "settings.mcp.copyResult",
    "settings.mcp.saving",
    "rules.addPlaceholder",
    "transparency.tool",
    "attach.attached",
    "model.connectHint",
];

fn placeholders(text: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            break;
        };
        let name = &after[..end];
        if !name.is_empty()
            && name
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '_')
        {
            names.insert(name.to_owned());
        }
        rest = &after[end + 1..];
    }
    names
}

#[test]
fn new_labels_exist_in_every_source_and_embedded_dictionary() {
    let manifest = env!("CARGO_MANIFEST_DIR");
    let mut english: BTreeMap<String, String> = BTreeMap::new();
    let mut embedded: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for (code, source_path, baseline) in LOCALES {
        let parsed: Value = serde_json::from_str(baseline).expect("valid baseline JSON");
        let dictionary: BTreeMap<String, String> = parsed
            .as_object()
            .expect("baseline dictionary object")
            .iter()
            .map(|(key, value)| {
                (
                    key.clone(),
                    value
                        .as_str()
                        .expect("baseline dictionary string")
                        .to_owned(),
                )
            })
            .collect();
        let source = std::fs::read_to_string(format!("{manifest}/../../{source_path}"))
            .expect("source dictionary");
        for key in NEW_KEYS {
            let marker = format!("'{key}':");
            assert!(
                source.contains(&marker),
                "{code} source dictionary is missing {key}"
            );
            let value = dictionary
                .get(key)
                .unwrap_or_else(|| panic!("{code} baseline dictionary is missing {key}"));
            assert!(
                !value.trim().is_empty(),
                "{code} has an empty translation for {key}"
            );
        }
        if code == "en" {
            english = dictionary.clone();
        }
        embedded.insert(code.to_owned(), dictionary);
    }
    // Every other locale must translate every English key (as tests/language.cjs requires).
    for (code, dictionary) in &embedded {
        if code == "en" {
            continue;
        }
        let missing: Vec<&String> = english
            .keys()
            .filter(|key| !dictionary.contains_key(*key))
            .collect();
        assert!(
            missing.is_empty(),
            "{code} is missing English keys: {missing:?}"
        );
    }
    // New keys must keep the same placeholder names in every language.
    for key in NEW_KEYS {
        let expected = placeholders(&english[key]);
        for (code, dictionary) in &embedded {
            let actual = placeholders(&dictionary[key]);
            assert_eq!(actual, expected, "{code} changed placeholders for {key}");
        }
    }
}

#[test]
fn replaced_ui_labels_use_existing_dictionary_keys() {
    let source = [
        include_str!("../src/ui.rs"),
        include_str!("../src/ui/chat_list.rs"),
        include_str!("../src/ui/economy_panel.rs"),
        include_str!("../src/ui/skills_panel.rs"),
        include_str!("../src/ui/notes_panel.rs"),
        include_str!("../src/ui/mcp_panel.rs"),
        include_str!("../src/ui/auth_panel.rs"),
        include_str!("../src/ui/copilot_panel.rs"),
        include_str!("../src/ui/antigravity_panel.rs"),
    ]
    .join("\n");
    // A representative set of the replacements: each key must be present in English.
    let parsed: Value =
        serde_json::from_str(include_str!("../../visual/baseline/i18n-en.json")).unwrap();
    let dictionary = parsed.as_object().unwrap();
    for key in [
        "settings",
        "settings.danger",
        "settings.danger.deleteAll",
        "settings.danger.ask",
        "settings.danger.yes",
        "settings.compact.manual",
        "settings.activityPanels",
        "settings.provider.address",
        "settings.provider.cli",
        "settings.provider.key",
        "settings.provider.keyHint",
        "settings.provider.keyHint.cli",
        "settings.provider.model",
        "settings.provider.check",
        "settings.provider.connectHint",
        "settings.provider.looking",
        "settings.back",
        "settings.providers",
        "search.label",
        "model",
        "model.connectHint",
        "notes.title",
        "notes.placeholder",
        "chat.unlock",
        "unlock.title",
        "chat.restore",
        "chat.locked",
        "chat.temporary.badge",
        "chat.menu.pin",
        "chat.menu.archive",
        "chat.menu.trash",
        "chat.menu.lock",
        "lock.enter",
        "lock.unlocking",
        "chats.home",
        "chats.back",
        "skills.title",
        "cal.title",
        "routine.title",
        "browser.label",
        "attach.label",
        "attach.attached",
        "transparency.activity",
        "transparency.tool",
        "style.save",
        "button.add",
        "rules.addPlaceholder",
        "skills.name",
    ] {
        assert!(
            dictionary.contains_key(key),
            "English dictionary lacks {key}"
        );
        assert!(
            source.contains(&format!("\"{key}\"")),
            "native UI does not reference {key}"
        );
    }
}
