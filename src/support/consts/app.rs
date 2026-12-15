pub const CONFIG_FILE: &str = "config.json";
pub const APIKEY_FILE: &str = "apikey.txt";
pub const SESSION_FILE: &str = "session.json";
pub const PROXY_FILE: &str = "proxy.txt";
pub const RETRY_PAUSE_SECS: u64 = 60;

pub const STEP_ATTEMPTS: u32 = 3;
pub const STEP_RETRY_MILLIS: u64 = 2000;
pub const MAIL_POLLS: u32 = 40;
pub const MAIL_POLL_SECONDS: u64 = 5;
pub const MAIL_RETRY_SECONDS: u64 = 20;
pub const EMAIL_PREFIX: &str = "th-";
pub const EMAIL_RANDOM_LEN: usize = 12;
pub const PASSWORD_MIN_LEN: usize = 12;
pub const KEY_PREFIX: &str = "thk_live_";
pub const KEY_NAME: &str = "tokenharbor";
pub const AUTH_COOKIE_MARK: &str = "sb-auth-auth-token";
