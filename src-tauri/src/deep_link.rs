//! Deep-link (`mooshieui://`) validation, pending cold-start queue, and Tauri wiring.
//!
//! Only `mooshieui://artist?tags=...` URLs are accepted; all other hosts,
//! paths, and schemes are ignored.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Event emitted to the frontend once mounted when a deep-link arrives.
pub const DEEP_LINK_EVENT: &str = "mooshieui:deep-link";

const MAX_URL_BYTES: usize = 4096;
const DEDUPE_WINDOW: Duration = Duration::from_millis(750);

/// Validate an incoming `mooshieui://artist?tags=...` deep link.
///
/// Enforces the v1 URL contract strictly:
/// - `mooshieui` scheme only
/// - `artist` host only, with empty or `/` path
/// - no userinfo or port
/// - non-empty `tags` query param after stripping control characters
/// - total URL byte length <= [`MAX_URL_BYTES`]
pub fn validate_artist_deep_link(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_URL_BYTES {
        return None;
    }

    let parsed = url::Url::parse(trimmed).ok()?;
    if parsed.scheme() != "mooshieui" {
        return None;
    }
    if !parsed
        .host_str()
        .is_some_and(|h| h.eq_ignore_ascii_case("artist"))
    {
        return None;
    }
    if !matches!(parsed.path(), "" | "/") {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() || parsed.port().is_some() {
        return None;
    }

    let tags_value = parsed
        .query_pairs()
        .find(|(k, _)| k == "tags")
        .map(|(_, v)| v)?;
    let cleaned_tags: String = tags_value.chars().filter(|c| !c.is_control()).collect();
    if cleaned_tags.trim().is_empty() {
        return None;
    }

    Some(trimmed.to_string())
}

/// Return the first valid `mooshieui://artist` deep-link URL from CLI args or event URLs.
pub fn extract_first_artist_deep_link<I, S>(candidates: I) -> Option<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    candidates
        .into_iter()
        .find_map(|candidate| validate_artist_deep_link(candidate.as_ref()))
}

#[derive(Default)]
struct PendingState {
    pending_url: Option<String>,
    frontend_ready: bool,
    last_delivered: Option<(String, Instant)>,
}

/// Thread-safe state bridging cold-start deep links and live `on_open_url` events.
#[derive(Default)]
pub struct PendingDeepLink(Mutex<PendingState>);

impl PendingDeepLink {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record an incoming validated deep-link URL.
    ///
    /// Deduplicates identical URLs arriving within [`DEDUPE_WINDOW`] (common when
    /// `single-instance` and `on_open_url` or `get_current` both fire on launch).
    /// Returns `Some(url)` when the frontend is already mounted and ready to receive
    /// an immediate event, or `None` when queued for cold-start drain or deduplicated.
    pub fn deliver_or_queue(&self, url: String) -> Option<String> {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if let Some((ref prev_url, prev_at)) = state.last_delivered {
            if prev_url == &url && now.duration_since(prev_at) < DEDUPE_WINDOW {
                return None;
            }
        }
        state.last_delivered = Some((url.clone(), now));

        if state.frontend_ready {
            Some(url)
        } else {
            state.pending_url = Some(url);
            None
        }
    }

    /// Mark the frontend as ready to accept live events and return any queued URL.
    pub fn take_and_mark_ready(&self) -> Option<String> {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        state.frontend_ready = true;
        state.pending_url.take()
    }
}

/// Restore and focus the main desktop window, unless running in hidden browser mode.
#[cfg(feature = "desktop")]
pub fn focus_main_window(app: &tauri::AppHandle) {
    use tauri::Manager;

    if let Some(app_state) = app.try_state::<std::sync::Arc<crate::state::AppState>>() {
        let is_browser = app_state
            .config
            .try_read()
            .map(|c| c.browser_mode)
            .unwrap_or(false);
        if is_browser {
            return;
        }
    }

    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Handle one or more incoming deep-link URLs or CLI arguments on desktop.
#[cfg(feature = "desktop")]
pub fn handle_incoming_urls<I, S>(app: &tauri::AppHandle, urls: I)
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    use tauri::{Emitter, Manager};

    let Some(url) = extract_first_artist_deep_link(urls) else {
        return;
    };
    focus_main_window(app);

    let pending = app.state::<PendingDeepLink>();
    if let Some(emit_url) = pending.deliver_or_queue(url) {
        log::info!("[deep-link] emitting artist deep link to main window");
        let _ = app.emit(DEEP_LINK_EVENT, emit_url);
    } else {
        log::info!("[deep-link] queued or deduplicated artist deep link");
    }
}

/// Drain any cold-start deep-link URL queued before the frontend subscribed.
#[cfg(feature = "desktop")]
#[tauri::command]
pub fn take_pending_deep_link(
    pending: tauri::State<'_, PendingDeepLink>,
) -> Result<Option<String>, crate::error::AppError> {
    Ok(pending.take_and_mark_ready())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_artist_deep_links() {
        let single = "mooshieui://artist?tags=%40dairi&source=anima-gallery";
        assert_eq!(validate_artist_deep_link(single).as_deref(), Some(single));

        let weighted =
            "mooshieui://artist?tags=%40dairi%2C%28%40ebifurya%3A1.3%29&source=anima-gallery";
        assert_eq!(
            validate_artist_deep_link(weighted).as_deref(),
            Some(weighted)
        );

        let trailing_slash = "mooshieui://artist/?tags=%40dairi";
        assert_eq!(
            validate_artist_deep_link(trailing_slash).as_deref(),
            Some(trailing_slash)
        );

        let upper = "MOOSHIEUI://ARTIST?tags=%40dairi";
        assert_eq!(validate_artist_deep_link(upper).as_deref(), Some(upper));
    }

    #[test]
    fn rejects_disallowed_urls() {
        assert_eq!(
            validate_artist_deep_link("mooshieui://settings?tags=%40dairi"),
            None
        );
        assert_eq!(
            validate_artist_deep_link("mooshieui://generate?tags=%40dairi"),
            None
        );
        assert_eq!(
            validate_artist_deep_link("mooshieui://artist/evil?tags=%40dairi"),
            None
        );
        assert_eq!(
            validate_artist_deep_link("https://artist?tags=%40dairi"),
            None
        );
        assert_eq!(validate_artist_deep_link("javascript:alert(1)"), None);
        assert_eq!(validate_artist_deep_link("mooshieui://artist"), None);
        assert_eq!(validate_artist_deep_link("mooshieui://artist?tags="), None);
        assert_eq!(
            validate_artist_deep_link("mooshieui://artist?tags=%0A%0D%09"),
            None
        );
        assert_eq!(
            validate_artist_deep_link("mooshieui://user:pass@artist?tags=%40dairi"),
            None
        );
        assert_eq!(
            validate_artist_deep_link("mooshieui://artist:8080?tags=%40dairi"),
            None
        );
        let too_long = format!("mooshieui://artist?tags={}", "a".repeat(MAX_URL_BYTES));
        assert_eq!(validate_artist_deep_link(&too_long), None);
    }

    #[test]
    fn extracts_first_valid_candidate_from_args() {
        let args = [
            "--some-flag",
            "https://example.com",
            "mooshieui://settings?tags=foo",
            "mooshieui://artist?tags=%40dairi",
            "mooshieui://artist?tags=%40wlop",
        ];
        assert_eq!(
            extract_first_artist_deep_link(args).as_deref(),
            Some("mooshieui://artist?tags=%40dairi")
        );
    }

    #[test]
    fn pending_queue_handles_cold_start_ready_drain_and_dedupe() {
        let pending = PendingDeepLink::new();
        let url1 = "mooshieui://artist?tags=%40dairi".to_string();
        let url2 = "mooshieui://artist?tags=%40wlop".to_string();

        // Cold start: queues instead of emitting, and deduplicates immediate repeat.
        assert_eq!(pending.deliver_or_queue(url1.clone()), None);
        assert_eq!(pending.deliver_or_queue(url1.clone()), None);

        // First drain returns the queued URL and marks frontend ready.
        assert_eq!(pending.take_and_mark_ready(), Some(url1.clone()));
        // Second drain is empty.
        assert_eq!(pending.take_and_mark_ready(), None);

        // Identical URL within dedupe window is still suppressed after drain.
        assert_eq!(pending.deliver_or_queue(url1), None);

        // Distinct URL after ready returns immediately for event emission,
        // and immediate duplicate is suppressed.
        assert_eq!(pending.deliver_or_queue(url2.clone()), Some(url2.clone()));
        assert_eq!(pending.deliver_or_queue(url2), None);
    }
}
