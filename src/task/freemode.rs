use serde_json::{json, Value};

use crate::net::client::Site;
use crate::support::consts::net::DASHBOARD_PAGE;
use crate::support::error::{refusal, AppError, AppResult};

const TURN_ON_TEXT: &str = concat!(
    "DeepSeek V4 Flash, MiMo V2.6 Flash, MiMo V2.5 and DeepSeek V4.1 Flash are currently available ",
    "through explicit free routes. Token Harbor may keep the requests and responses you send through ",
    "free models and use them for service diagnostics, safety, optimization, and to evaluate and ",
    "improve models and products. Your consent also covers free models we add later. Our staff may ",
    "read free-route conversations and may use third-party AI tools to help analyze them, and the ",
    "providers that serve free models may use them under their own terms, including to train their ",
    "own models. We do not train models on them ourselves. We also use the free-route content you ",
    "share to infer broad interest categories, only to choose which Token Harbor offers and ",
    "promotions we show you on our own website and apps; we do not give them to advertisers or ",
    "other third parties. Token Harbor does not use paid-route prompts or responses to train models, ",
    "and does not store them, apart from a cache of up to five minutes and short excerpts kept when ",
    "an automated safety check flags a request. The providers that serve your request process them ",
    "under their own terms."
);

const FOOTER_TEXT: &str = concat!(
    "Turn on free models to start using them. You can turn this off anytime. Turning this off stops ",
    "future free-route collection and new interest-category processing, and disables free models; ",
    "your existing interest summary stops being used within 20 days, and data already collected ",
    "while it was on may be retained."
);

pub async fn enable(site: &Site) -> AppResult<()> {
    let shown = format!("{}\n\n{}", TURN_ON_TEXT, FOOTER_TEXT);
    let reply = site
        .post_json(
            crate::wire::endpoint::PRIVACY,
            &json!({
                "free_models_enabled": true,
                "shown_text": shown,
                "screen": "consent_modal",
                "path": DASHBOARD_PAGE,
            }),
        )
        .await?;
    if reply.status == 400 {
        return Err(refusal(&reply.text));
    }
    if !reply.is_success() {
        return Err(AppError::api(format!(
            "the free models could not be switched on, the endpoint answered HTTP {}",
            reply.status
        )));
    }
    if state(&reply.text) == Some(false) {
        return Err(AppError::api(
            "the endpoint answered without switching the free models on",
        ));
    }
    Ok(())
}

pub async fn enabled(site: &Site) -> AppResult<bool> {
    let reply = site.get(crate::wire::endpoint::PRIVACY).await?;
    if !reply.is_success() {
        return Err(AppError::api(format!(
            "the free model state could not be read, the endpoint answered HTTP {}",
            reply.status
        )));
    }
    Ok(state(&reply.text).unwrap_or(false))
}

fn state(body: &str) -> Option<bool> {
    let value: Value = serde_json::from_str(body).ok()?;
    value.get("free_models_enabled")?.as_bool()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_consent_text_carries_both_paragraphs() {
        assert!(TURN_ON_TEXT.contains("Token Harbor may keep the requests and responses"));
        assert!(FOOTER_TEXT.contains("Turn on free models to start using them"));
    }

    #[test]
    fn the_state_is_read_from_the_answer() {
        assert_eq!(state(r#"{"ok":true,"free_models_enabled":true}"#), Some(true));
        assert_eq!(state(r#"{"ok":true,"free_models_enabled":false}"#), Some(false));
        assert_eq!(state("not json"), None);
    }

    #[test]
    fn the_privacy_path_is_the_one_the_browser_posts_to() {
        assert_eq!(crate::wire::endpoint::PRIVACY, "/api/me/privacy");
    }
}
