use crate::support::banner::print_banner;
use crate::support::cfg::loader::Setup;
use crate::support::consts::app::{APIKEY_FILE, RETRY_PAUSE_SECS};
use crate::support::error::{AppError, AppResult};
use crate::support::log::format::{clean_text, countdown, gap, lg, lr, ly, mask_key};

pub async fn run(setup: &Setup, count: usize) -> AppResult<()> {
    let count = count.max(1);
    let mut round = 0usize;
    let mut slot = 0usize;

    loop {
        round += 1;
        ly(&format!("Starting automation cycle number {}", round));

        for index in 0..count {
            if index > 0 {
                gap();
            }

            loop {
                let route = setup.proxy_for(slot);
                slot += 1;
                match crate::job::onboard::signup(setup, route).await {
                    Ok(account) => {
                        lg(&format!(
                            "The key {} was minted and appended to {}",
                            mask_key(&account.api_key),
                            APIKEY_FILE
                        ));
                        break;
                    }
                    Err(err) => {
                        lr(&format!(
                            "The account {} stopped {}",
                            index + 1,
                            clean_text(&err.to_string(), "for an unknown reason")
                        ));
                        if err.is_limited() {
                            countdown(RETRY_PAUSE_SECS, "A fresh account starts in").await;
                            continue;
                        }
                        countdown(RETRY_PAUSE_SECS, "Same account resumes in").await;
                    }
                }
            }
        }

        gap();
        countdown(setup.config.sleep_seconds(), "Next cycle starts in").await;
        print_banner();
    }
}

pub fn target_from(value: Option<&String>) -> AppResult<usize> {
    let raw = match value {
        Some(raw) => raw.trim().to_string(),
        None => return Err(AppError::config("create needs the number of accounts")),
    };

    let count: usize = raw
        .parse()
        .map_err(|_| AppError::config("the account count has to be a whole number"))?;

    if count == 0 {
        return Err(AppError::config("the account count has to be at least one"));
    }

    if count > 500 {
        return Err(AppError::config(
            "the account count can not exceed five hundred",
        ));
    }

    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_count_is_refused() {
        assert!(target_from(None).is_err());
    }

    #[test]
    fn a_written_count_is_read() {
        assert_eq!(target_from(Some(&"7".to_string())).unwrap(), 7);
    }

    #[test]
    fn zero_and_words_are_refused() {
        assert!(target_from(Some(&"0".to_string())).is_err());
        assert!(target_from(Some(&"many".to_string())).is_err());
    }

    #[test]
    fn an_absurd_count_is_refused() {
        assert!(target_from(Some(&"100000".to_string())).is_err());
    }
}
