use std::sync::Mutex;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::ChaCha20Poly1305;
use hkdf::Hkdf;
use rand::rngs::OsRng;
use rand::RngCore;
use reqwest::Client;
use serde_json::{json, Value};
use sha2::Sha256;
use x25519_dalek::{PublicKey as XPublicKey, StaticSecret as XSecret};

use crate::support::consts::net::{
    BROWSER_AGENT, CONNECT_TIMEOUT_SECS, READ_TIMEOUT_SECS, SOLVER_POLL_MILLIS, TURNSTILE_ACTION,
    TURNSTILE_PAGE, TURNSTILE_SITEKEY,
};
use crate::support::error::{AppError, AppResult};

const PROTOCOL: &str = "solver-secure-v3";
const SESSION_PATH: &str = "/secure/session";
const REQUEST_PATH: &str = "/secure/request";
const SERVER_SIGNER: &str = "xthsHtWJEGZjUAvQAW8KyJPDDJz6LLcOpV/ChEfRwCo=";
const SOLVER_FILE: &str = "solver/solver.yaml";

#[derive(serde::Serialize)]
struct Envelope {
    session_id: String,
    request_id: String,
    counter: u64,
    ciphertext: String,
}

pub struct Gate {
    base: String,
    http: Client,
    session_id: String,
    tx: ChaCha20Poly1305,
    rx: ChaCha20Poly1305,
    counter: Mutex<u64>,
}

fn aad(session_id: &str, request_id: &str, counter: u64, direction: &str) -> Vec<u8> {
    json!([direction, counter, session_id, request_id, PROTOCOL])
        .to_string()
        .into_bytes()
}

pub struct SolverSettings {
    pub url: String,
}

pub fn read_settings(text: &str) -> SolverSettings {
    let mut url = String::new();
    let mut in_block = false;

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if !line.starts_with(' ') && !line.starts_with('\t') {
            in_block = trimmed == "solver:";
            continue;
        }
        if !in_block {
            continue;
        }
        let (key, rest) = match trimmed.split_once(':') {
            Some(pair) => pair,
            None => continue,
        };
        let value = rest.trim().trim_matches('"').trim_matches('\'');
        if key.trim() == "url" {
            url = value.trim_end_matches('/').to_string();
        }
    }

    SolverSettings { url }
}

impl Gate {
    pub async fn open(url: &str) -> AppResult<Gate> {
        let base = url.trim().trim_end_matches('/');
        if base.is_empty() {
            return Err(AppError::config(format!(
                "{} carries no solver url",
                SOLVER_FILE
            )));
        }
        let label = crate::support::consts::net::SOLVER_NAME;
        let http = Client::builder()
            .connect_timeout(Duration::from_secs(CONNECT_TIMEOUT_SECS))
            .timeout(Duration::from_secs(READ_TIMEOUT_SECS))
            .user_agent(BROWSER_AGENT)
            .build()
            .map_err(|_| AppError::network("the solver client could not be built"))?;

        let mut seed = [0u8; 32];
        OsRng.fill_bytes(&mut seed);
        let secret = XSecret::from(seed);
        let public = XPublicKey::from(&secret);
        let mut nonce_raw = [0u8; 16];
        OsRng.fill_bytes(&mut nonce_raw);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_secs() as i64)
            .unwrap_or_default();

        let body = async {
            let reply = http
                .post(format!("{}{}", base, SESSION_PATH))
                .json(&json!({
                    "version": PROTOCOL,
                    "client_key": B64.encode(public.as_bytes()),
                    "client": label,
                    "ts": stamp,
                    "nonce": hex(&nonce_raw),
                }))
                .send()
                .await
                .map_err(|_| AppError::network("the solver could not be reached"))?;
            let status = reply.status();
            let text = reply.text().await.unwrap_or_default();
            if !status.is_success() {
                let detail = serde_json::from_str::<Value>(&text)
                    .ok()
                    .and_then(|value| {
                        value
                            .get("detail")
                            .and_then(Value::as_str)
                            .map(|row| row.to_string())
                    })
                    .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
                return Err(AppError::network(format!(
                    "the solver refused the handshake: {}",
                    detail
                )));
            }
            serde_json::from_str::<Value>(&text)
                .map_err(|_| AppError::network("the solver handshake was not understood"))
        }
        .await?;

        if body.get("version").and_then(Value::as_str) != Some(PROTOCOL) {
            return Err(AppError::network("the solver speaks another protocol"));
        }
        let session_id = body
            .get("session_id")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::network("the solver did not open a session"))?
            .to_string();
        let server_key = B64
            .decode(
                body.get("server_key")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AppError::network("the solver did not hand over a key"))?,
            )
            .map_err(|_| AppError::network("the solver key was not understood"))?;
        let salt = B64
            .decode(body.get("salt").and_then(Value::as_str).unwrap_or_default())
            .map_err(|_| AppError::network("the solver salt was not understood"))?;
        if server_key.len() != 32 {
            return Err(AppError::network("the solver key has the wrong size"));
        }
        let server_bytes: [u8; 32] = server_key
            .as_slice()
            .try_into()
            .map_err(|_| AppError::network("the solver key has the wrong size"))?;
        let signature = B64
            .decode(
                body.get("server_sig")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AppError::network("the solver did not sign the handshake"))?,
            )
            .map_err(|_| AppError::network("the solver signature was not understood"))?;
        let signer_bytes = B64
            .decode(SERVER_SIGNER)
            .map_err(|_| AppError::config("the pinned solver signer is malformed"))?;
        let signer: [u8; 32] = signer_bytes
            .as_slice()
            .try_into()
            .map_err(|_| AppError::config("the pinned solver signer has the wrong size"))?;
        let signer = ed25519_dalek::VerifyingKey::from_bytes(&signer)
            .map_err(|_| AppError::config("the pinned solver signer is malformed"))?;

        let mut message = format!("{}|{}|", PROTOCOL, session_id).into_bytes();
        message.extend_from_slice(&salt);
        message.extend_from_slice(b"|");
        message.extend_from_slice(&server_key);
        message.extend_from_slice(b"|");
        message.extend_from_slice(label.as_bytes());
        let signature: [u8; 64] = signature
            .as_slice()
            .try_into()
            .map_err(|_| AppError::network("the solver signature has the wrong size"))?;
        use ed25519_dalek::{Signature, Verifier};
        signer
            .verify(&message, &Signature::from_bytes(&signature))
            .map_err(|_| AppError::network("the solver handshake was forged"))?;

        let shared = secret.diffie_hellman(&XPublicKey::from(server_bytes));
        let info = format!("{}:{}:{}", PROTOCOL, session_id, label);
        let mut both = [0u8; 64];
        Hkdf::<Sha256>::new(Some(&salt), shared.as_bytes())
            .expand(info.as_bytes(), &mut both)
            .map_err(|_| AppError::network("the solver session could not be derived"))?;

        Ok(Gate {
            base: base.to_string(),
            http,
            session_id,
            tx: ChaCha20Poly1305::new_from_slice(&both[..32])
                .map_err(|_| AppError::network("the solver session could not be derived"))?,
            rx: ChaCha20Poly1305::new_from_slice(&both[32..])
                .map_err(|_| AppError::network("the solver session could not be derived"))?,
            counter: Mutex::new(0),
        })
    }

    async fn call(&self, op: &str, params: Value) -> AppResult<Value> {
        let counter = {
            let mut guard = self
                .counter
                .lock()
                .map_err(|_| AppError::network("the solver session lock was not available"))?;
            *guard += 1;
            *guard
        };
        let request_id = {
            let mut raw = [0u8; 16];
            OsRng.fill_bytes(&mut raw);
            hex(&raw)
        };
        let nonce = counter.to_be_bytes();
        let mut nonce_block = [0u8; 12];
        nonce_block[4..].copy_from_slice(&nonce);
        let mut body = match params {
            Value::Object(map) => map,
            _ => serde_json::Map::new(),
        };
        body.insert("op".to_string(), json!(op));
        let body = Value::Object(body);
        let envelope = Envelope {
            session_id: self.session_id.clone(),
            request_id: request_id.clone(),
            counter,
            ciphertext: B64.encode(
                self.tx
                    .encrypt(
                        &nonce_block.into(),
                        Payload {
                            msg: body.to_string().as_bytes(),
                            aad: aad(&self.session_id, &request_id, counter, "c2s").as_slice(),
                        },
                    )
                    .map_err(|_| AppError::network("the solver request could not be sealed"))?,
            ),
        };

        let reply = self
            .http
            .post(format!("{}{}", self.base, REQUEST_PATH))
            .json(&serde_json::to_value(&envelope).unwrap_or(Value::Null))
            .send()
            .await
            .map_err(|_| AppError::network("the solver could not be reached"))?;
        if !reply.status().is_success() {
            return Err(AppError::network("the solver refused the task"));
        }
        let outer: Value = reply
            .json()
            .await
            .map_err(|_| AppError::network("the solver reply was not understood"))?;
        for (field, expected) in [
            ("session_id", self.session_id.as_str()),
            ("request_id", request_id.as_str()),
        ] {
            if outer.get(field).and_then(Value::as_str) != Some(expected) {
                return Err(AppError::network("the solver reply belongs elsewhere"));
            }
        }
        if outer.get("counter").and_then(Value::as_u64) != Some(counter) {
            return Err(AppError::network("the solver reply belongs elsewhere"));
        }
        let ciphertext = B64
            .decode(
                outer
                    .get("ciphertext")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AppError::network("the solver reply was not understood"))?,
            )
            .map_err(|_| AppError::network("the solver reply was not understood"))?;
        let plain = self
            .rx
            .decrypt(
                &nonce_block.into(),
                Payload {
                    msg: ciphertext.as_slice(),
                    aad: aad(&self.session_id, &request_id, counter, "s2c").as_slice(),
                },
            )
            .map_err(|_| AppError::network("the solver reply was tampered with"))?;
        serde_json::from_slice(&plain)
            .map_err(|_| AppError::network("the solver reply was not understood"))
    }

    pub async fn token(&self, polls: u32) -> AppResult<String> {
        let submit = self
            .call(
                "turnstile",
                json!({
                    "url": TURNSTILE_PAGE,
                    "sitekey": TURNSTILE_SITEKEY,
                    "action": TURNSTILE_ACTION,
                }),
            )
            .await?;
        let code = submit
            .get("status_code")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if code != 202 {
            return Err(AppError::network("the solver refused the task"));
        }
        let task = submit
            .pointer("/body/task_id")
            .and_then(Value::as_str)
            .ok_or_else(|| AppError::network("the solver did not return a task"))?;
        self.wait(task, polls).await
    }

    async fn wait(&self, task: &str, polls: u32) -> AppResult<String> {
        for _ in 0..polls.max(1) {
            tokio::time::sleep(Duration::from_millis(SOLVER_POLL_MILLIS)).await;
            let reply = match self.call("result", json!({ "id": task })).await {
                Ok(value) => value,
                Err(_) => continue,
            };
            let code = reply
                .get("status_code")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if code == 202 {
                continue;
            }
            if code != 200 {
                return Err(AppError::network(
                    "the solver could not pass the human check",
                ));
            }
            let state = reply
                .pointer("/body/status")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_ascii_lowercase();
            match state.as_str() {
                "success" | "ready" | "done" => {
                    let token = reply
                        .pointer("/body/value")
                        .and_then(Value::as_str)
                        .or_else(|| reply.pointer("/body/token").and_then(Value::as_str))
                        .unwrap_or_default()
                        .trim()
                        .to_string();
                    if token.is_empty() {
                        return Err(AppError::network("the solver returned an empty token"));
                    }
                    return Ok(token);
                }
                "error" | "failed" => {
                    return Err(AppError::network(
                        "the solver could not pass the human check",
                    ))
                }
                _ => continue,
            }
        }
        Err(AppError::network("the solver ran out of time"))
    }
}

fn hex(raw: &[u8]) -> String {
    raw.iter().map(|byte| format!("{:02x}", byte)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_reader_takes_the_url() {
        let text = "solver:\n  url: https://example.test/\n";
        let settings = read_settings(text);
        assert_eq!(settings.url, "https://example.test");
    }

    #[test]
    fn another_block_is_ignored() {
        let text = "other:\n  url: https://wrong.test\n";
        let settings = read_settings(text);
        assert!(settings.url.is_empty());
    }

    #[test]
    fn a_quoted_url_loses_its_quotes() {
        let settings = read_settings("solver:\n  url: \"https://quoted.test\"\n");
        assert_eq!(settings.url, "https://quoted.test");
    }

    #[test]
    fn the_aad_binds_protocol_session_and_direction() {
        let left = aad("sid", "rid", 7, "c2s");
        let right = aad("sid", "rid", 7, "s2c");
        assert_ne!(left, right);
        assert_eq!(left, aad("sid", "rid", 7, "c2s"));
    }

    #[test]
    fn the_family_name_is_the_one_the_solver_knows() {
        assert_eq!(crate::support::consts::net::SOLVER_NAME, "sirius");
    }
}
