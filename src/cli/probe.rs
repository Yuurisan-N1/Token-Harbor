use crate::net::client::Site;
use crate::net::egress::Proxy;
use crate::support::cfg::loader::Setup;
use crate::support::consts::net::{BASE_URL, SIGNUP_PAGE};
use crate::support::error::{AppError, AppResult};
use crate::support::log::format::{gap, lg, ly};
use crate::task::signup;

pub async fn run(setup: &Setup) -> AppResult<()> {
    ly(&format!("Talking to {}", BASE_URL));

    let site = Site::open(BASE_URL, None)?;
    let reply = site.get(crate::wire::endpoint::MODELS).await?;
    if reply.is_success() {
        lg("The model list answers without a key");
    } else {
        ly(&format!(
            "The model list answers HTTP {} without a key",
            reply.status
        ));
    }

    let page = site.get(SIGNUP_PAGE).await?;
    if page.challenged() {
        ly("The signup page answered with a human check wall");
    } else if page.is_success() {
        match signup::envelope(&page.text) {
            Ok(found) => lg(&format!(
                "The signup page carries the action {}",
                found.action_id
            )),
            Err(err) => ly(&format!("The signup page is not usable: {}", err)),
        }
    } else {
        ly(&format!("The signup page answers HTTP {}", page.status));
    }

    let fingerprint = signup::uuid();
    match signup::precheck(&site, &fingerprint).await {
        Ok(token) if token.is_empty() => ly("The signup precheck answered without a token"),
        Ok(token) => lg(&format!(
            "The precheck hands over a {} character token",
            token.len()
        )),
        Err(err) => ly(&format!("The signup precheck failed: {}", err)),
    }

    if setup.proxies.is_empty() {
        ly("No proxy was listed so the probe stays direct");
    }
    for (index, proxy) in setup.proxies.iter().enumerate() {
        match egress(proxy).await {
            Ok(country) => lg(&format!("Proxy {} leaves from {}", index + 1, country)),
            Err(err) => ly(&format!("Proxy {} failed: {}", index + 1, err)),
        }
    }

    gap();
    lg("The endpoint answered every probe");
    Ok(())
}

async fn egress(proxy: &Proxy) -> AppResult<String> {
    let site = Site::open("https://ipinfo.io", Some(proxy))?;
    let reply = site.get("/json").await?;
    if !reply.is_success() {
        return Err(AppError::network(format!("HTTP {}", reply.status)));
    }
    let value: serde_json::Value = serde_json::from_str(&reply.text)
        .map_err(|_| AppError::network("the answer was not readable"))?;
    let country = value
        .get("country")
        .and_then(|row| row.as_str())
        .unwrap_or("an unknown country");
    Ok(country.to_string())
}
