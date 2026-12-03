//! Asks ElevenLabs for a single-use token that lets the browser open the Scribe
//! WebSocket without sending the long-lived API key (a browser cannot set
//! headers on a WebSocket).

use std::fmt;

use gloo_net::http::Request;
use serde::Deserialize;

/// Endpoint of the single-use token for the realtime transcription.
pub const TOKEN_URL: &str = "https://api.elevenlabs.io/v1/single-use-token/realtime_scribe";

/// Why a token could not be obtained. Never carries the API key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenError {
    /// No key was entered.
    MissingKey,
    /// The request did not reach ElevenLabs (offline, blocked, CORS).
    Network(String),
    /// ElevenLabs answered with an error status.
    Http(u16),
    /// The answer is not the expected `{ "token": "..." }`.
    BadResponse,
}

impl fmt::Display for TokenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingKey => write!(f, "Aucune clé API saisie."),
            Self::Network(detail) => write!(f, "Réseau : {detail}"),
            Self::Http(401) => write!(f, "Clé refusée par ElevenLabs (401)."),
            Self::Http(status) => write!(f, "ElevenLabs a répondu avec l'erreur {status}."),
            Self::BadResponse => write!(f, "Réponse inattendue d'ElevenLabs."),
        }
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    token: String,
}

/// Extracts the token from the JSON body of the token endpoint.
pub fn parse_token_response(body: &str) -> Result<String, TokenError> {
    serde_json::from_str::<TokenResponse>(body)
        .map(|response| response.token)
        .ok()
        .filter(|token| !token.is_empty())
        .ok_or(TokenError::BadResponse)
}

/// Shortens a token for display: the first characters, then an ellipsis.
pub fn truncate_token(token: &str) -> String {
    const VISIBLE: usize = 10;
    if token.chars().count() <= VISIBLE {
        return token.to_owned();
    }
    let head: String = token.chars().take(VISIBLE).collect();
    format!("{head}…")
}

/// Requests a token valid 15 minutes and consumed by its first use.
pub async fn fetch_single_use_token(api_key: &str) -> Result<String, TokenError> {
    let api_key = api_key.trim();
    if api_key.is_empty() {
        return Err(TokenError::MissingKey);
    }
    let response = Request::post(TOKEN_URL)
        .header("xi-api-key", api_key)
        .send()
        .await
        .map_err(|error| TokenError::Network(error.to_string()))?;
    if !response.ok() {
        return Err(TokenError::Http(response.status()));
    }
    let body = response
        .text()
        .await
        .map_err(|error| TokenError::Network(error.to_string()))?;
    parse_token_response(&body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_token() {
        assert_eq!(
            parse_token_response(r#"{"token":"sutkn_1234567890"}"#),
            Ok("sutkn_1234567890".to_owned())
        );
    }

    #[test]
    fn rejects_malformed_or_empty_answers() {
        assert_eq!(parse_token_response("nope"), Err(TokenError::BadResponse));
        assert_eq!(parse_token_response("{}"), Err(TokenError::BadResponse));
        assert_eq!(
            parse_token_response(r#"{"token":""}"#),
            Err(TokenError::BadResponse)
        );
    }

    #[test]
    fn truncates_long_tokens_only() {
        assert_eq!(truncate_token("sutkn_1234567890abcdef"), "sutkn_1234…");
        assert_eq!(truncate_token("short"), "short");
    }

    #[test]
    fn errors_never_mention_a_key() {
        assert!(TokenError::Http(401).to_string().contains("401"));
    }
}
