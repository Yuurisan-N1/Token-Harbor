use rand::rngs::OsRng;
use rand::RngCore;

use crate::net::client::{Reply, Site};
use crate::support::consts::app::{EMAIL_PREFIX, EMAIL_RANDOM_LEN, PASSWORD_MIN_LEN};
use crate::support::consts::net::{
    ACTION_ARGS_FIELD, ACTION_ID_FIELD, ACTION_KEY_FIELD, ACTION_REF, ACTION_ROOT_FIELD,
    ACTION_ROOT_VALUE, BASE_URL, PRECHECK_PATH, ROUTER_TREE, SIGNUP_PAGE,
};
use crate::support::device::Device;
use crate::support::error::{refusal, AppError, AppResult};
use crate::wire::form::Form;
use crate::wire::shape::rsc_refusal;

pub struct Identity {
    pub fingerprint: String,
    pub password: String,
    pub device: Device,
}

pub struct Envelope {
    pub action_id: String,
    pub action_args: String,
    pub action_key: String,
}

pub fn fresh_identity() -> Identity {
    Identity {
        fingerprint: uuid(),
        password: format!("TH-{}-{}!", hex(4), hex(4)),
        device: Device::fresh(),
    }
}

fn pull(html: &str, name: &str) -> Option<String> {
    let needle = format!("name=\"{}\" value=\"", name);
    let start = html.find(&needle)? + needle.len();
    let rest = &html[start..];
    let end = rest.find('"')?;
    Some(unescape(&rest[..end]))
}

fn unescape(text: &str) -> String {
    text.replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

fn action_id(raw: &str) -> Option<String> {
    let marker = "\"id\":\"";
    let start = raw.find(marker)? + marker.len();
    let rest = &raw[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

pub fn envelope(page: &str) -> AppResult<Envelope> {
    let raw = pull(page, ACTION_ID_FIELD)
        .ok_or_else(|| AppError::api("the signup page carried no action id"))?;
    let action_key = pull(page, ACTION_KEY_FIELD)
        .ok_or_else(|| AppError::api("the signup page carried no action key"))?;
    let action_id = action_id(&raw).unwrap_or_else(|| raw.clone());
    let action_args = pull(page, ACTION_ARGS_FIELD).unwrap_or_else(|| "[\"$undefined\"]".to_string());
    Ok(Envelope {
        action_id,
        action_args,
        action_key,
    })
}

pub async fn precheck(site: &Site, fingerprint: &str) -> AppResult<String> {
    let path = format!("{}?fp={}", PRECHECK_PATH, fingerprint);
    let reply = site
        .get_with(&path, &[("accept", "*/*".to_string())])
        .await?;
    if reply.challenged() {
        return Err(AppError::network(
            "the signup page kept the human check closed",
        ));
    }
    if !reply.is_success() {
        return Err(AppError::api(format!(
            "the signup precheck was refused with HTTP {}",
            reply.status
        )));
    }
    let value: serde_json::Value = serde_json::from_str(&reply.text)
        .map_err(|_| AppError::api("the signup precheck was not readable"))?;
    if value.get("needCaptcha").and_then(|row| row.as_bool()) == Some(true) {
        return Err(AppError::api("the server asked for a human check"));
    }
    Ok(value
        .get("token")
        .and_then(|row| row.as_str())
        .unwrap_or_default()
        .to_string())
}

pub async fn submit(
    site: &Site,
    email: &str,
    timezone: &str,
    identity: &Identity,
) -> AppResult<()> {
    if identity.password.chars().count() < PASSWORD_MIN_LEN {
        return Err(AppError::config("the generated password is too short"));
    }

    let page = site
        .get_with(SIGNUP_PAGE, &[("accept", "text/html".to_string())])
        .await?;
    if page.challenged() {
        return Err(AppError::network(
            "the signup page kept the human check closed",
        ));
    }
    if !page.is_success() {
        return Err(AppError::api(format!(
            "the signup page answered HTTP {}",
            page.status
        )));
    }
    let envelope = envelope(&page.text)?;
    let precheck = precheck(site, &identity.fingerprint).await?;

    let mut form = Form::new();
    form.field(ACTION_REF, "")
        .field(
            &format!("_1_{}", ACTION_ID_FIELD),
            &raw_action(&page.text),
        )
        .field(
            &format!("_1_{}", ACTION_ARGS_FIELD),
            &envelope.action_args,
        )
        .field(&format!("_1_{}", ACTION_KEY_FIELD), &envelope.action_key)
        .field("_1_device_fingerprint", &identity.fingerprint)
        .field("_1_timezone", timezone)
        .field("_1_age_confirmed", "1")
        .field("_1_next", "")
        .field("_1_email", email)
        .field("_1_password", &identity.password)
        .field("_1_invite_code", "")
        .field("_1_precheck_token", &precheck)
        .field(ACTION_ROOT_FIELD, ACTION_ROOT_VALUE);
    let (content_type, body) = form.finish();

    let extra: Vec<(&str, String)> = vec![
        ("next-action", envelope.action_id.clone()),
        ("next-router-state-tree", ROUTER_TREE.to_string()),
        ("origin", BASE_URL.to_string()),
        ("referer", format!("{}{}", BASE_URL, SIGNUP_PAGE)),
        ("user-agent", identity.device.agent.clone()),
    ];

    let reply = site
        .post_rsc(SIGNUP_PAGE, &content_type, body, &extra)
        .await?;
    judge(&reply)
}

fn raw_action(page: &str) -> String {
    pull(page, ACTION_ID_FIELD).unwrap_or_default()
}

pub async fn wait_for_cookie(site: &Site) -> AppResult<()> {
    if site.has_auth_cookie() {
        return Ok(());
    }
    Err(AppError::api(
        "the server did not hand over a session cookie",
    ))
}

fn judge(reply: &Reply) -> AppResult<()> {
    if reply.challenged() {
        return Err(AppError::network("the human check closed the signup"));
    }
    if reply.status == 400 {
        return Err(AppError::api("the server action envelope was refused"));
    }
    if let Some(text) = rsc_refusal(&reply.text) {
        return Err(AppError::api(refusal(&text)));
    }
    if reply.status >= 500 {
        return Err(AppError::api(
            "the server action threw while creating the account",
        ));
    }
    Ok(())
}

pub fn hex(len: usize) -> String {
    let mut raw = vec![0u8; len];
    OsRng.fill_bytes(&mut raw);
    raw.iter().map(|byte| format!("{:02x}", byte)).collect()
}

pub fn uuid() -> String {
    let mut raw = [0u8; 16];
    OsRng.fill_bytes(&mut raw);
    raw[6] = (raw[6] & 0x0f) | 0x40;
    raw[8] = (raw[8] & 0x3f) | 0x80;
    let body: String = raw.iter().map(|byte| format!("{:02x}", byte)).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &body[0..8],
        &body[8..12],
        &body[12..16],
        &body[16..20],
        &body[20..32]
    )
}

pub fn fresh_email(domain: &str) -> String {
    format!(
        "{}{}@{}",
        EMAIL_PREFIX,
        hex(EMAIL_RANDOM_LEN / 2),
        domain
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_uuid_has_the_expected_shape() {
        let text = uuid();
        let parts: Vec<&str> = text.split('-').collect();
        assert_eq!(parts.len(), 5);
        assert_eq!(parts[0].len(), 8);
        assert_eq!(parts[4].len(), 12);
    }

    #[test]
    fn the_envelope_is_pulled_from_the_hidden_inputs() {
        let page = "<input type=\"hidden\" name=\"$ACTION_1:0\" value=\"{&quot;id&quot;:&quot;abc&quot;,&quot;bound&quot;:&quot;$@1&quot;}\"/><input type=\"hidden\" name=\"$ACTION_1:1\" value=\"[&quot;$undefined&quot;]\"/><input type=\"hidden\" name=\"$ACTION_KEY\" value=\"k123\"/>";
        let found = envelope(page).unwrap();
        assert_eq!(found.action_id, "abc");
        assert_eq!(found.action_args, "[\"$undefined\"]");
        assert_eq!(found.action_key, "k123");
    }

    #[test]
    fn a_page_without_the_action_id_is_refused() {
        let page = "<input type=\"hidden\" name=\"$ACTION_KEY\" value=\"k123\"/>";
        assert!(envelope(page).is_err());
    }
}
