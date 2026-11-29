//! Self-contained loopback result page. Text comes from the shared i18n catalogs;
//! only public UI language/state is serialized, never callback codes or tokens.
use bridge_core::UiLanguage;
use serde_json::{Value, json};
use std::sync::OnceLock;

const KEYS: &[&str] = &[
    "auth.callback.success.title",
    "auth.callback.success.message",
    "auth.callback.failure.title",
    "auth.callback.failure.message",
    "auth.callback.failure.footer",
];
fn messages() -> &'static Value {
    static MESSAGES: OnceLock<Value> = OnceLock::new();
    MESSAGES.get_or_init(|| {
        let mut messages = serde_json::Map::new();
        for (locale, source) in [
            (
                "en",
                include_str!("../../../../packages/bridge-i18n/src/locales/en.json"),
            ),
            (
                "zh-Hans",
                include_str!("../../../../packages/bridge-i18n/src/locales/zh-Hans.json"),
            ),
            (
                "uk",
                include_str!("../../../../packages/bridge-i18n/src/locales/uk.json"),
            ),
            (
                "ru",
                include_str!("../../../../packages/bridge-i18n/src/locales/ru.json"),
            ),
            (
                "de",
                include_str!("../../../../packages/bridge-i18n/src/locales/de.json"),
            ),
            (
                "fr",
                include_str!("../../../../packages/bridge-i18n/src/locales/fr.json"),
            ),
            (
                "it",
                include_str!("../../../../packages/bridge-i18n/src/locales/it.json"),
            ),
        ] {
            let catalog: Value =
                serde_json::from_str(source).expect("checked shared locale catalog");
            let reduced = KEYS
                .iter()
                .map(|key| ((*key).to_owned(), catalog[*key].clone()))
                .collect::<serde_json::Map<_, _>>();
            messages.insert(locale.into(), Value::Object(reduced));
        }
        Value::Object(messages)
    })
}
fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
pub(super) fn page(success: bool, language: &UiLanguage) -> String {
    let messages = messages();
    let initial = if messages.get(&language.preference).is_some() {
        language.preference.as_str()
    } else {
        "en"
    };
    let key = |success_key: &str, failure_key: &str| {
        escape(
            messages[initial][if success { success_key } else { failure_key }]
                .as_str()
                .expect("checked callback message"),
        )
    };
    let data = json!({"success":success,"language":language,"messages":messages})
        .to_string()
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026");
    include_str!("callback.html")
        .replace("@@LANG@@", initial)
        .replace(
            "@@TITLE@@",
            &key("auth.callback.success.title", "auth.callback.failure.title"),
        )
        .replace(
            "@@MESSAGE@@",
            &key(
                "auth.callback.success.message",
                "auth.callback.failure.message",
            ),
        )
        .replace(
            "@@FOOTER@@",
            &if success {
                String::new()
            } else {
                key(
                    "auth.callback.failure.footer",
                    "auth.callback.failure.footer",
                )
            },
        )
        .replace("/*@@STYLE@@*/", include_str!("callback.css"))
        .replace("@@BRAND@@", include_str!("brand.svg"))
        .replace("@@DATA@@", &data)
        .replace("@@SCRIPT@@", include_str!("callback.js"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn callback_templates_are_self_contained_and_export_only_public_ui_state() {
        for (locale, _) in messages().as_object().unwrap() {
            let language = UiLanguage {
                preference: locale.clone(),
                revision: 0,
                system_languages: vec![],
            };
            for success in [false, true] {
                let html = page(success, &language);
                assert!(!html.contains("@@"));
                assert!(html.contains("class=\"card-pf\""));
                assert!(html.contains(&format!("lang=\"{locale}\"")));
                assert!(!html.contains("<script src="));
                assert!(!html.contains("id=\"kc-login\""));
                assert!(html.contains("if (config.success) setTimeout(close, 7000)"));
                if let Ok(path) = std::env::var("BRIDGE_CALLBACK_PREVIEW_DIR") {
                    std::fs::create_dir_all(&path).unwrap();
                    std::fs::write(
                        std::path::Path::new(&path).join(format!(
                            "{locale}-{}.html",
                            if success { "success" } else { "failure" }
                        )),
                        html,
                    )
                    .unwrap();
                }
            }
        }
    }
}
