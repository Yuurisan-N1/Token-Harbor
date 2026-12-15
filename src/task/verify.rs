use crate::net::client::Site;
use crate::support::error::{AppError, AppResult};

#[allow(dead_code)]
pub async fn send(site: &Site) -> AppResult<()> {
    let reply = site
        .post_json(crate::wire::endpoint::SEND_MAIL, &serde_json::json!({}))
        .await?;
    if reply.is_success() {
        return Ok(());
    }
    Err(AppError::api(format!(
        "the verification mail was not queued, the endpoint answered HTTP {}",
        reply.status
    )))
}

pub async fn follow(site: &Site, token: &str) -> AppResult<()> {
    let path = format!("/verify-email?token={}", token);
    let reply = site.get(&path).await?;
    if reply.is_success() || reply.status == 307 || reply.status == 308 {
        return Ok(());
    }
    Err(AppError::api(format!(
        "the mailbox could not be verified, the endpoint answered HTTP {}",
        reply.status
    )))
}
