//! Scoria's seven dictionaries and the original i18n.js lookup contract.
//! Storage and view refresh remain the caller's responsibility.
use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, sync::OnceLock};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Locale {
    #[default]
    En,
    It,
    Fr,
    Pt,
    Ru,
    Uk,
    Zh,
}

#[derive(Clone, Copy, Debug)]
pub struct Language {
    pub locale: Locale,
    pub code: &'static str,
    pub name: &'static str,
}

/// The ordering and endonyms from i18n.js NAMES, also used by Settings → Language.
pub const LANGUAGES: [Language; 7] = [
    Language {
        locale: Locale::En,
        code: "en",
        name: "English",
    },
    Language {
        locale: Locale::It,
        code: "it",
        name: "Italiano",
    },
    Language {
        locale: Locale::Fr,
        code: "fr",
        name: "Français",
    },
    Language {
        locale: Locale::Pt,
        code: "pt",
        name: "Português",
    },
    Language {
        locale: Locale::Ru,
        code: "ru",
        name: "Русский",
    },
    Language {
        locale: Locale::Uk,
        code: "uk",
        name: "Українська",
    },
    Language {
        locale: Locale::Zh,
        code: "zh",
        name: "简体中文",
    },
];

impl Locale {
    /// Persisted choices are exact dictionary codes, as Object.hasOwn(STRINGS, saved) was.
    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "en" => Some(Self::En),
            "it" => Some(Self::It),
            "fr" => Some(Self::Fr),
            "pt" => Some(Self::Pt),
            "ru" => Some(Self::Ru),
            "uk" => Some(Self::Uk),
            "zh" => Some(Self::Zh),
            _ => None,
        }
    }

    /// Device language matching: lowercase, then the prefix before '-' or '_'.
    pub fn from_tag(tag: &str) -> Option<Self> {
        Self::from_code(
            tag.to_ascii_lowercase()
                .split(['-', '_'])
                .next()
                .unwrap_or(""),
        )
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::It => "it",
            Self::Fr => "fr",
            Self::Pt => "pt",
            Self::Ru => "ru",
            Self::Uk => "uk",
            Self::Zh => "zh",
        }
    }

    pub const fn native_name(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::It => "Italiano",
            Self::Fr => "Français",
            Self::Pt => "Português",
            Self::Ru => "Русский",
            Self::Uk => "Українська",
            Self::Zh => "简体中文",
        }
    }

    /// Number/date formatting tags used by blocks.js; the calendar uses calendar_tag instead.
    pub const fn formatting_tag(self) -> &'static str {
        match self {
            Self::En => "en-US",
            Self::It => "it-IT",
            Self::Fr => "fr-FR",
            Self::Pt => "pt-BR",
            Self::Ru => "ru-RU",
            Self::Uk => "uk-UA",
            Self::Zh => "zh-CN",
        }
    }

    pub const fn calendar_tag(self) -> &'static str {
        if matches!(self, Self::En) {
            "en-GB"
        } else {
            self.code()
        }
    }

    /// Cardinal rules for Scoria's supported locales, matching default Intl.PluralRules.
    pub fn plural_category(self, count: f64) -> PluralCategory {
        use PluralCategory::*;
        if !count.is_finite() {
            return Other;
        }
        // Intl's default maximumFractionDigits is 3 and rounding mode is halfExpand.
        let absolute = count.abs();
        let number = if absolute <= f64::MAX / 1000. {
            (absolute * 1000.).round() / 1000.
        } else {
            absolute
        };
        let integer = number.fract() == 0.;
        match self {
            Self::Zh => Other,
            Self::En => {
                if number == 1. {
                    One
                } else {
                    Other
                }
            }
            Self::It => {
                if number == 1. {
                    One
                } else if integer && number != 0. && number % 1_000_000. == 0. {
                    Many
                } else {
                    Other
                }
            }
            Self::Fr | Self::Pt => {
                if number.floor() <= 1. {
                    One
                } else if integer && number % 1_000_000. == 0. {
                    Many
                } else {
                    Other
                }
            }
            Self::Ru | Self::Uk => {
                if !integer {
                    return Other;
                }
                let ten = number % 10.;
                let hundred = number % 100.;
                if ten == 1. && hundred != 11. {
                    One
                } else if (2. ..=4.).contains(&ten) && !(12. ..=14.).contains(&hundred) {
                    Few
                } else {
                    Many
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluralCategory {
    One,
    Few,
    Many,
    Other,
}
impl PluralCategory {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::One => "one",
            Self::Few => "few",
            Self::Many => "many",
            Self::Other => "other",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocaleSelection {
    pub locale: Locale,
    /// Save the selected code only for a new profile; an existing user's implicit English stays implicit.
    pub persist: bool,
}

pub fn select_initial_locale(
    saved: Option<&str>,
    profile_has_settings: bool,
    device_tags: &[String],
) -> LocaleSelection {
    if let Some(locale) = saved.and_then(Locale::from_code) {
        return LocaleSelection {
            locale,
            persist: false,
        };
    }
    if profile_has_settings || saved.is_some() {
        return LocaleSelection {
            locale: Locale::En,
            persist: false,
        };
    }
    LocaleSelection {
        locale: device_tags
            .iter()
            .find_map(|tag| Locale::from_tag(tag))
            .unwrap_or_default(),
        persist: true,
    }
}

type Dictionary = BTreeMap<String, String>;
struct Dictionaries {
    locales: BTreeMap<Locale, Dictionary>,
}
static DICTIONARIES: OnceLock<std::result::Result<Dictionaries, String>> = OnceLock::new();

fn parse_dictionary(locale: Locale, source: &str) -> Result<Dictionary> {
    let dictionary: Dictionary = serde_json::from_str(source)
        .map_err(|error| anyhow!("Invalid embedded {} dictionary: {error}", locale.code()))?;
    if dictionary.is_empty() {
        return Err(anyhow!("Embedded {} dictionary is empty", locale.code()));
    }
    Ok(dictionary)
}

fn dictionaries() -> Result<&'static Dictionaries> {
    match DICTIONARIES.get_or_init(|| {
        let sources = [
            (
                Locale::En,
                include_str!("../../visual/baseline/i18n-en.json"),
            ),
            (
                Locale::It,
                include_str!("../../visual/baseline/i18n-it.json"),
            ),
            (
                Locale::Fr,
                include_str!("../../visual/baseline/i18n-fr.json"),
            ),
            (
                Locale::Pt,
                include_str!("../../visual/baseline/i18n-pt.json"),
            ),
            (
                Locale::Ru,
                include_str!("../../visual/baseline/i18n-ru.json"),
            ),
            (
                Locale::Uk,
                include_str!("../../visual/baseline/i18n-uk.json"),
            ),
            (
                Locale::Zh,
                include_str!("../../visual/baseline/i18n-zh.json"),
            ),
        ];
        sources
            .into_iter()
            .map(|(locale, source)| {
                parse_dictionary(locale, source).map(|dictionary| (locale, dictionary))
            })
            .collect::<Result<BTreeMap<_, _>>>()
            .map(|locales| Dictionaries { locales })
            .map_err(|error| error.to_string())
    }) {
        Ok(dictionaries) => Ok(dictionaries),
        Err(error) => Err(anyhow!(error.clone())),
    }
}

#[derive(Clone, Copy)]
pub struct Localizer {
    locale: Locale,
    dictionaries: &'static Dictionaries,
}

impl Localizer {
    /// Load and validate all embedded dictionaries once; unsupported saved choices use English.
    pub fn new(saved_code: &str) -> Result<Self> {
        Ok(Self {
            locale: Locale::from_code(saved_code).unwrap_or_default(),
            dictionaries: dictionaries()?,
        })
    }
    pub fn for_locale(locale: Locale) -> Result<Self> {
        Ok(Self {
            locale,
            dictionaries: dictionaries()?,
        })
    }
    pub fn locale(&self) -> Locale {
        self.locale
    }
    pub fn set_locale(&mut self, code: &str) -> bool {
        let Some(locale) = Locale::from_code(code) else {
            return false;
        };
        if locale == self.locale {
            return false;
        }
        self.locale = locale;
        true
    }
    pub fn has(&self, key: &str) -> bool {
        self.dictionaries
            .locales
            .get(&self.locale)
            .is_some_and(|map| map.contains_key(key))
            || self
                .dictionaries
                .locales
                .get(&Locale::En)
                .is_some_and(|map| map.contains_key(key))
    }
    pub fn t(&self, key: &str) -> String {
        self.lookup(key).to_owned()
    }
    fn lookup<'a>(&'a self, key: &'a str) -> &'a str {
        lookup(
            self.dictionaries.locales.get(&self.locale),
            self.dictionaries.locales.get(&Locale::En),
            key,
        )
    }
    /// Like I18n.t(key, params): absent parameters become literal "undefined", not empty text.
    /// Falsy JSON parameters (null/false/0/"") leave placeholders untouched, as JavaScript did.
    pub fn format(&self, key: &str, params: &Value) -> String {
        let template = self.lookup(key);
        if !js_truthy(params) {
            return template.to_owned();
        }
        interpolate(template, |name| {
            parameter(params, name)
                .map(js_string)
                .unwrap_or_else(|| "undefined".into())
        })
    }
    /// Calendar-style selection: use the count form if it exists (including English), otherwise the base key.
    pub fn plural(&self, key: &str, count: f64, params: &Value) -> String {
        let selected = format!("{key}.{}", self.locale.plural_category(count).as_str());
        let params = with_count(params, count);
        self.format(if self.has(&selected) { &selected } else { key }, &params)
    }
    /// Counter selection, as compact.count does: category, then `.other`, then the unsuffixed key.
    pub fn count(&self, key: &str, count: f64) -> String {
        let selected = format!("{key}.{}", self.locale.plural_category(count).as_str());
        let other = format!("{key}.other");
        let selected = if self.has(&selected) {
            selected.as_str()
        } else if self.has(&other) {
            other.as_str()
        } else {
            key
        };
        self.format(selected, &with_count(&Value::Null, count))
    }
    /// For existing renderers which already hold a flat map. Empty translations remain empty.
    pub fn merged_dictionary(&self) -> Dictionary {
        let mut map = self
            .dictionaries
            .locales
            .get(&Locale::En)
            .cloned()
            .unwrap_or_default();
        if let Some(selected) = self.dictionaries.locales.get(&self.locale) {
            map.extend(selected.clone());
        }
        map
    }
    pub fn dictionary(&self) -> &Dictionary {
        // INFALLIBLE: dictionaries() validates and inserts every Locale before returning Localizer.
        &self.dictionaries.locales[&self.locale]
    }
}

fn lookup<'a>(
    selected: Option<&'a Dictionary>,
    english: Option<&'a Dictionary>,
    key: &'a str,
) -> &'a str {
    selected
        .and_then(|map| map.get(key))
        .or_else(|| english.and_then(|map| map.get(key)))
        .map(String::as_str)
        .unwrap_or(key)
}

fn parameter<'a>(params: &'a Value, name: &str) -> Option<&'a Value> {
    if let Some(array) = params.as_array() {
        name.parse::<usize>().ok().and_then(|n| array.get(n))
    } else {
        params.get(name)
    }
}
pub(crate) fn js_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_some_and(|n| n != 0.),
        Value::String(value) => !value.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}
fn js_number(number: f64) -> String {
    if number.is_nan() {
        return "NaN".into();
    }
    if number == f64::INFINITY {
        return "Infinity".into();
    }
    if number == f64::NEG_INFINITY {
        return "-Infinity".into();
    }
    if number == 0. {
        return "0".into();
    }
    if number.abs() < 0.000001 || number.abs() >= 1e21 {
        let scientific = format!("{number:e}");
        if let Some((mantissa, exponent)) = scientific.split_once('e')
            && !exponent.starts_with('-')
        {
            return format!("{mantissa}e+{exponent}");
        }
        scientific
    } else {
        number.to_string()
    }
}
pub(crate) fn js_string(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(value) => value.to_string(),
        Value::String(value) => value.clone(),
        Value::Number(value) => value
            .as_f64()
            .map(js_number)
            .unwrap_or_else(|| value.to_string()),
        Value::Array(values) => values
            .iter()
            .map(|value| {
                if value.is_null() {
                    String::new()
                } else {
                    js_string(value)
                }
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".into(),
    }
}
fn with_count(params: &Value, count: f64) -> Value {
    let mut map = params.as_object().cloned().unwrap_or_else(Map::new);
    map.insert(
        "n".into(),
        if count.is_finite() {
            json!(count)
        } else {
            Value::String(js_number(count))
        },
    );
    Value::Object(map)
}
fn interpolate(template: &str, mut replacement: impl FnMut(&str) -> String) -> String {
    let mut out = String::with_capacity(template.len());
    let mut at = 0;
    while let Some(relative) = template[at..].find('{') {
        let start = at + relative;
        out.push_str(&template[at..start]);
        let Some(end) = template[start + 1..].find('}').map(|n| start + 1 + n) else {
            out.push_str(&template[start..]);
            return out;
        };
        let name = &template[start + 1..end];
        if !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            out.push_str(&replacement(name));
            at = end + 1;
        } else {
            out.push('{');
            at = start + 1;
        }
    }
    out.push_str(&template[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seven_real_dictionaries_load_and_native_labels_match() {
        let names = [
            "Language", "Lingua", "Langue", "Idioma", "Язык", "Мова", "语言",
        ];
        for (language, name) in LANGUAGES.iter().zip(names) {
            let localizer = Localizer::new(language.code).unwrap();
            assert!(
                localizer.dictionary().len() > 1000,
                "{} dictionary was not loaded",
                language.code
            );
            assert_eq!(localizer.t("settings.language"), name);
            assert_eq!(localizer.locale().native_name(), language.name);
            assert_eq!(
                localizer.t("missing.translation.key"),
                "missing.translation.key"
            );
            assert!(!localizer.has("missing.translation.key"));
        }
        assert!(parse_dictionary(Locale::En, r#"{"key": 42}"#).is_err());
        assert!(parse_dictionary(Locale::En, "{}").is_err());
    }

    #[test]
    fn original_first_start_and_existing_profile_rules() {
        let cases = [
            (vec!["ru-UA", "en-US"], Locale::Ru),
            (vec!["uk-UA", "en-US"], Locale::Uk),
            (vec!["uk", "ru-RU"], Locale::Uk),
            (vec!["pt-BR", "en-US"], Locale::Pt),
            (vec!["pt-PT"], Locale::Pt),
            (vec!["zh-CN", "en-US"], Locale::Zh),
            (vec!["zh-Hans-SG"], Locale::Zh),
            (vec!["de-DE", "fr-CA", "it-IT"], Locale::Fr),
            (vec!["en-GB", "ru-RU"], Locale::En),
            (vec!["de-DE", "ja-JP"], Locale::En),
            (vec![], Locale::En),
            (vec!["FR_ca"], Locale::Fr),
        ];
        for (tags, locale) in cases {
            let tags = tags.iter().map(|tag| (*tag).into()).collect::<Vec<_>>();
            assert_eq!(
                select_initial_locale(None, false, &tags),
                LocaleSelection {
                    locale,
                    persist: true
                }
            );
        }
        let tags = vec!["ru-RU".into()];
        assert_eq!(
            select_initial_locale(None, true, &tags),
            LocaleSelection {
                locale: Locale::En,
                persist: false
            }
        );
        assert_eq!(
            select_initial_locale(Some("it"), true, &tags),
            LocaleSelection {
                locale: Locale::It,
                persist: false
            }
        );
        assert_eq!(
            select_initial_locale(Some("fr-CA"), true, &tags),
            LocaleSelection {
                locale: Locale::En,
                persist: false
            }
        );
        assert_eq!(Locale::from_code("FR"), None);
        assert_eq!(Locale::from_tag("FR_ca"), Some(Locale::Fr));
    }

    #[test]
    fn lookup_uses_nullish_not_truthiness_fallback() {
        let selected = BTreeMap::from([
            ("translated".into(), "Мова".into()),
            ("empty".into(), String::new()),
        ]);
        let english = BTreeMap::from([
            ("translated".into(), "Language".into()),
            ("empty".into(), "Empty".into()),
            ("english.only".into(), "Fallback".into()),
        ]);
        assert_eq!(
            lookup(Some(&selected), Some(&english), "translated"),
            "Мова"
        );
        assert_eq!(lookup(Some(&selected), Some(&english), "empty"), "");
        assert_eq!(
            lookup(Some(&selected), Some(&english), "english.only"),
            "Fallback"
        );
        assert_eq!(
            lookup(Some(&selected), Some(&english), "missing"),
            "missing"
        );
    }

    #[test]
    fn original_interpolation_is_single_pass_and_ascii_named() {
        let params = json!({"n": 5, "x": "{n}", "none": null, "yes": true, "array": ["a", null, 3], "object": {}});
        let template =
            "{n} {n} {x} {missing} {none} {yes} {array} {object} {not-name} {імʼя} {{n}} {}";
        assert_eq!(
            interpolate(template, |key| parameter(&params, key)
                .map(js_string)
                .unwrap_or_else(|| "undefined".into())),
            "5 5 {n} undefined null true a,,3 [object Object] {not-name} {імʼя} {5} {}"
        );
        let english = Localizer::new("en").unwrap();
        assert_eq!(
            english.t("error.status"),
            "DeepSeek returned error {status}"
        );
        assert_eq!(
            english.format("error.status", &json!({"status": 429})),
            "DeepSeek returned error 429"
        );
        assert_eq!(
            english.format("error.status", &json!({})),
            "DeepSeek returned error undefined"
        );
        assert_eq!(
            english.format("error.status", &Value::Null),
            english.t("error.status")
        );
        assert_eq!(js_number(1e21), "1e+21");
        assert_eq!(js_number(1e-7), "1e-7");
        assert_eq!(js_number(-0.), "0");
    }

    #[test]
    fn cardinal_categories_match_original_intl_for_all_seven() {
        use PluralCategory::*;
        let counts = [
            -21.,
            -1.,
            0.,
            0.5,
            1.,
            1.2,
            2.,
            4.,
            5.,
            11.,
            21.,
            22.,
            25.,
            1_000_000.,
            1_000_000.1,
            f64::INFINITY,
            f64::NAN,
        ];
        let expected = [
            (
                Locale::En,
                vec![
                    Other, One, Other, Other, One, Other, Other, Other, Other, Other, Other, Other,
                    Other, Other, Other, Other, Other,
                ],
            ),
            (
                Locale::It,
                vec![
                    Other, One, Other, Other, One, Other, Other, Other, Other, Other, Other, Other,
                    Other, Many, Other, Other, Other,
                ],
            ),
            (
                Locale::Fr,
                vec![
                    Other, One, One, One, One, One, Other, Other, Other, Other, Other, Other,
                    Other, Many, Other, Other, Other,
                ],
            ),
            (
                Locale::Pt,
                vec![
                    Other, One, One, One, One, One, Other, Other, Other, Other, Other, Other,
                    Other, Many, Other, Other, Other,
                ],
            ),
            (
                Locale::Ru,
                vec![
                    One, One, Many, Other, One, Other, Few, Few, Many, Many, One, Few, Many, Many,
                    Other, Other, Other,
                ],
            ),
            (
                Locale::Uk,
                vec![
                    One, One, Many, Other, One, Other, Few, Few, Many, Many, One, Few, Many, Many,
                    Other, Other, Other,
                ],
            ),
            (Locale::Zh, vec![Other; 17]),
        ];
        for (locale, expected) in expected {
            assert_eq!(
                counts.map(|n| locale.plural_category(n)).as_slice(),
                expected.as_slice(),
                "{}",
                locale.code()
            );
        }
        assert_eq!(Locale::En.plural_category(1.0001), One);
        assert_eq!(Locale::En.plural_category(1.0005), Other);
        assert_eq!(Locale::Ru.plural_category(1.9999), Few);
    }

    #[test]
    fn translated_counts_and_locale_switch_use_correct_forms() {
        let mut localizer = Localizer::new("ru").unwrap();
        assert_eq!(localizer.count("compact.count", 1.), "1 сообщение");
        assert_eq!(localizer.count("compact.count", 2.), "2 сообщения");
        assert_eq!(localizer.count("compact.count", 5.), "5 сообщений");
        assert_eq!(localizer.count("compact.count", 21.), "21 сообщение");
        assert!(localizer.set_locale("uk"));
        assert_eq!(localizer.count("compact.count", 22.), "22 повідомлення");
        assert!(!localizer.set_locale("uk"));
        assert!(!localizer.set_locale("de"));
        assert!(localizer.set_locale("zh"));
        assert_eq!(
            localizer.plural("cal.brief.events", 2., &json!({})),
            localizer.format("cal.brief.events.other", &json!({"n": 2}))
        );
        assert_eq!(Localizer::new("unknown").unwrap().locale(), Locale::En);
        assert_eq!(
            localizer.merged_dictionary().get("settings.language"),
            Some(&"语言".into())
        );
    }
}
