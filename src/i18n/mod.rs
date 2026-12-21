pub mod en;
pub mod id;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Id,
}

impl Lang {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "en" | "english" | "en-us" | "en_us" => Ok(Self::En),
            "id" | "indonesian" | "indonesia" | "id-id" | "id_id" => Ok(Self::Id),
            other => Err(format!(
                "Unsupported language '{other}'. Supported values: en, id"
            )),
        }
    }

    pub fn as_code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Id => "id",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::En => "English (en)",
            Self::Id => "Bahasa Indonesia (id)",
        }
    }

    /// Resolution priority: explicit CLI `--lang` > `RUST_REMOTE_LANG` env > persisted config > Indonesian (`id`).
    pub fn resolve(cli_override: Option<&str>, persisted: &str) -> Result<Self, String> {
        if let Some(raw) = cli_override {
            return Self::parse(raw);
        }
        if let Ok(env_lang) = std::env::var("RUST_REMOTE_LANG") {
            if !env_lang.trim().is_empty() {
                if let Ok(parsed) = Self::parse(&env_lang) {
                    return Ok(parsed);
                }
            }
        }
        Ok(Self::parse(persisted).unwrap_or(Self::Id))
    }
}

pub struct CliStrings {
    pub totp_header: &'static str,
    pub totp_newly_created: &'static str,
    pub totp_already_registered: &'static str,
    pub totp_scan_hint: &'static str,
    pub devices_empty: &'static str,
    pub device_revoked_prefix: &'static str,
    pub device_revoked_suffix: &'static str,
    pub device_not_found_prefix: &'static str,
    pub device_not_found_suffix: &'static str,
    pub config_header: &'static str,
    pub config_attempts: &'static str,
    pub config_minutes: &'static str,
    pub config_on: &'static str,
    pub config_off_locked: &'static str,
    pub config_requires_stepup: &'static str,
    pub config_language_label: &'static str,
    pub start_vnc_or_totp: &'static str,
    pub start_2fa_active: &'static str,
    pub start_2fa_off: &'static str,
    pub start_enrollment_active: &'static str,
    pub start_valid_secs: &'static str,
}

pub fn strings(lang: Lang) -> &'static CliStrings {
    match lang {
        Lang::En => &en::EN,
        Lang::Id => &id::ID,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_supported_languages_and_rejects_unknown() {
        assert_eq!(Lang::parse("en").unwrap(), Lang::En);
        assert_eq!(Lang::parse("English").unwrap(), Lang::En);
        assert_eq!(Lang::parse("id").unwrap(), Lang::Id);
        assert_eq!(Lang::parse("Indonesia").unwrap(), Lang::Id);
        assert!(Lang::parse("fr").is_err());
    }

    #[test]
    fn resolves_cli_override_over_persisted() {
        assert_eq!(Lang::resolve(Some("en"), "id").unwrap(), Lang::En);
        assert_eq!(Lang::resolve(Some("id"), "en").unwrap(), Lang::Id);
        assert_eq!(Lang::resolve(None, "en").unwrap(), Lang::En);
        assert_eq!(Lang::resolve(None, "unknown").unwrap(), Lang::Id);
    }

    #[test]
    fn returns_distinct_localized_tables() {
        assert_ne!(strings(Lang::En).totp_newly_created, strings(Lang::Id).totp_newly_created);
        assert_eq!(Lang::En.as_code(), "en");
        assert_eq!(Lang::Id.as_code(), "id");
    }
}
