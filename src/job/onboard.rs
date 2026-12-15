use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::net::client::Site;
use crate::net::egress::Proxy;
use crate::support::cfg::loader::Setup;
use crate::support::consts::app::{
    APIKEY_FILE, KEY_NAME, KEY_PREFIX, SESSION_FILE, STEP_ATTEMPTS, STEP_RETRY_MILLIS,
};
use crate::support::consts::net::BASE_URL;
use crate::support::device::Device;
use crate::support::error::{AppError, AppResult};
use crate::support::log::format::{gap, lg, ly, mask_email, mask_key, status};
use crate::task::mailbox::Mailbox;
use crate::task::{freemode, keyring, signup, verify};
use crate::wire::shape::{model_ids, plaintext_key};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub password: String,
    pub api_key: String,
    pub created_at: String,
    #[serde(default)]
    pub device: Option<Device>,
}

#[derive(Debug, Clone)]
pub struct Account {
    pub email: String,
    pub password: String,
    pub api_key: String,
    pub device: Device,
}

pub async fn signup(setup: &Setup, route: Option<&Proxy>) -> AppResult<Account> {
    if let Some(route) = route {
        ly(&format!("Using proxy {}", route.masked()));
    }

    let identity = signup::fresh_identity();
    let site = Site::open_as(BASE_URL, route, identity.device.clone())?;

    status("Opening the mailbox");
    let mailbox = Mailbox::open(route).await?;
    lg(&format!(
        "The inbox is open for {}",
        mask_email(mailbox.address())
    ));

    status("Creating the account");
    signup::submit(
        &site,
        mailbox.address(),
        &setup.config.timezone(),
        &identity,
    )
    .await?;
    signup::wait_for_cookie(&site).await?;
    lg("The account password was accepted by the server");

    status("Waiting for the verification mail");
    let token = again(|| mailbox.wait_quiet()).await?;

    again(|| verify::follow(&site, &token)).await?;
    lg("The account was verified by the server");

    status("Turning the free models on");
    again(|| freemode::enable(&site)).await?;
    let free = freemode::enabled(&site).await.unwrap_or(false);
    if free {
        lg("The free models are on for this account");
    } else {
        ly("The free models stay off for this account");
    }

    status("Creating the key");
    let key = again(|| keyring::create(&site, KEY_NAME)).await?;
    if !key.starts_with(KEY_PREFIX) {
        ly("The key came back without the expected prefix");
    }
    lg(&format!("Key: {}", mask_key(&key)));

    let account = Account {
        email: mailbox.address().to_string(),
        password: identity.password.clone(),
        api_key: key,
        device: identity.device.clone(),
    };
    save_key(setup, &account)?;
    save_row(setup, &account)?;
    lg(&format!(
        "The key was appended to {} and the account to {}",
        APIKEY_FILE, SESSION_FILE
    ));
    Ok(account)
}

pub async fn refresh(
    setup: &Setup,
    row: &Entry,
    route: Option<&Proxy>,
) -> AppResult<(String, String)> {
    let _ = setup;
    if let Some(route) = route {
        ly(&format!("Using proxy {}", route.masked()));
    }
    let device = row.device.clone().unwrap_or_else(Device::plain);
    let mut site = Site::open_as(BASE_URL, route, device)?;
    site.adopt(&row.api_key);

    status("Reading the model list");
    let rows = again(|| models(&site)).await?;
    lg(&format!("The model list answers with {} models", rows.len()));

    status("Sending one chat");
    let model = pick(&rows);
    let answer =
        again(|| chat(&site, &model, "Reply with the single word OK and nothing else")).await?;
    if !model.ends_with(":free") {
        ly("No free route was listed so a paid one answered instead");
    }
    Ok((answer, model))
}

fn pick(rows: &[String]) -> String {
    rows.iter()
        .find(|id| id.ends_with(":free"))
        .cloned()
        .unwrap_or_else(|| rows[0].clone())
}

async fn again<T, F, Fut>(mut step: F) -> AppResult<T>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = AppResult<T>>,
{
    let mut left = STEP_ATTEMPTS.max(1);
    loop {
        match step().await {
            Ok(value) => return Ok(value),
            Err(err) => {
                left -= 1;
                if left == 0 || !worth_again(&err) {
                    return Err(err);
                }
                tokio::time::sleep(Duration::from_millis(STEP_RETRY_MILLIS)).await;
            }
        }
    }
}

fn worth_again(err: &AppError) -> bool {
    matches!(err, AppError::Network(_))
}

fn save_key(setup: &Setup, account: &Account) -> AppResult<()> {
    let path = setup.apikey_path();
    let mut body = std::fs::read_to_string(&path).unwrap_or_default();
    if !body.is_empty() && !body.ends_with('\n') {
        body.push('\n');
    }
    body.push_str(&account.api_key);
    body.push('\n');
    std::fs::write(&path, body).map_err(|err| {
        AppError::config(format!("{} could not be written: {}", APIKEY_FILE, err))
    })
}

fn save_row(setup: &Setup, account: &Account) -> AppResult<()> {
    let path = setup.session_path();
    let body = std::fs::read_to_string(&path).unwrap_or_default();
    let mut book = read_book(&body);
    book.insert(
        account.email.clone(),
        serde_json::to_value(Entry {
            password: account.password.clone(),
            api_key: account.api_key.clone(),
            created_at: now(),
            device: Some(account.device.clone()),
        })
        .unwrap_or(serde_json::Value::Null),
    );
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&serde_json::Value::Object(book)).unwrap_or_default(),
    )
    .map_err(|err| AppError::config(format!("{} could not be written: {}", SESSION_FILE, err)))
}

pub fn read_session(setup: &Setup) -> AppResult<Vec<Entry>> {
    let path = setup.session_path();
    let body = std::fs::read_to_string(&path).unwrap_or_default();
    Ok(read_book(&body).into_values().filter_map(entry_of).collect())
}

fn read_book(body: &str) -> serde_json::Map<String, serde_json::Value> {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default()
}

fn entry_of(value: serde_json::Value) -> Option<Entry> {
    serde_json::from_value::<Entry>(value).ok()
}

pub async fn models(site: &Site) -> AppResult<Vec<String>> {
    let reply = site.get(crate::wire::endpoint::MODELS).await?;
    if !reply.is_success() {
        return Err(AppError::api(format!(
            "the model list was refused with HTTP {}",
            reply.status
        )));
    }
    let rows = model_ids(&reply.text);
    if rows.is_empty() {
        return Err(AppError::api("the endpoint returned no model"));
    }
    Ok(rows)
}

pub async fn chat(site: &Site, model: &str, prompt: &str) -> AppResult<String> {
    let body = serde_json::json!({
        "model": model,
        "messages": [{ "role": "user", "content": prompt }],
        "max_tokens": 1024,
    });
    let reply = site.post_json(crate::wire::endpoint::CHAT, &body).await?;
    if !reply.is_success() {
        return Err(AppError::api(format!(
            "the chat was refused with HTTP {}",
            reply.status
        )));
    }
    match crate::wire::shape::chat_text(&reply.text) {
        Some(text) => Ok(text),
        None => Err(AppError::api("the reply carried no message")),
    }
}

fn now() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

#[allow(dead_code)]
pub fn plaintext(body: &str) -> Option<String> {
    plaintext_key(body)
}

#[allow(dead_code)]
pub fn gap_line() {
    gap();
}

#[allow(dead_code)]
pub fn path_of(root: &Path, name: &str) -> PathBuf {
    root.join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_entry_carries_the_device() {
        let entry = Entry {
            password: "p".to_string(),
            api_key: "thk_live_x".to_string(),
            created_at: "2026-11-20 10:00:00".to_string(),
            device: Some(Device::plain()),
        };
        let value = serde_json::to_value(&entry).unwrap();
        assert_eq!(value.as_object().unwrap().len(), 4);
        assert_eq!(value["api_key"], "thk_live_x");
        assert!(value["device"]["agent"]
            .as_str()
            .unwrap()
            .contains("Mozilla/5.0"));
    }

    #[test]
    fn an_old_entry_without_a_device_still_reads() {
        let text = r#"{"th-a@b.test":{"password":"p","api_key":"k","created_at":"x"}}"#;
        let book: serde_json::Value = serde_json::from_str(text).unwrap();
        let row: Entry = serde_json::from_value(book["th-a@b.test"].clone()).unwrap();
        assert!(row.device.is_none());
    }

    #[test]
    fn the_session_reader_skips_a_broken_row() {
        let text = r#"{"good":{"password":"p","api_key":"k","created_at":"x"},"bad":"nope"}"#;
        let rows: Vec<Entry> = read_book(text).into_values().filter_map(entry_of).collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].api_key, "k");
    }

    #[tokio::test]
    async fn a_timed_out_step_is_tried_again() {
        let mut calls = 0u32;
        let value = again(|| {
            calls += 1;
            let round = calls;
            async move {
                if round < 3 {
                    Err(AppError::network("the request timed out"))
                } else {
                    Ok(round)
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(value, 3);
        assert_eq!(calls, 3);
    }

    #[tokio::test]
    async fn a_refusal_is_not_tried_again() {
        let mut calls = 0u32;
        let outcome: AppResult<()> = again(|| {
            calls += 1;
            async { Err(AppError::api("the endpoint refused")) }
        })
        .await;
        assert!(outcome.is_err());
        assert_eq!(calls, 1);
    }

    #[test]
    fn a_free_model_is_preferred_over_the_first_row() {
        let rows = vec!["paid-model".to_string(), "mimo-v2.6-flash:free".to_string()];
        assert_eq!(pick(&rows), "mimo-v2.6-flash:free");
        let rows = vec!["only-model".to_string()];
        assert_eq!(pick(&rows), "only-model");
    }

    #[test]
    fn the_account_carries_the_three_pieces() {
        let account = Account {
            email: "th-a@b.test".to_string(),
            password: "secret".to_string(),
            api_key: "thk_live_abc".to_string(),
            device: Device::plain(),
        };
        assert_eq!(account.email, "th-a@b.test");
        assert_eq!(account.password, "secret");
    }
}
