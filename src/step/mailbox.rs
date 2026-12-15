use serde_json::{json, Value};

use crate::net::client::{Reply, Site};
use crate::net::egress::Proxy;
use crate::support::consts::app::{
    EMAIL_PREFIX, EMAIL_RANDOM_LEN, MAIL_POLLS, MAIL_POLL_SECONDS, MAIL_RETRY_SECONDS,
};
use crate::support::consts::net::{GUERRILLA_URL, MAIL_IO_URL, MAIL_LOL_URL, MAIL_URL};
use crate::support::error::{AppError, AppResult};
use crate::wire::shape::{
    domain_list, guerrilla_body, guerrilla_ids, mail_io_bodies, mail_lol_bodies, message_ids,
    verify_token,
};
use rand::rngs::OsRng;
use rand::RngCore;

const DOMAIN_ATTEMPTS: u32 = 4;
const MESSAGE_LIMIT: usize = 4;

enum Inbox {
    MailTm { site: Site, token: String },
    MailIo { site: Site, address: String },
    MailLol { site: Site, token: String },
    Guerrilla { site: Site, sid: String },
}

pub struct Mailbox {
    inbox: Inbox,
    address: String,
}

impl Mailbox {
    pub async fn open(proxy: Option<&Proxy>) -> AppResult<Mailbox> {
        let mut reasons: Vec<String> = Vec::new();
        let mut opened: Option<Mailbox> = None;

        if opened.is_none() {
            match mail_io(proxy).await {
                Ok(mailbox) => opened = Some(mailbox),
                Err(err) => reasons.push(err.to_string()),
            }
        }
        if opened.is_none() {
            match mail_tm(proxy).await {
                Ok(mailbox) => opened = Some(mailbox),
                Err(err) => reasons.push(err.to_string()),
            }
        }
        if opened.is_none() {
            match mail_lol(proxy).await {
                Ok(mailbox) => opened = Some(mailbox),
                Err(err) => reasons.push(err.to_string()),
            }
        }
        if opened.is_none() {
            match guerrilla(proxy).await {
                Ok(mailbox) => opened = Some(mailbox),
                Err(err) => reasons.push(err.to_string()),
            }
        }

        match opened {
            Some(mailbox) => Ok(mailbox),
            None => Err(AppError::api(reasons.join("; "))),
        }
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    async fn blobs(&self) -> AppResult<Vec<String>> {
        match &self.inbox {
            Inbox::MailTm { site, token } => {
                let reply = site
                    .get_with(
                        "/messages",
                        &[("authorization", format!("Bearer {}", token))],
                    )
                    .await?;
                if !reply.is_success() {
                    return Err(AppError::api("the mailbox could not be listed"));
                }
                let mut blobs = Vec::new();
                for id in message_ids(&reply.text).iter().take(MESSAGE_LIMIT) {
                    let path = format!("/messages/{}", id);
                    let reply = site
                        .get_with(&path, &[("authorization", format!("Bearer {}", token))])
                        .await?;
                    if reply.is_success() {
                        blobs.push(reply.text);
                    }
                }
                Ok(blobs)
            }
            Inbox::MailIo { site, address } => {
                let path = format!("/api/v3/email/{}/messages", address);
                let reply = site.get(&path).await?;
                if !reply.is_success() {
                    return Err(AppError::api("the mailbox could not be listed"));
                }
                Ok(mail_io_bodies(&reply.text))
            }
            Inbox::MailLol { site, token } => {
                let path = format!("/v2/inbox?token={}", token);
                let reply = site.get(&path).await?;
                if !reply.is_success() {
                    return Err(AppError::api("the mailbox could not be listed"));
                }
                Ok(mail_lol_bodies(&reply.text))
            }
            Inbox::Guerrilla { site, sid } => {
                let path = format!("/ajax.php?f=check_email&seq=0&sid_token={}", sid);
                let reply = site.get(&path).await?;
                if !reply.is_success() {
                    return Err(AppError::api("the mailbox could not be listed"));
                }
                let mut blobs = Vec::new();
                for id in guerrilla_ids(&reply.text).iter().take(MESSAGE_LIMIT) {
                    let path = format!("/ajax.php?f=fetch_email&email_id={}&sid_token={}", id, sid);
                    let reply = site.get(&path).await?;
                    if reply.is_success() {
                        if let Some(body) = guerrilla_body(&reply.text) {
                            blobs.push(body);
                        }
                    }
                }
                Ok(blobs)
            }
        }
    }

    pub async fn wait_quiet(&self) -> AppResult<String> {
        let mut sink = |_round: u32| {};
        self.wait_for_token(&mut sink).await
    }

    pub async fn wait_for_token(&self, on_poll: &mut dyn FnMut(u32)) -> AppResult<String> {
        for round in 0..MAIL_POLLS {
            on_poll(round);
            tokio::time::sleep(std::time::Duration::from_secs(MAIL_POLL_SECONDS)).await;
            let blobs = match self.blobs().await {
                Ok(blobs) => blobs,
                Err(_) => continue,
            };
            for blob in blobs {
                if let Some(token) = verify_token(&blob) {
                    return Ok(token);
                }
            }
        }
        Err(AppError::api("no verification mail arrived"))
    }
}

async fn domain_pool(site: &Site) -> AppResult<Vec<String>> {
    let mut reason = "the mailbox provider offers no domain right now".to_string();
    for attempt in 0..DOMAIN_ATTEMPTS {
        if attempt > 0 {
            let wait = MAIL_RETRY_SECONDS * u64::from(attempt);
            tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
        }
        let reply = match site.get("/domains").await {
            Ok(reply) => reply,
            Err(err) => {
                reason = err.to_string();
                continue;
            }
        };
        if reply.status == 429 || reply.status >= 500 {
            reason = format!("the mailbox provider was busy with HTTP {}", reply.status);
            continue;
        }
        if !reply.is_success() {
            return Err(AppError::api(format!(
                "the mailbox domain list was refused with HTTP {}",
                reply.status
            )));
        }
        let active = domain_list(&reply.text);
        if !active.is_empty() {
            return Ok(active);
        }
        reason = "the mailbox provider offers no domain right now".to_string();
    }
    Err(AppError::api(reason))
}

async fn mail_tm(proxy: Option<&Proxy>) -> AppResult<Mailbox> {
    let site = Site::open(MAIL_URL, proxy)?;
    let active = domain_pool(&site).await?;

    for attempt in 0..active.len() * 3 {
        let domain = &active[attempt % active.len()];
        let address = format!("{}{}@{}", EMAIL_PREFIX, hex(EMAIL_RANDOM_LEN / 2), domain);
        let password = hex(16);
        let reply = site
            .post_json(
                "/accounts",
                &json!({ "address": address, "password": password }),
            )
            .await?;
        if reply.status == 201 {
            let token = adopt(&site, &address, &password).await?;
            return Ok(Mailbox {
                inbox: Inbox::MailTm { site, token },
                address,
            });
        }
        if reply.status == 429 || reply.status == 422 {
            tokio::time::sleep(std::time::Duration::from_secs(MAIL_RETRY_SECONDS)).await;
            continue;
        }
        return Err(AppError::api(format!(
            "the mailbox was refused with HTTP {}",
            reply.status
        )));
    }
    Err(AppError::api("the mailbox could not be created"))
}

async fn adopt(site: &Site, address: &str, password: &str) -> AppResult<String> {
    let reply = site
        .post_json(
            "/token",
            &json!({ "address": address, "password": password }),
        )
        .await?;
    if !reply.is_success() {
        return Err(AppError::api("the mailbox token was refused"));
    }
    let value: Value = serde_json::from_str(&reply.text)
        .map_err(|_| AppError::api("the mailbox token was not readable"))?;
    value
        .get("token")
        .and_then(Value::as_str)
        .map(|token| token.to_string())
        .ok_or_else(|| AppError::api("the mailbox did not hand over a token"))
}

async fn mail_io(proxy: Option<&Proxy>) -> AppResult<Mailbox> {
    let site = Site::open(MAIL_IO_URL, proxy)?;
    let reply = site.post_json("/api/v3/email/new", &json!({})).await?;
    if !reply.is_success() {
        return Err(AppError::api(format!(
            "the second mailbox provider was refused with HTTP {}",
            reply.status
        )));
    }
    let value: Value = serde_json::from_str(&reply.text)
        .map_err(|_| AppError::api("the second mailbox was not readable"))?;
    let address = value
        .get("email")
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::api("the second mailbox gave no address"))?
        .to_string();
    Ok(Mailbox {
        inbox: Inbox::MailIo {
            site,
            address: address.clone(),
        },
        address,
    })
}

async fn mail_lol(proxy: Option<&Proxy>) -> AppResult<Mailbox> {
    let site = Site::open(MAIL_LOL_URL, proxy)?;
    let reply = site.post_json("/v2/inbox/create", &json!({})).await?;
    if !reply.is_success() {
        return Err(AppError::api(format!(
            "the third mailbox provider was refused with HTTP {}",
            reply.status
        )));
    }
    let value: Value = serde_json::from_str(&reply.text)
        .map_err(|_| AppError::api("the third mailbox was not readable"))?;
    let address = value
        .get("address")
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::api("the third mailbox gave no address"))?
        .to_string();
    let token = value
        .get("token")
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::api("the third mailbox gave no token"))?
        .to_string();
    Ok(Mailbox {
        inbox: Inbox::MailLol { site, token },
        address,
    })
}

async fn guerrilla(proxy: Option<&Proxy>) -> AppResult<Mailbox> {
    let site = Site::open(GUERRILLA_URL, proxy)?;
    let reply = site.get("/ajax.php?f=get_email_address&lang=en").await?;
    if !reply.is_success() {
        return Err(AppError::api(format!(
            "the fourth mailbox provider was refused with HTTP {}",
            reply.status
        )));
    }
    let value: Value = serde_json::from_str(&reply.text)
        .map_err(|_| AppError::api("the fourth mailbox was not readable"))?;
    let address = value
        .get("email_addr")
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::api("the fourth mailbox gave no address"))?
        .to_string();
    let sid = value
        .get("sid_token")
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::api("the fourth mailbox gave no session"))?
        .to_string();
    Ok(Mailbox {
        inbox: Inbox::Guerrilla { site, sid },
        address,
    })
}

#[allow(dead_code)]
pub fn is_mail_reply(reply: &Reply) -> bool {
    reply.is_success()
}

fn hex(len: usize) -> String {
    let mut raw = vec![0u8; len];
    OsRng.fill_bytes(&mut raw);
    raw.iter().map(|byte| format!("{:02x}", byte)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mail_reply_is_judged_by_status_only() {
        let ok = Reply {
            status: 201,
            text: String::new(),
            location: None,
            headers: Vec::new(),
        };
        assert!(is_mail_reply(&ok));
        let bad = Reply {
            status: 422,
            text: String::new(),
            location: None,
            headers: Vec::new(),
        };
        assert!(!is_mail_reply(&bad));
    }

    #[test]
    fn the_random_part_has_the_configured_length() {
        assert_eq!(hex(6).chars().count(), 12);
        assert_ne!(hex(6), hex(6));
    }
}
