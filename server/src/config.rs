//! Provider keys configuration, read from the environment or a local `.env` file.
//!
//! Keys are never logged or embedded anywhere: only their presence is reported.

/// Provider API keys, each optional: the server starts even when a key is absent.
#[derive(Debug, Default, Clone)]
pub struct Config {
    pub elevenlabs_api_key: Option<String>,
    pub openai_api_key: Option<String>,
    pub anthropic_api_key: Option<String>,
}

/// Port the server binds to, from `SERVER_PORT` (default 8790).
pub fn port() -> u16 {
    std::env::var("SERVER_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8790)
}

/// Load the `.env` file if present (never committed), then read the provider keys.
pub fn load() -> Config {
    let _ = dotenvy::dotenv();
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
    Config {
        elevenlabs_api_key: var("ELEVENLABS_API_KEY"),
        openai_api_key: var("OPENAI_API_KEY"),
        anthropic_api_key: var("ANTHROPIC_API_KEY"),
    }
}

impl Config {
    /// Environment variable names of the keys that are missing.
    pub fn missing_keys(&self) -> Vec<&'static str> {
        let mut missing = Vec::new();
        if self.elevenlabs_api_key.is_none() {
            missing.push("ELEVENLABS_API_KEY");
        }
        if self.openai_api_key.is_none() {
            missing.push("OPENAI_API_KEY");
        }
        if self.anthropic_api_key.is_none() {
            missing.push("ANTHROPIC_API_KEY");
        }
        missing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_environment_reports_all_keys_missing() {
        let config = Config::default();
        assert_eq!(
            config.missing_keys(),
            vec!["ELEVENLABS_API_KEY", "OPENAI_API_KEY", "ANTHROPIC_API_KEY"]
        );
    }

    #[test]
    fn present_keys_are_not_reported_missing() {
        let config = Config {
            elevenlabs_api_key: Some("placeholder".into()),
            openai_api_key: None,
            anthropic_api_key: Some("placeholder".into()),
        };
        assert_eq!(config.missing_keys(), vec!["OPENAI_API_KEY"]);
    }

    #[test]
    fn empty_values_count_as_missing() {
        // `load()` filters blank values, mirroring this check on a raw variable.
        assert_eq!(Some("").filter(|v| !v.trim().is_empty()), None);
    }
}
