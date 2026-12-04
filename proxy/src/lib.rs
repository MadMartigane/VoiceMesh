//! The VoiceMesh local dev proxy.
//!
//! Development only: it listens on `127.0.0.1`, never in production (Mad's
//! decision of 2026-12-04, `AGENTS.md`). Today it serves and saves the
//! configuration file; the ElevenLabs-shaped API routes that keep keys out of the
//! browser will be added next to it.
//!
//! Conventions follow the ElevenLabs API: routes under `/v1/`, JSON bodies, and
//! errors shaped `{"detail": {"status": "...", "message": "..."}}` (422 for an
//! invalid body).
//!
//! Routes:
//! - `GET /v1/voicemesh/config`: the configuration file, as saved (`{}` when the
//!   file does not exist yet). Keys are returned in clear: the proxy is local.
//!   The response carries `Cache-Control: no-store`.
//! - `PUT /v1/voicemesh/config`: validates the JSON body with the shared schema,
//!   refuses entries the page would silently drop, writes it atomically to the
//!   file (mode 600 on Unix, also forced if a stale temporary file already
//!   exists) and answers with the saved text. An invalid body changes nothing.
//!
//! The configuration is loaded and validated at start-up and kept in memory. A
//! `PUT` applies at once and is written to the file. A hand edit of the file
//! needs a restart of the proxy: there is no file watcher (see `DECISIONS.md`).

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::json;

/// The configuration schema, shared with the page so there is one definition.
/// Only `parse_config` is used here.
#[allow(dead_code)]
#[path = "../../src/config.rs"]
mod config;

/// Path of the configuration route.
pub const CONFIG_ROUTE: &str = "/v1/voicemesh/config";

/// The text served when no configuration file exists yet.
const EMPTY_CONFIG: &str = "{}\n";

/// The in-memory configuration and the file it is saved to.
pub struct ConfigStore {
    path: PathBuf,
    text: Mutex<String>,
}

impl ConfigStore {
    /// Loads the file and validates it. A missing file is an empty configuration;
    /// an unreadable or invalid file is an error (the proxy does not start).
    pub fn load(path: impl Into<PathBuf>) -> Result<Self, String> {
        let path = path.into();
        let text = match fs::read_to_string(&path) {
            Ok(text) => {
                validate(&text).map_err(|error| format!("{}: {error}", path.display()))?;
                text
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => EMPTY_CONFIG.to_owned(),
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        Ok(Self {
            path,
            text: Mutex::new(text),
        })
    }

    /// The configuration file path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn get(&self) -> String {
        self.text
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Validates `text`, writes it to the file, then keeps it in memory. Nothing
    /// changes when the validation or the write fails.
    fn set(&self, text: String) -> Result<String, SetError> {
        validate(&text).map_err(SetError::Invalid)?;
        let mut guard = self.text.lock().unwrap_or_else(PoisonError::into_inner);
        write_atomically(&self.path, &text).map_err(|error| SetError::Write(error.to_string()))?;
        guard.clone_from(&text);
        Ok(text)
    }
}

enum SetError {
    Invalid(String),
    Write(String),
}

/// A configuration must be a JSON object that the shared schema accepts, with
/// no entry the page would silently drop.
fn validate(text: &str) -> Result<(), String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|error| format!("invalid JSON: {error}"))?;
    if !value.is_object() {
        return Err("the configuration must be a JSON object".to_owned());
    }
    config::validate_config(text).map(|_| ())
}

/// Writes `text` next to the file, then renames it over the file, so a crash
/// never leaves a half-written configuration. The file holds keys: mode 600,
/// forced after open so a leftover temporary file cannot keep a looser mode.
fn write_atomically(path: &Path, text: &str) -> io::Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let result = options.open(&temporary).and_then(|mut file| {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        file.write_all(text.as_bytes())?;
        file.sync_all()
    });
    match result.and_then(|()| {
        fs::rename(&temporary, path)?;
        sync_parent(path)
    }) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = fs::remove_file(&temporary);
            Err(error)
        }
    }
}

/// Makes the rename durable: a file `sync_all` does not persist the directory
/// entry until the parent directory is synced too.
fn sync_parent(path: &Path) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::File::open(parent)?.sync_all()
}

/// An ElevenLabs-shaped error: `{"detail": {"status": ..., "message": ...}}`.
fn error(status: StatusCode, name: &str, message: &str) -> Response {
    (
        status,
        axum::Json(json!({"detail": {"status": name, "message": message}})),
    )
        .into_response()
}

fn json_text(text: String) -> Response {
    (
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        text,
    )
        .into_response()
}

async fn get_config(State(store): State<Arc<ConfigStore>>) -> Response {
    json_text(store.get())
}

async fn put_config(
    State(store): State<Arc<ConfigStore>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    // Only a JSON content type: a browser must preflight it, so another site
    // cannot send a configuration with a plain form.
    let is_json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("application/json"));
    if !is_json {
        return error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            "the content type must be application/json",
        );
    }
    match store.set(body) {
        Ok(text) => json_text(text),
        Err(SetError::Invalid(message)) => error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_configuration",
            &message,
        ),
        Err(SetError::Write(message)) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "write_failed",
            &format!("the configuration file could not be written: {message}"),
        ),
    }
}

/// `localhost`, `127.0.0.1` or `[::1]`, with or without a port.
fn is_local_authority(authority: &str) -> bool {
    let host = if let Some(rest) = authority.strip_prefix('[') {
        rest.split(']').next().unwrap_or_default()
    } else {
        authority.split(':').next().unwrap_or_default()
    };
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

/// Refuses a request whose `Host` is not local (DNS rebinding) or whose `Origin`
/// is not local (another site calling the proxy from the user's browser).
async fn local_only(request: Request, next: Next) -> Response {
    let headers = request.headers();
    let host_ok = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .is_some_and(is_local_authority);
    let origin_ok = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .is_none_or(|origin| {
            origin
                .split_once("://")
                .is_some_and(|(_, authority)| is_local_authority(authority))
        });
    if host_ok && origin_ok {
        next.run(request).await
    } else {
        error(
            StatusCode::FORBIDDEN,
            "forbidden",
            "the proxy only answers requests from localhost",
        )
    }
}

/// The proxy's routes.
pub fn app(store: Arc<ConfigStore>) -> Router {
    Router::new()
        .route(CONFIG_ROUTE, get(get_config).put(put_config))
        .layer(middleware::from_fn(local_only))
        .with_state(store)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    const FAKE: &str =
        r#"{"elevenlabs":{"api_key":"placeholder-key"},"tts":{"provider":"pocket"}}"#;

    fn request(method: &str, body: Option<&str>) -> Request<Body> {
        let mut builder = Request::builder()
            .method(method)
            .uri(CONFIG_ROUTE)
            .header(header::HOST, "localhost:8080");
        if let Some(body) = body {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            return builder.body(Body::from(body.to_owned())).unwrap();
        }
        builder.body(Body::empty()).unwrap()
    }

    async fn send(app: &Router, request: Request<Body>) -> (StatusCode, String) {
        let (status, _, body) = send_with_headers(app, request).await;
        (status, body)
    }

    async fn send_with_headers(
        app: &Router,
        request: Request<Body>,
    ) -> (StatusCode, HeaderMap, String) {
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, headers, String::from_utf8(bytes.to_vec()).unwrap())
    }

    fn assert_no_store(headers: &HeaderMap) {
        assert_eq!(
            headers
                .get(header::CACHE_CONTROL)
                .map(|value| value.as_bytes()),
            Some(b"no-store".as_slice())
        );
    }

    fn store(dir: &tempfile::TempDir, content: Option<&str>) -> Arc<ConfigStore> {
        let path = dir.path().join("local").join("config.local.json");
        if let Some(content) = content {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, content).unwrap();
        }
        Arc::new(ConfigStore::load(path).unwrap())
    }

    #[tokio::test]
    async fn a_missing_file_serves_an_empty_object() {
        let dir = tempfile::tempdir().unwrap();
        let app = app(store(&dir, None));
        let (status, headers, body) = send_with_headers(&app, request("GET", None)).await;
        assert_eq!(status, StatusCode::OK);
        assert_no_store(&headers);
        assert_eq!(body.trim(), "{}");
    }

    #[tokio::test]
    async fn get_serves_the_file_loaded_at_start_up() {
        let dir = tempfile::tempdir().unwrap();
        let app = app(store(&dir, Some(FAKE)));
        let (status, headers, body) = send_with_headers(&app, request("GET", None)).await;
        assert_eq!(status, StatusCode::OK);
        assert_no_store(&headers);
        assert_eq!(body, FAKE);
    }

    #[tokio::test]
    async fn put_saves_the_file_and_get_returns_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir, None);
        let app = app(Arc::clone(&store));
        let (status, headers, body) = send_with_headers(&app, request("PUT", Some(FAKE))).await;
        assert_eq!(status, StatusCode::OK);
        assert_no_store(&headers);
        assert_eq!(body, FAKE);
        assert_eq!(fs::read_to_string(store.path()).unwrap(), FAKE);
        let (_, body) = send(&app, request("GET", None)).await;
        assert_eq!(body, FAKE);
        // A restart reads the same configuration.
        let reloaded = ConfigStore::load(store.path()).unwrap();
        assert_eq!(reloaded.get(), FAKE);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(store.path()).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        assert!(!store.path().with_extension("json.tmp").exists());
    }

    #[tokio::test]
    async fn an_invalid_body_is_refused_and_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir, Some(FAKE));
        let app = app(Arc::clone(&store));
        for bad in [
            "{",
            "[]",
            r#"{"llm":{"engines":"nope"}}"#,
            r#"{"tts":{"provider":"azure"}}"#,
        ] {
            let (status, body) = send(&app, request("PUT", Some(bad))).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
            let value: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert_eq!(value["detail"]["status"], "invalid_configuration");
            assert!(value["detail"]["message"].is_string());
        }
        assert_eq!(fs::read_to_string(store.path()).unwrap(), FAKE);
        let (_, body) = send(&app, request("GET", None)).await;
        assert_eq!(body, FAKE);
    }

    #[tokio::test]
    async fn put_needs_a_json_content_type() {
        let dir = tempfile::tempdir().unwrap();
        let app = app(store(&dir, None));
        let plain = Request::builder()
            .method("PUT")
            .uri(CONFIG_ROUTE)
            .header(header::HOST, "localhost:8080")
            .header(header::CONTENT_TYPE, "text/plain")
            .body(Body::from(FAKE))
            .unwrap();
        let (status, _) = send(&app, plain).await;
        assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }

    #[tokio::test]
    async fn a_foreign_host_or_origin_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let app = app(store(&dir, Some(FAKE)));
        let mut rebinding = request("GET", None);
        rebinding
            .headers_mut()
            .insert(header::HOST, "evil.example:8787".parse().unwrap());
        assert_eq!(send(&app, rebinding).await.0, StatusCode::FORBIDDEN);
        let mut foreign = request("GET", None);
        foreign
            .headers_mut()
            .insert(header::ORIGIN, "https://evil.example".parse().unwrap());
        assert_eq!(send(&app, foreign).await.0, StatusCode::FORBIDDEN);
        let mut local = request("GET", None);
        local
            .headers_mut()
            .insert(header::ORIGIN, "http://127.0.0.1:8080".parse().unwrap());
        assert_eq!(send(&app, local).await.0, StatusCode::OK);
    }

    #[tokio::test]
    async fn put_refuses_entries_the_page_would_drop() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir, Some(FAKE));
        let app = app(Arc::clone(&store));
        let dropped = r#"{"llm":{"engines":[{"id":"x","model":"m","base_url":""}]}}"#;
        let (status, body) = send(&app, request("PUT", Some(dropped))).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        let value: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(value["detail"]["status"], "invalid_configuration");
        assert!(
            value["detail"]["message"]
                .as_str()
                .is_some_and(|message| message.contains("base_url")),
            "{body}"
        );
        assert_eq!(fs::read_to_string(store.path()).unwrap(), FAKE);
    }

    #[tokio::test]
    #[cfg(unix)]
    async fn a_stale_temporary_file_is_published_with_mode_600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir, Some(FAKE));
        let mut temporary = store.path().as_os_str().to_owned();
        temporary.push(".tmp");
        let temporary = PathBuf::from(temporary);
        fs::write(&temporary, "stale").unwrap();
        let mut permissions = fs::metadata(&temporary).unwrap().permissions();
        permissions.set_mode(0o644);
        fs::set_permissions(&temporary, permissions).unwrap();
        let app = app(Arc::clone(&store));
        let (status, _) = send(&app, request("PUT", Some(FAKE))).await;
        assert_eq!(status, StatusCode::OK);
        let mode = fs::metadata(store.path()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(!temporary.exists());
    }

    #[test]
    fn an_invalid_file_stops_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        fs::write(&path, "{").unwrap();
        assert!(ConfigStore::load(&path).is_err());
    }

    #[test]
    fn local_authorities() {
        for ok in [
            "localhost",
            "localhost:8080",
            "127.0.0.1:8787",
            "[::1]:8787",
        ] {
            assert!(is_local_authority(ok), "{ok}");
        }
        for bad in [
            "evil.example",
            "127.0.0.1.evil.example",
            "localhost.evil.example:80",
            "",
        ] {
            assert!(!is_local_authority(bad), "{bad}");
        }
    }
}
