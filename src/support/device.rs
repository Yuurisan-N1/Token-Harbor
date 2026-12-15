use rand::rngs::OsRng;
use rand::Rng;
use serde::{Deserialize, Serialize};

use crate::support::consts::net::BROWSER_AGENT;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Device {
    pub agent: String,
    pub brands: String,
    pub platform: String,
    pub mobile: String,
    pub language: String,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

const DESKTOP: &[(&str, &str, &str)] = &[
    (
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        "\"Google Chrome\";v=\"131\", \"Chromium\";v=\"131\", \"Not_A Brand\";v=\"24\"",
        "\"Windows\"",
    ),
    (
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36",
        "\"Chromium\";v=\"130\", \"Google Chrome\";v=\"130\", \"Not_A Brand\";v=\"24\"",
        "\"Windows\"",
    ),
    (
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/129.0.0.0 Safari/537.36",
        "\"Google Chrome\";v=\"129\", \"Chromium\";v=\"129\", \"Not_A Brand\";v=\"24\"",
        "\"Windows\"",
    ),
    (
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/128.0.0.0 Safari/537.36",
        "\"Chromium\";v=\"128\", \"Google Chrome\";v=\"128\", \"Not_A Brand\";v=\"24\"",
        "\"Windows\"",
    ),
    (
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        "\"Google Chrome\";v=\"131\", \"Chromium\";v=\"131\", \"Not_A Brand\";v=\"24\"",
        "\"macOS\"",
    ),
    (
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36",
        "\"Chromium\";v=\"130\", \"Google Chrome\";v=\"130\", \"Not_A Brand\";v=\"24\"",
        "\"macOS\"",
    ),
    (
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/129.0.0.0 Safari/537.36",
        "\"Google Chrome\";v=\"129\", \"Chromium\";v=\"129\", \"Not_A Brand\";v=\"24\"",
        "\"macOS\"",
    ),
    (
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0",
        "\"Microsoft Edge\";v=\"131\", \"Chromium\";v=\"131\", \"Not_A Brand\";v=\"24\"",
        "\"Windows\"",
    ),
    (
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36 Edg/130.0.0.0",
        "\"Microsoft Edge\";v=\"130\", \"Chromium\";v=\"130\", \"Not_A Brand\";v=\"24\"",
        "\"Windows\"",
    ),
    (
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0",
        "\"Microsoft Edge\";v=\"131\", \"Chromium\";v=\"131\", \"Not_A Brand\";v=\"24\"",
        "\"macOS\"",
    ),
];

const LANGUAGES: &[&str] = &[
    "en-US,en;q=0.9",
    "en-US,en;q=0.9,id;q=0.8",
    "en-GB,en;q=0.9",
    "en-CA,en;q=0.9",
    "en-US,en;q=0.8",
];

const SCREENS: &[(u32, u32, f64)] = &[
    (1920, 1080, 1.0),
    (1536, 864, 1.25),
    (1440, 900, 1.0),
    (1366, 768, 1.0),
    (1600, 900, 1.5),
    (2560, 1440, 1.25),
    (1280, 720, 1.0),
];

impl Device {
    pub fn fresh() -> Device {
        let mut rng = OsRng;
        let (agent, brands, platform) = DESKTOP[rng.gen_range(0..DESKTOP.len())];
        let language = LANGUAGES[rng.gen_range(0..LANGUAGES.len())];
        let (width, height, scale) = SCREENS[rng.gen_range(0..SCREENS.len())];
        Device {
            agent: agent.to_string(),
            brands: brands.to_string(),
            platform: platform.to_string(),
            mobile: "?0".to_string(),
            language: language.to_string(),
            width,
            height,
            scale,
        }
    }

    pub fn plain() -> Device {
        Device {
            agent: BROWSER_AGENT.to_string(),
            brands: "\"Google Chrome\";v=\"131\", \"Chromium\";v=\"131\", \"Not_A Brand\";v=\"24\""
                .to_string(),
            platform: "\"Windows\"".to_string(),
            mobile: "?0".to_string(),
            language: "en-US,en;q=0.9".to_string(),
            width: 1920,
            height: 1080,
            scale: 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_device_looks_like_a_real_browser() {
        let device = Device::fresh();
        assert!(device.agent.contains("Mozilla/5.0"));
        assert!(device.agent.contains("Chrome/") || device.agent.contains("Edg/"));
        assert!(device.brands.contains("Chromium"));
        assert!(device.platform.starts_with('"'));
        assert!(device.language.starts_with("en"));
        assert!(device.width >= 1280);
    }

    #[test]
    fn the_profiles_are_not_one_hardcoded_string() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..24 {
            seen.insert(Device::fresh().agent);
        }
        assert!(seen.len() > 1);
    }

    #[test]
    fn the_plain_profile_is_the_browser_agent() {
        assert_eq!(Device::plain().agent, BROWSER_AGENT);
    }
}
