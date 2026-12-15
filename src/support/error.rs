use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("{0}")]
    Config(String),
    #[error("{0}")]
    Network(String),
    #[error("{0}")]
    Api(String),
    #[error("{0}")]
    Limited(String),
}

impl AppError {
    pub fn config(message: impl Into<String>) -> AppError {
        AppError::Config(message.into())
    }

    pub fn network(message: impl Into<String>) -> AppError {
        AppError::Network(message.into())
    }

    pub fn api(message: impl Into<String>) -> AppError {
        AppError::Api(message.into())
    }

    pub fn limited(message: impl Into<String>) -> AppError {
        AppError::Limited(message.into())
    }

    pub fn is_limited(&self) -> bool {
        matches!(self, AppError::Limited(_))
    }
}

impl From<wreq::Error> for AppError {
    fn from(err: wreq::Error) -> AppError {
        if err.is_timeout() {
            AppError::Network("the request timed out".to_string())
        } else if err.is_connect() {
            AppError::Network("the connection could not be established".to_string())
        } else if err.is_decode() {
            AppError::Network("the reply could not be read".to_string())
        } else {
            AppError::Network("the request failed".to_string())
        }
    }
}

impl From<serde_json::Error> for AppError {
    fn from(_: serde_json::Error) -> AppError {
        AppError::Network("the reply could not be read".to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;

pub fn refusal(message: &str) -> AppError {
    let text = message.to_ascii_lowercase();
    let known = if text.contains("reload_and_retry") || text.contains("stale_text") {
        "the consent text moved on and the page has to be read again"
    } else if text.contains("bot check failed") || text.contains("needcaptcha") {
        "the human check was refused"
    } else if text.contains("at least 18") {
        "the age confirmation was missing"
    } else if text.contains("verify your email") {
        "the mailbox has not been verified yet"
    } else if text.contains("free_models_disabled") {
        "the free models are still switched off for this account"
    } else if text.contains("rate limit") || text.contains("too many") {
        return AppError::limited("the server is rate limiting the mailbox");
    } else if text.contains("invalid server action") {
        "the server action envelope was refused"
    } else if text.contains("already registered") || text.contains("already exists") {
        "the mailbox is already used by an account"
    } else if text.contains("unauthorized") || text.contains("sign in first") {
        "the session was refused"
    } else {
        return AppError::api(short(message));
    };
    AppError::api(known)
}

fn short(message: &str) -> String {
    let clean: String = message
        .chars()
        .filter(|c| !c.is_control())
        .take(120)
        .collect();
    let clean = clean.trim();
    if clean.is_empty() {
        "the endpoint refused the request without a reason".to_string()
    } else {
        format!("the endpoint answered {}", clean)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_refusal_is_written_for_a_human() {
        assert_eq!(
            refusal("Bot check failed. Please refresh and try again.").to_string(),
            "the human check was refused"
        );
        assert_eq!(
            refusal("Please confirm that you are at least 18 years old.").to_string(),
            "the age confirmation was missing"
        );
        assert_eq!(
            refusal("Verify your email address to use the API.").to_string(),
            "the mailbox has not been verified yet"
        );
    }

    #[test]
    fn a_moved_consent_text_asks_for_a_fresh_read() {
        let err = refusal("reload_and_retry");
        assert!(err.to_string().contains("read again"));
    }

    #[test]
    fn a_rate_limit_is_flagged_as_limited() {
        assert!(refusal("Rate limit reached").is_limited());
        assert!(!refusal("SOMETHING_NEW").is_limited());
    }

    #[test]
    fn an_unknown_refusal_keeps_the_endpoint_words() {
        let text = refusal("SOMETHING_NEW").to_string();
        assert!(text.starts_with("the endpoint answered "));
        assert!(text.contains("SOMETHING_NEW"));
    }

    #[test]
    fn an_empty_refusal_still_reads() {
        assert_eq!(
            refusal("   ").to_string(),
            "the endpoint refused the request without a reason"
        );
    }
}
