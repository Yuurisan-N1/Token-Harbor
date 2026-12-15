use crate::support::banner::print_banner;
use crate::support::cfg::loader::Setup;
use crate::support::error::AppResult;
use crate::support::log::format::{clean_text, countdown, gap, lg, lr, ly, mask_key};

pub async fn run(setup: &Setup) -> AppResult<()> {
    let rows = crate::job::onboard::read_session(setup)?;
    if rows.is_empty() {
        ly("No account was stored yet so nothing can be refreshed");
        ly("Run create with a count to mint the first account");
        return Ok(());
    }

    let mut round = 0usize;
    let mut slot = 0usize;

    loop {
        round += 1;
        ly(&format!("Starting automation cycle number {}", round));

        for (index, row) in rows.iter().enumerate() {
            if index > 0 {
                gap();
            }
            let route = setup.proxy_for(slot);
            slot += 1;
            match crate::job::onboard::refresh(setup, row, route).await {
                Ok((answer, model)) => lg(&format!(
                    "The key {} answered {} on {}",
                    mask_key(&row.api_key),
                    clean_text(&answer, "the endpoint"),
                    model
                )),
                Err(err) => lr(&format!(
                    "The account {} stopped {}",
                    index + 1,
                    clean_text(&err.to_string(), "for an unknown reason")
                )),
            }
        }

        gap();
        countdown(setup.config.sleep_seconds(), "Next cycle starts in").await;
        print_banner();
    }
}
