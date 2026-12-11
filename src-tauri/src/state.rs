use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use tokio::process::Child;
use tokio::sync::{broadcast, Mutex, Notify, RwLock};
use tokio::task::JoinHandle;

use crate::comfyui::gpu_manager::GpuManager;
use crate::config::AppConfig;
#[cfg(any(feature = "desktop", feature = "server"))]
use crate::interrogator::InterrogatorState;
use crate::model_requests::ModelRequestState;
use crate::notifications::NotificationState;
#[cfg(any(feature = "desktop", feature = "server"))]
use crate::prompt_assistant::PromptAssistant;

/// Stored Tauri AppHandle so the headless web server can control the window.
#[cfg(feature = "desktop")]
pub type TauriAppHandle = tauri::AppHandle;

/// Current generation step progress for status badges (extension bridge, etc.).
#[derive(Debug, Clone, serde::Serialize)]
pub struct CurrentProgress {
    pub prompt_id: String,
    pub step: u64,
    pub max_steps: u64,
    pub percent: f64,
}

/// An event that can be sent to both Tauri and browser SSE clients.
#[derive(Clone, Debug)]
pub struct BroadcastEvent {
    pub event: String,
    pub payload: serde_json::Value,
}

/// Result slot for a held prompt: (prompt_id, worker_id) or error message.
pub type HeldPromptResult = Arc<Mutex<Option<Result<(String, u32), String>>>>;

/// A prompt held locally, waiting to be submitted to ComfyUI.
/// Used for fair queuing — only one prompt per user is submitted at a time.
pub struct HeldPrompt {
    pub workflow: serde_json::Value,
    pub username: Option<String>,
    /// The placeholder prompt_id returned to the client (for alias binding).
    pub placeholder_id: String,
    /// Optional explicit worker target (e.g. a remote or on-demand GPU worker).
    pub target_worker: Option<u32>,
    /// Signalled when this prompt is submitted to ComfyUI.
    pub submitted: Arc<Notify>,
    /// Filled in by the submission reactor after `queue_prompt`.
    pub result: HeldPromptResult,
}

/// Tracks which user submitted which prompt for per-user event isolation.
/// Uses std::sync::RwLock for fast, non-async reads in SSE stream filters.
/// Lock discipline: methods take one of these locks at a time where possible
/// (snapshot, drop, then take the next). When two must be held together the
/// order is `queue` before `held`, and `queue` before `owners`/`music_prompts`.
pub struct PromptQueue {
    /// prompt_id → username (None = admin/local)
    owners: std::sync::RwLock<HashMap<String, Option<String>>>,
    /// prompt_id → worker_id that is executing this prompt.
    worker_map: std::sync::RwLock<HashMap<String, u32>>,
    /// Bounded prompt_id -> worker_id cache retained after `finish()` so
    /// `/history`, `/view`, and gallery saves still route to the worker that
    /// generated the prompt.
    recent_workers: std::sync::RwLock<(HashMap<String, u32>, std::collections::VecDeque<String>)>,
    /// Standalone jobs (music, 3D) are polled by their own page, not restored
    /// into the image generation progress store by queue broadcasts. The value
    /// is the queue-update `kind` the frontend routes on.
    music_prompts: std::sync::RwLock<HashMap<String, &'static str>>,
    /// Ordered list of (prompt_id, username) for queue position tracking
    pub(crate) queue: std::sync::RwLock<Vec<(String, Option<String>)>>,
    /// Prompts waiting to be submitted to ComfyUI (fair queue held prompts).
    pub(crate) held: std::sync::Mutex<Vec<HeldPrompt>>,
    /// Notified when a held prompt should be submitted (after a completion).
    pub(crate) drain_notify: Notify,
    /// Maps ComfyUI's real prompt_id → our placeholder prompt_id.
    /// Used to translate WebSocket events so the frontend sees consistent IDs.
    aliases: std::sync::RwLock<HashMap<String, String>>,
    /// Real ComfyUI prompt_ids whose completion/error arrived before `bind_alias`
    /// was called (race condition in server mode), with when each was parked.
    /// `bind_alias` checks this map and immediately finishes the placeholder if
    /// the real_id is found here. Bounded by [`DEFERRED_FINISH_TTL`] and
    /// [`DEFERRED_FINISH_CAP`]: an id nothing ever binds must not stay forever.
    deferred_finishes: std::sync::RwLock<HashMap<String, std::time::Instant>>,
    /// Placeholder/real prompt ids explicitly canceled while submission may
    /// still be racing. Submission tasks check this before binding aliases.
    cancelled: std::sync::RwLock<std::collections::HashSet<String>>,
    /// When each prompt_id was enqueued (for submission-timeout detection).
    inserted_at: std::sync::RwLock<HashMap<String, std::time::Instant>>,
}

/// How long a parked early finish waits for its `bind_alias`. The race it covers
/// spans one `queue_prompt` round-trip, so anything older will never be bound.
const DEFERRED_FINISH_TTL: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// Most early finishes parked at once; the oldest is dropped beyond this.
const DEFERRED_FINISH_CAP: usize = 1024;

impl Default for PromptQueue {
    fn default() -> Self {
        Self::new()
    }
}

/// A prompt id plus its placeholder/real-id aliases, resolved against an
/// already-locked (or snapshotted) alias map.
fn related_ids_in(aliases: &HashMap<String, String>, prompt_id: &str) -> Vec<String> {
    let placeholder = aliases
        .get(prompt_id)
        .cloned()
        .unwrap_or_else(|| prompt_id.to_string());
    let mut ids = vec![placeholder.clone()];
    if prompt_id != placeholder {
        ids.push(prompt_id.to_string());
    }
    for (real_id, alias_placeholder) in aliases.iter() {
        if alias_placeholder == &placeholder && !ids.iter().any(|id| id == real_id) {
            ids.push(real_id.clone());
        }
    }
    ids
}

impl PromptQueue {
    pub fn new() -> Self {
        Self {
            owners: std::sync::RwLock::new(HashMap::new()),
            worker_map: std::sync::RwLock::new(HashMap::new()),
            recent_workers: std::sync::RwLock::new((
                HashMap::new(),
                std::collections::VecDeque::new(),
            )),
            music_prompts: std::sync::RwLock::new(HashMap::new()),
            queue: std::sync::RwLock::new(Vec::new()),
            held: std::sync::Mutex::new(Vec::new()),
            drain_notify: Notify::new(),
            aliases: std::sync::RwLock::new(HashMap::new()),
            deferred_finishes: std::sync::RwLock::new(HashMap::new()),
            cancelled: std::sync::RwLock::new(std::collections::HashSet::new()),
            inserted_at: std::sync::RwLock::new(HashMap::new()),
        }
    }

    /// Record a new prompt submission.
    /// Uses round-robin fairness: if user X already has N queued prompts,
    /// the new prompt is placed after each other user has had at least N turns.
    /// This ensures no single user can monopolise the queue.
    ///
    /// Note: This tracks the *display* order for queue position UI.
    /// Actual ComfyUI submission order is handled by the prompt queue reactor.
    pub fn insert(&self, prompt_id: &str, username: Option<String>) {
        self.owners
            .write()
            .unwrap()
            .insert(prompt_id.to_string(), username.clone());
        self.inserted_at
            .write()
            .unwrap()
            .insert(prompt_id.to_string(), std::time::Instant::now());

        let mut queue = self.queue.write().unwrap();

        // Count how many prompts this user already has in the queue
        let user_count = queue.iter().filter(|(_, owner)| *owner == username).count();

        if user_count == 0 || queue.is_empty() {
            // First prompt from this user (or empty queue): find earliest fair slot.
            // Place after one prompt from each user who already has prompts queued.
            let mut seen_users = std::collections::HashSet::new();
            let mut insert_pos = queue.len();

            for (i, (_, owner)) in queue.iter().enumerate() {
                let key = owner.clone();
                if seen_users.insert(key) {
                    continue;
                }
                // We've seen a user twice → round 1 ended before this position
                insert_pos = i;
                break;
            }

            queue.insert(insert_pos, (prompt_id.to_string(), username));
        } else {
            // User already has prompts queued. Place after the last occurrence
            // of this user's prompt, then after one prompt from each other user.
            let unique_users: std::collections::HashSet<_> =
                queue.iter().map(|(_, owner)| owner.clone()).collect();
            let num_users = unique_users.len();

            let mut last_own_idx = 0;
            let mut own_seen = 0;
            for (i, (_, owner)) in queue.iter().enumerate() {
                if *owner == username {
                    own_seen += 1;
                    last_own_idx = i;
                    if own_seen == user_count {
                        break;
                    }
                }
            }

            // Skip past one prompt from each other user after our last prompt
            let mut insert_pos = last_own_idx + 1;
            let mut other_seen = std::collections::HashSet::new();
            let mut scan_pos = insert_pos;
            while scan_pos < queue.len() {
                let (_, ref owner) = queue[scan_pos];
                if *owner != username {
                    other_seen.insert(owner.clone());
                    insert_pos = scan_pos + 1;
                    if other_seen.len() >= num_users - 1 {
                        break;
                    }
                } else {
                    break;
                }
                scan_pos += 1;
            }

            queue.insert(insert_pos, (prompt_id.to_string(), username));
        }
    }

    /// Remove a completed/errored prompt from the position queue.
    /// Keeps the ownership mapping so in-flight SSE events can still be filtered.
    /// Returns the worker_id that was handling this prompt (if tracked).
    pub fn finish(&self, prompt_id: &str) -> Option<u32> {
        let ids = self.related_ids(prompt_id);
        let worker_id = {
            let mut worker_map = self.worker_map.write().unwrap();
            let mut found = None;
            for id in &ids {
                if let Some(wid) = worker_map.remove(id) {
                    if found.is_none() {
                        found = Some(wid);
                    }
                }
            }
            found
        };
        if let Some(wid) = worker_id {
            for id in &ids {
                self.record_recent_worker(id, wid);
            }
        }
        self.queue
            .write()
            .unwrap()
            .retain(|(id, _)| id != prompt_id);
        self.inserted_at.write().unwrap().remove(prompt_id);
        self.music_prompts.write().unwrap().remove(prompt_id);
        worker_id
    }

    /// Seconds since this prompt was enqueued, if still tracked.
    pub fn insert_age_secs(&self, prompt_id: &str) -> Option<u64> {
        self.inserted_at
            .read()
            .unwrap()
            .get(prompt_id)
            .map(|t| t.elapsed().as_secs())
    }

    /// Whether a placeholder has been bound to a ComfyUI prompt id.
    pub fn is_placeholder_bound(&self, placeholder_id: &str) -> bool {
        self.aliases
            .read()
            .unwrap()
            .values()
            .any(|p| p == placeholder_id)
    }

    /// Remove a prompt entirely (position + ownership).
    /// Only used for explicit cancellation, not completion.
    pub fn remove(&self, prompt_id: &str) {
        self.cancel_and_remove(prompt_id);
    }

    /// Mark a prompt as canceled and remove its placeholder/aliases from
    /// internal queue tracking. Returns ids that should be deleted from ComfyUI.
    pub fn cancel_and_remove(&self, prompt_id: &str) -> Vec<String> {
        let ids = self.related_ids(prompt_id);
        {
            let mut music = self.music_prompts.write().unwrap();
            for id in &ids {
                music.remove(id);
            }
        }
        {
            let mut cancelled = self.cancelled.write().unwrap();
            for id in &ids {
                cancelled.insert(id.clone());
            }
        }
        {
            let mut owners = self.owners.write().unwrap();
            for id in &ids {
                owners.remove(id);
            }
        }
        {
            let mut worker_map = self.worker_map.write().unwrap();
            for id in &ids {
                worker_map.remove(id);
            }
        }
        self.queue
            .write()
            .unwrap()
            .retain(|(id, _)| !ids.iter().any(|removed| removed == id));
        self.aliases
            .write()
            .unwrap()
            .retain(|real, placeholder| !ids.iter().any(|id| id == real || id == placeholder));
        {
            let mut inserted = self.inserted_at.write().unwrap();
            for id in &ids {
                inserted.remove(id);
            }
        }
        ids
    }

    /// Remove held prompts matching any placeholder/real id and return them
    /// so callers can wake their waiting submission tasks with a cancellation.
    pub fn take_held_related_to(&self, prompt_ids: &[String]) -> Vec<HeldPrompt> {
        if prompt_ids.is_empty() {
            return Vec::new();
        }

        let id_set: HashSet<String> = prompt_ids.iter().cloned().collect();
        // Snapshot the aliases before locking `held` so this never holds two
        // PromptQueue locks at once.
        let aliases = self.aliases.read().unwrap().clone();
        let mut held = self.held.lock().unwrap();
        let mut kept: Vec<HeldPrompt> = Vec::with_capacity(held.len());
        let mut taken: Vec<HeldPrompt> = Vec::new();

        for hp in held.drain(..) {
            let is_match = id_set.contains(&hp.placeholder_id)
                || related_ids_in(&aliases, &hp.placeholder_id)
                    .iter()
                    .any(|id| id_set.contains(id));

            if is_match {
                taken.push(hp);
            } else {
                kept.push(hp);
            }
        }

        *held = kept;
        taken
    }

    /// Return a prompt id plus its placeholder/real-id aliases.
    pub fn related_ids(&self, prompt_id: &str) -> Vec<String> {
        related_ids_in(&self.aliases.read().unwrap(), prompt_id)
    }

    /// Whether a placeholder/real prompt id was explicitly canceled.
    pub fn is_cancelled(&self, prompt_id: &str) -> bool {
        // Resolve the ids first: the aliases guard is dropped before
        // `cancelled` is locked (`cleanup_alias` takes them in the other order).
        let ids = self.related_ids(prompt_id);
        let cancelled = self.cancelled.read().unwrap();
        ids.iter().any(|id| cancelled.contains(id))
    }

    fn record_recent_worker(&self, prompt_id: &str, worker_id: u32) {
        const RECENT_WORKER_CAP: usize = 512;
        let mut recent = self.recent_workers.write().unwrap();
        let existed = recent.0.insert(prompt_id.to_string(), worker_id).is_some();
        if !existed {
            recent.1.push_back(prompt_id.to_string());
        }
        while recent.0.len() > RECENT_WORKER_CAP {
            if let Some(oldest) = recent.1.pop_front() {
                recent.0.remove(&oldest);
            } else {
                break;
            }
        }
    }

    /// Record which worker is handling a prompt.
    pub fn set_worker(&self, prompt_id: &str, worker_id: u32) {
        self.worker_map
            .write()
            .unwrap()
            .insert(prompt_id.to_string(), worker_id);
        self.record_recent_worker(prompt_id, worker_id);
    }

    pub fn mark_music(&self, prompt_id: &str) {
        self.music_prompts
            .write()
            .unwrap()
            .insert(prompt_id.to_string(), "music");
    }

    /// An image-to-3D (Gaussian splat) job, polled by the 3D page.
    pub fn mark_splat(&self, prompt_id: &str) {
        self.music_prompts
            .write()
            .unwrap()
            .insert(prompt_id.to_string(), "3d");
    }

    pub fn is_music(&self, prompt_id: &str) -> bool {
        self.music_prompts.read().unwrap().get(prompt_id) == Some(&"music")
    }

    pub fn is_splat(&self, prompt_id: &str) -> bool {
        self.music_prompts.read().unwrap().get(prompt_id) == Some(&"3d")
    }

    /// The `kind` of a `mooshie:queue_update`: "music", "3d" or "generation".
    pub fn kind(&self, prompt_id: &str) -> &'static str {
        self.music_prompts
            .read()
            .unwrap()
            .get(prompt_id)
            .copied()
            .unwrap_or("generation")
    }

    /// Get the worker handling an active prompt, checking bound placeholder/real aliases.
    pub fn worker_of(&self, prompt_id: &str) -> Option<u32> {
        if let Some(wid) = self.worker_map.read().unwrap().get(prompt_id).copied() {
            return Some(wid);
        }
        let ids = self.related_ids(prompt_id);
        let worker_map = self.worker_map.read().unwrap();
        ids.into_iter().find_map(|id| worker_map.get(&id).copied())
    }

    /// Get the worker that handled a prompt (checks active prompts first, then
    /// the bounded recently-completed cache, across placeholder and real IDs).
    pub fn recent_worker_of(&self, prompt_id: &str) -> Option<u32> {
        if let Some(wid) = self.worker_of(prompt_id) {
            return Some(wid);
        }
        if let Some(wid) = self
            .recent_workers
            .read()
            .unwrap()
            .0
            .get(prompt_id)
            .copied()
        {
            return Some(wid);
        }
        let ids = self.related_ids(prompt_id);
        let recent = self.recent_workers.read().unwrap();
        ids.into_iter().find_map(|id| recent.0.get(&id).copied())
    }

    /// A multi-stage prompt has finished its local GPU stage but remains queued.
    pub fn clear_worker(&self, prompt_id: &str) {
        let ids = self.related_ids(prompt_id);
        let mut worker_map = self.worker_map.write().unwrap();
        for id in &ids {
            worker_map.remove(id);
        }
    }

    /// Snapshot of the worker_map (prompt_id → worker_id) for read-only inspection.
    pub fn worker_map_snapshot(&self) -> HashMap<String, u32> {
        self.worker_map.read().unwrap().clone()
    }

    /// Check if a prompt_id belongs to a specific user.
    /// Returns true if:
    /// - The prompt is untracked (submitted before queue tracking started)
    /// - The prompt belongs to the given user
    /// - The user is None (admin) — admin sees everything
    pub fn is_owned_by(&self, prompt_id: &str, username: &Option<String>) -> bool {
        // Admin sees everything
        if username.is_none() {
            return true;
        }
        let owners = self.owners.read().unwrap();
        match owners.get(prompt_id) {
            None => false, // Unknown prompt — don't leak to other users
            Some(owner) => owner == username,
        }
    }

    /// Get the owner username for a prompt_id, if tracked.
    pub fn owner_of(&self, prompt_id: &str) -> Option<String> {
        let owners = self.owners.read().unwrap();
        owners.get(prompt_id).and_then(|o| o.clone())
    }

    /// Get queue position for a specific user's prompts.
    /// Returns vec of (prompt_id, position) where position is 0-indexed globally.
    pub fn user_positions(&self, username: &Option<String>) -> Vec<(String, usize)> {
        let queue = self.queue.read().unwrap();
        queue
            .iter()
            .enumerate()
            .filter(|(_, (_, owner))| owner == username)
            .map(|(pos, (id, _))| (id.clone(), pos))
            .collect()
    }

    /// Get total queue length.
    pub fn len(&self) -> usize {
        self.queue.read().unwrap().len()
    }

    /// Whether the queue is empty.
    pub fn is_empty(&self) -> bool {
        self.queue.read().unwrap().is_empty()
    }

    /// Count how many prompts from a given user are currently active (submitted to ComfyUI).
    /// These are prompts that are in the queue (tracking) but NOT in the held list.
    pub fn active_count_for_user(&self, username: &Option<String>) -> usize {
        // Each count is taken under its own lock (queue first, then held);
        // the two guards are never held together.
        let queued = self
            .queue
            .read()
            .unwrap()
            .iter()
            .filter(|(_, owner)| owner == username)
            .count();
        let held = self
            .held
            .lock()
            .unwrap()
            .iter()
            .filter(|h| h.username == *username)
            .count();

        // Queued prompts for this user that are NOT held
        // (i.e. they have been submitted to ComfyUI)
        queued.saturating_sub(held)
    }

    /// Take the next held prompt that should be submitted (round-robin fair).
    /// Prefers users who have the fewest active (submitted) prompts.
    pub fn take_next_held(&self) -> Option<HeldPrompt> {
        let mut held = self.held.lock().unwrap();
        if held.is_empty() {
            return None;
        }
        // Just take the first held prompt — the insert order already ensures fairness.
        Some(held.remove(0))
    }

    /// Bind an alias: map ComfyUI's real prompt_id → our placeholder_id.
    /// Also registers ownership for the real_id so SSE filtering works if
    /// an event arrives before alias resolution.
    ///
    /// Returns `true` if a completion/error event arrived before this alias was
    /// bound (race condition). In that case the placeholder has already been
    /// removed from the queue and the caller **must** release the GPU worker.
    pub fn bind_alias(&self, placeholder_id: &str, comfyui_id: &str) -> bool {
        self.aliases
            .write()
            .unwrap()
            .insert(comfyui_id.to_string(), placeholder_id.to_string());
        // Copy ownership so is_owned_by works for the real id too
        let username = self
            .owners
            .read()
            .unwrap()
            .get(placeholder_id)
            .cloned()
            .flatten();
        self.owners
            .write()
            .unwrap()
            .insert(comfyui_id.to_string(), username);
        let existing_worker = self
            .worker_map
            .read()
            .unwrap()
            .get(placeholder_id)
            .copied()
            .or_else(|| self.recent_worker_of(placeholder_id));
        if let Some(wid) = existing_worker {
            self.record_recent_worker(comfyui_id, wid);
        }
        // Check if completion/error arrived before this alias was bound.
        let was_deferred = self
            .deferred_finishes
            .write()
            .unwrap()
            .remove(comfyui_id)
            .is_some();
        if let (false, Some(wid)) = (was_deferred, existing_worker) {
            self.worker_map
                .write()
                .unwrap()
                .insert(comfyui_id.to_string(), wid);
        }
        if was_deferred {
            self.worker_map.write().unwrap().remove(placeholder_id);
            self.queue
                .write()
                .unwrap()
                .retain(|(id, _)| id != placeholder_id);
            self.owners.write().unwrap().remove(placeholder_id);
        }
        was_deferred
    }

    /// Park a ComfyUI real prompt_id whose completion/error arrived before
    /// `bind_alias` was called. The next `bind_alias` call for this id will
    /// immediately finish the corresponding placeholder.
    ///
    /// Only ids this queue has never seen are parked. A known id (inserted
    /// directly, as desktop does, or already bound as an alias) was finished
    /// through its own record, typically by the desktop WebSocket task before
    /// the cleanup reactor saw the same event, and no `bind_alias` will ever
    /// consume it. Entries older than [`DEFERRED_FINISH_TTL`] are pruned here,
    /// and the map never holds more than [`DEFERRED_FINISH_CAP`] ids.
    pub fn park_deferred_finish(&self, comfyui_id: &str) {
        // Each lock is taken and released on its own (see the lock discipline
        // on `PromptQueue`).
        if self.aliases.read().unwrap().contains_key(comfyui_id)
            || self.owners.read().unwrap().contains_key(comfyui_id)
        {
            return;
        }
        let now = std::time::Instant::now();
        let mut parked = self.deferred_finishes.write().unwrap();
        parked.retain(|_, at| now.duration_since(*at) < DEFERRED_FINISH_TTL);
        if parked.len() >= DEFERRED_FINISH_CAP {
            let oldest = parked
                .iter()
                .min_by_key(|(_, at)| **at)
                .map(|(id, _)| id.clone());
            if let Some(oldest) = oldest {
                parked.remove(&oldest);
            }
        }
        parked.insert(comfyui_id.to_string(), now);
    }

    /// Resolve a prompt_id: if it's a ComfyUI real_id with a bound alias,
    /// return the placeholder_id. Otherwise return the original id.
    pub fn resolve_alias(&self, prompt_id: &str) -> String {
        self.aliases
            .read()
            .unwrap()
            .get(prompt_id)
            .cloned()
            .unwrap_or_else(|| prompt_id.to_string())
    }

    /// Clean up alias entries for a finished prompt.
    pub fn cleanup_alias(&self, placeholder_id: &str) {
        // The aliases guard is released before `cancelled` is locked.
        self.aliases
            .write()
            .unwrap()
            .retain(|_, v| v != placeholder_id);
        self.cancelled.write().unwrap().remove(placeholder_id);
    }

    /// Move a held prompt (by placeholder_id) to a new position within the
    /// caller's own held items. Returns `true` if the prompt was found in the
    /// held list and moved; `false` if it has already been submitted to ComfyUI.
    ///
    /// `new_user_position` is 0-indexed among the user's held items
    /// (0 = submit next, `len-1` = submit last).
    pub fn reorder_held_prompt(
        &self,
        prompt_id: &str,
        new_user_position: usize,
        username: &Option<String>,
    ) -> bool {
        // Lock order: `queue` before `held`, the same order every other
        // PromptQueue path uses, so the two cannot deadlock.
        let mut queue = self.queue.write().unwrap();
        let mut held = self.held.lock().unwrap();

        // Locate this prompt in the held list.
        let held_pos = match held.iter().position(|hp| hp.placeholder_id == prompt_id) {
            Some(pos) => pos,
            None => return false,
        };

        // Indices (within held Vec) belonging to this user, in order.
        let user_held: Vec<usize> = held
            .iter()
            .enumerate()
            .filter(|(_, hp)| hp.username == *username)
            .map(|(i, _)| i)
            .collect();

        let current_in_user = match user_held.iter().position(|&i| i == held_pos) {
            Some(pos) => pos,
            None => return false,
        };

        let target_in_user = new_user_position.min(user_held.len().saturating_sub(1));

        // ---- Reorder in held Vec ----
        if current_in_user != target_in_user {
            let hp = held.remove(held_pos);
            // Recalculate user indices after removal.
            let user_held_after: Vec<usize> = held
                .iter()
                .enumerate()
                .filter(|(_, h)| h.username == *username)
                .map(|(i, _)| i)
                .collect();
            let insert_at = if target_in_user == 0 {
                user_held_after.first().copied().unwrap_or(0)
            } else if target_in_user >= user_held_after.len() {
                user_held_after.last().map(|&i| i + 1).unwrap_or(held.len())
            } else {
                user_held_after[target_in_user]
            };
            held.insert(insert_at, hp);
        }

        // ---- Mirror the reorder in the display queue Vec ----
        let queue_pos = match queue.iter().position(|(id, _)| id == prompt_id) {
            Some(pos) => pos,
            None => return true, // held moved; queue is stale but we still succeeded
        };

        let user_queue: Vec<usize> = queue
            .iter()
            .enumerate()
            .filter(|(_, (_, owner))| owner == username)
            .map(|(i, _)| i)
            .collect();

        let current_q_in_user = user_queue.iter().position(|&i| i == queue_pos);
        let target_q_in_user = new_user_position.min(user_queue.len().saturating_sub(1));

        if current_q_in_user != Some(target_q_in_user) {
            let item = queue.remove(queue_pos);
            let user_queue_after: Vec<usize> = queue
                .iter()
                .enumerate()
                .filter(|(_, (_, owner))| owner == username)
                .map(|(i, _)| i)
                .collect();
            let q_insert = if target_q_in_user == 0 {
                user_queue_after.first().copied().unwrap_or(0)
            } else if target_q_in_user >= user_queue_after.len() {
                user_queue_after
                    .last()
                    .map(|&i| i + 1)
                    .unwrap_or(queue.len())
            } else {
                user_queue_after[target_q_in_user]
            };
            queue.insert(q_insert, item);
        }

        true
    }

    /// Re-enqueue a prompt that was already submitted to ComfyUI but must be
    /// resubmitted at a different position (reorder). Cleans up the old
    /// ComfyUI alias and inserts a fresh `HeldPrompt` at `new_user_position`
    /// so the drain reactor picks it up in the right order.
    ///
    /// Callers must delete the old real_id from ComfyUI's queue BEFORE calling
    /// this, since this method removes the alias tracking for it.
    pub fn re_hold_for_reorder(
        &self,
        placeholder_id: &str,
        old_real_id: &str,
        workflow: serde_json::Value,
        new_user_position: usize,
        username: Option<String>,
    ) {
        // Remove old alias and associated tracking for the real id.
        {
            let mut aliases = self.aliases.write().unwrap();
            aliases.remove(old_real_id);
        }
        {
            let mut owners = self.owners.write().unwrap();
            owners.remove(old_real_id);
        }
        {
            let mut worker_map = self.worker_map.write().unwrap();
            worker_map.remove(old_real_id);
        }
        {
            let mut inserted = self.inserted_at.write().unwrap();
            inserted.remove(old_real_id);
        }
        // Make sure the placeholder is not in the cancelled set.
        self.cancelled.write().unwrap().remove(placeholder_id);

        // Build a fresh HeldPrompt. Nobody is awaiting its result slot
        // (the original submission already resolved); the drain reactor will
        // set it after the resubmit.
        let hp = HeldPrompt {
            workflow,
            username: username.clone(),
            placeholder_id: placeholder_id.to_string(),
            target_worker: self.recent_worker_of(placeholder_id),
            submitted: Arc::new(tokio::sync::Notify::new()),
            result: Arc::new(tokio::sync::Mutex::new(None)),
        };

        // Insert at the right position within the user's held items.
        {
            let mut held = self.held.lock().unwrap();
            let user_held: Vec<usize> = held
                .iter()
                .enumerate()
                .filter(|(_, h)| h.username == username)
                .map(|(i, _)| i)
                .collect();
            let insert_at = if new_user_position == 0 {
                user_held.first().copied().unwrap_or(0)
            } else if new_user_position >= user_held.len() {
                user_held.last().map(|&i| i + 1).unwrap_or(held.len())
            } else {
                user_held[new_user_position]
            };
            held.insert(insert_at, hp);
        }

        // Mirror in the display queue Vec.
        {
            let mut queue = self.queue.write().unwrap();
            let queue_pos = queue.iter().position(|(id, _)| id == placeholder_id);
            if let Some(from) = queue_pos {
                let item = queue.remove(from);
                let user_queue_after: Vec<usize> = queue
                    .iter()
                    .enumerate()
                    .filter(|(_, (_, owner))| *owner == username)
                    .map(|(i, _)| i)
                    .collect();
                let insert_at = if new_user_position == 0 {
                    user_queue_after.first().copied().unwrap_or(0)
                } else if new_user_position >= user_queue_after.len() {
                    user_queue_after
                        .last()
                        .map(|&i| i + 1)
                        .unwrap_or(queue.len())
                } else {
                    user_queue_after[new_user_position]
                };
                queue.insert(insert_at, item);
            }
        }
    }

    /// Return the ComfyUI real_id for a given placeholder_id, if one is bound.
    pub fn real_id_for_placeholder(&self, placeholder_id: &str) -> Option<String> {
        let aliases = self.aliases.read().unwrap();
        aliases
            .iter()
            .find(|(_, ph)| ph.as_str() == placeholder_id)
            .map(|(real, _)| real.clone())
    }

    /// Clear all queue tracking state (owners, worker_map, queue).
    /// Does NOT clear held or aliases — those are managed separately.
    pub fn clear_all(&self) {
        self.queue.write().unwrap().clear();
        self.owners.write().unwrap().clear();
        self.worker_map.write().unwrap().clear();
        self.cancelled.write().unwrap().clear();
        self.inserted_at.write().unwrap().clear();
    }
}

pub struct AppState {
    pub config: RwLock<AppConfig>,
    pub comfyui_process: Mutex<Option<Child>>,
    pub ws_handle: Mutex<Option<JoinHandle<()>>>,
    pub client_id: String,
    pub http_client: reqwest::Client,
    /// Shared client that does NOT follow redirects. Used where redirects must
    /// be handled manually for security (e.g. CivitAI image fetches gate the
    /// user's API token on a per-host basis, so the token can never be carried
    /// across a redirect to the CDN). Reuses one client to keep connection
    /// pooling instead of building a fresh client per call.
    pub http_client_no_redirect: reqwest::Client,
    /// Cached CivitAI proxy clients, `(proxy_url, default_client, no_redirect_client)`.
    civitai_proxy_client_cache:
        std::sync::Mutex<Option<(String, reqwest::Client, reqwest::Client)>>,
    /// In-memory upload fallback buffer for NovelAI-only sessions where ComfyUI
    /// is offline (`nai_upload_<id>.png`). Bounded FIFO so memory stays small.
    pub local_uploads: std::sync::Mutex<std::collections::VecDeque<(String, Vec<u8>)>>,
    #[cfg(any(feature = "desktop", feature = "server"))]
    pub interrogator: Arc<RwLock<InterrogatorState>>,
    #[cfg(any(feature = "desktop", feature = "server"))]
    pub semantic: Arc<crate::semantic_search::SemanticService>,
    #[cfg(any(feature = "desktop", feature = "server"))]
    pub python_tagger: Arc<std::sync::Mutex<crate::interrogator_py::PythonTaggerWorker>>,
    #[cfg(any(feature = "desktop", feature = "server"))]
    pub prompt_assistant: Arc<PromptAssistant>,
    /// Interrogated images the prompt assistant can still describe in words.
    #[cfg(any(feature = "desktop", feature = "server"))]
    pub interrogate_frames: crate::prompt_assistant::vision::FrameCache,
    /// Broadcast channel for SSE events in browser mode.
    pub event_tx: broadcast::Sender<BroadcastEvent>,
    /// Timestamp of last heartbeat from browser client.
    pub last_heartbeat: Mutex<std::time::Instant>,
    /// Tauri AppHandle — set after app setup so the web server can show/hide the window.
    #[cfg(feature = "desktop")]
    pub app_handle: Mutex<Option<TauriAppHandle>>,
    /// Set to true when switching from browser mode to app mode.
    /// Prevents the heartbeat watchdog from killing the process.
    pub app_mode_active: std::sync::atomic::AtomicBool,
    /// True once the embedded web server has been started (prevents double-bind).
    pub web_server_running: std::sync::atomic::AtomicBool,
    /// LAN accounts and sessions. One instance for the process, shared by the
    /// web server and the desktop window's LAN settings, so both see the same
    /// accounts. Created on first use (see [`AppState::web_auth`]).
    pub web_auth: std::sync::OnceLock<Arc<crate::auth::AuthState>>,
    /// Effective `trust_localhost` (see [`crate::config::local_trust_enabled`]),
    /// kept outside the config lock so the web server's synchronous trust check
    /// can read it. Updated wherever the settings UI replaces the config.
    pub trust_localhost: std::sync::atomic::AtomicBool,
    /// True once the shared prompt cleanup/watchdog reactors have been spawned
    /// (prevents duplicates when both desktop and browser mode start them).
    pub cleanup_reactors_started: std::sync::atomic::AtomicBool,
    /// Multi-user generation queue — tracks prompt ownership and position.
    pub prompt_queue: PromptQueue,
    pub cover_jobs: crate::commands::music_cover::CoverJobs,
    pub link_imports: crate::commands::music_link::LinkImports,
    pub audio_style_jobs: crate::commands::music_audio_style::AudioStyleJobs,
    pub comfy_music_jobs: crate::cloud::comfy_music::ComfyMusicJobs,
    pub media_tools: crate::media_tools::MediaTools,
    pub reference_lookup: crate::commands::music_reference::ReferenceLookup,
    pub music_review_lock: Mutex<()>,
    /// Multi-GPU worker manager — distributes prompts across N GPU backends.
    pub gpu_manager: GpuManager,
    pub comfyui_lifecycle: Mutex<()>,
    /// Incremented on every ComfyUI spawn or intentional stop so in-flight
    /// readiness-wait tasks exit quietly instead of reporting a crash when the
    /// process is intentionally stopped (e.g. by an update or rollback).
    pub comfyui_generation: std::sync::atomic::AtomicU64,
    /// Tracks output temp filenames by placeholder prompt_id for recovery.
    /// Populated by the WebSocket bridge when `comfyui:output_image` fires;
    /// consumed (and cleared) by `recover_prompt_outputs`.
    pub output_image_cache: std::sync::RwLock<HashMap<String, Vec<String>>>,
    /// Tracks the last live-preview temp_filename per placeholder prompt_id.
    /// Updated by the WebSocket bridge on every `comfyui:preview` event.
    /// Sent to clients that reconnect mid-generation via the SSE initial burst.
    pub last_preview_by_prompt: std::sync::RwLock<HashMap<String, String>>,
    /// Which prompt/account produced each ComfyUI output file, so the browser
    /// output proxy can refuse other accounts' files.
    pub output_owners: crate::output_owners::OutputOwners,
    /// Model request queue for non-mod users.
    pub model_requests: ModelRequestState,
    /// Notification system for global and per-user notifications.
    pub notifications: NotificationState,
    /// Filenames whose in-progress model download has been asked to cancel.
    /// `download_model_file` (and the browser-mode download loop) check this each
    /// chunk and abort cleanly, deleting the partial file (#399).
    pub download_cancels: std::sync::Mutex<std::collections::HashSet<String>>,
    /// Set to true to abort an in-progress `civitai_bulk_scan` between models.
    pub civitai_scan_cancel: std::sync::atomic::AtomicBool,
    /// Latest step progress snapshot for status consumers (extension bridge).
    pub current_progress: std::sync::Mutex<Option<CurrentProgress>>,
}

fn is_private_or_local_host(host: &str) -> bool {
    let normalized = host.trim().to_ascii_lowercase();
    if normalized.is_empty() {
        return true;
    }
    if normalized == "localhost" || normalized.ends_with(".local") {
        return true;
    }
    if let Ok(ip) = normalized.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_private() || v4.is_loopback() || v4.is_link_local() || v4.is_broadcast()
            }
            std::net::IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified(),
        };
    }
    false
}

#[cfg(any(feature = "desktop", feature = "server"))]
fn reconcile_prompt_assistant_config_fields(
    config: &mut AppConfig,
    resolved: Option<String>,
) -> bool {
    let Some(id) = resolved else {
        return false;
    };
    if config.prompt_assistant_model_id.as_deref() == Some(id.as_str())
        && config.prompt_assistant_setup_done
    {
        return false;
    }
    config.prompt_assistant_model_id = Some(id);
    config.prompt_assistant_setup_done = true;
    true
}

impl AppState {
    pub fn new(mut config: AppConfig) -> Self {
        let (event_tx, _) = broadcast::channel(1024);
        let http_client = reqwest::Client::new();
        let http_client_no_redirect = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let gpu_manager = GpuManager::new(&config, http_client.clone());
        let trust_localhost = crate::config::local_trust_enabled(config.trust_localhost);
        #[cfg(any(feature = "desktop", feature = "server"))]
        let prompt_assistant = {
            let pa = Arc::new(PromptAssistant::new());
            let resolved = pa.resolve_assistant_model(config.prompt_assistant_model_id.as_deref());
            if reconcile_prompt_assistant_config_fields(&mut config, resolved) {
                #[cfg(not(test))]
                if config.setup_complete {
                    if let Err(e) = crate::config::save_config(&config) {
                        log::warn!(
                            "Failed to persist reconciled prompt assistant config: {}",
                            e
                        );
                    }
                }
            }
            pa
        };
        Self {
            config: RwLock::new(config),
            comfyui_process: Mutex::new(None),
            ws_handle: Mutex::new(None),
            client_id: uuid::Uuid::new_v4().to_string(),
            http_client,
            http_client_no_redirect,
            #[cfg(any(feature = "desktop", feature = "server"))]
            interrogator: Arc::new(RwLock::new(InterrogatorState::new())),
            #[cfg(any(feature = "desktop", feature = "server"))]
            semantic: Arc::new(crate::semantic_search::SemanticService::default()),
            #[cfg(any(feature = "desktop", feature = "server"))]
            python_tagger: Arc::new(std::sync::Mutex::new(
                crate::interrogator_py::PythonTaggerWorker::default(),
            )),
            #[cfg(any(feature = "desktop", feature = "server"))]
            prompt_assistant,
            #[cfg(any(feature = "desktop", feature = "server"))]
            interrogate_frames: Default::default(),
            event_tx,
            last_heartbeat: Mutex::new(std::time::Instant::now()),
            #[cfg(feature = "desktop")]
            app_handle: Mutex::new(None),
            app_mode_active: std::sync::atomic::AtomicBool::new(false),
            web_server_running: std::sync::atomic::AtomicBool::new(false),
            web_auth: std::sync::OnceLock::new(),
            trust_localhost: std::sync::atomic::AtomicBool::new(trust_localhost),
            cleanup_reactors_started: std::sync::atomic::AtomicBool::new(false),
            prompt_queue: PromptQueue::new(),
            cover_jobs: crate::commands::music_cover::CoverJobs::default(),
            link_imports: crate::commands::music_link::LinkImports::default(),
            audio_style_jobs: crate::commands::music_audio_style::AudioStyleJobs::default(),
            comfy_music_jobs: crate::cloud::comfy_music::ComfyMusicJobs::default(),
            media_tools: crate::media_tools::MediaTools::default(),
            reference_lookup: crate::commands::music_reference::ReferenceLookup::default(),
            music_review_lock: Mutex::new(()),
            gpu_manager,
            comfyui_lifecycle: Mutex::new(()),
            comfyui_generation: std::sync::atomic::AtomicU64::new(0),
            output_image_cache: std::sync::RwLock::new(HashMap::new()),
            last_preview_by_prompt: std::sync::RwLock::new(HashMap::new()),
            output_owners: crate::output_owners::OutputOwners::new(),
            model_requests: ModelRequestState::new(),
            notifications: NotificationState::new(),
            download_cancels: std::sync::Mutex::new(std::collections::HashSet::new()),
            civitai_scan_cancel: std::sync::atomic::AtomicBool::new(false),
            civitai_proxy_client_cache: std::sync::Mutex::new(None),
            local_uploads: std::sync::Mutex::new(std::collections::VecDeque::new()),
            current_progress: std::sync::Mutex::new(None),
        }
    }

    /// Prefix used for in-memory uploads when ComfyUI is offline in NovelAI mode.
    pub const LOCAL_UPLOAD_PREFIX: &str = "nai_upload_";

    /// Maximum number of local fallback uploads retained in memory.
    const LOCAL_UPLOAD_CAP: usize = 32;

    /// Store raw uploaded image bytes in memory for NovelAI generation paths when
    /// ComfyUI is unavailable, returning a synthetic `UploadResponse` handle.
    pub fn store_local_upload(&self, bytes: Vec<u8>) -> crate::comfyui::types::UploadResponse {
        let name = format!(
            "{}{}.png",
            Self::LOCAL_UPLOAD_PREFIX,
            uuid::Uuid::new_v4().simple()
        );
        let mut uploads = self.local_uploads.lock().unwrap_or_else(|e| e.into_inner());
        while uploads.len() >= Self::LOCAL_UPLOAD_CAP {
            uploads.pop_front();
        }
        uploads.push_back((name.clone(), bytes));
        crate::comfyui::types::UploadResponse {
            name,
            subfolder: String::new(),
            r#type: "input".to_string(),
        }
    }

    /// Retrieve previously stored local upload bytes by synthetic filename.
    pub fn get_local_upload(&self, filename: &str) -> Option<Vec<u8>> {
        let uploads = self.local_uploads.lock().unwrap_or_else(|e| e.into_inner());
        uploads
            .iter()
            .rev()
            .find(|(name, _)| name == filename)
            .map(|(_, bytes)| bytes.clone())
    }

    /// Return a `reqwest::Client` configured with `AppConfig::civitai_proxy`
    /// when set, otherwise the shared default client. Never logs proxy
    /// credentials.
    pub async fn civitai_http_client(&self) -> Result<reqwest::Client, crate::error::AppError> {
        self.civitai_clients().await.map(|(client, _)| client)
    }

    /// No-redirect twin of [`Self::civitai_http_client`].
    pub async fn civitai_http_client_no_redirect(
        &self,
    ) -> Result<reqwest::Client, crate::error::AppError> {
        self.civitai_clients()
            .await
            .map(|(_, no_redirect)| no_redirect)
    }

    /// Return the CivitAI proxy client when `url` targets CivitAI, otherwise
    /// the shared direct client.
    pub async fn http_client_for_url(
        &self,
        url: &str,
    ) -> Result<reqwest::Client, crate::error::AppError> {
        if crate::comfyui::client::is_civitai_url(url) {
            self.civitai_http_client().await
        } else {
            Ok(self.http_client.clone())
        }
    }

    async fn civitai_clients(
        &self,
    ) -> Result<(reqwest::Client, reqwest::Client), crate::error::AppError> {
        let proxy = {
            let cfg = self.config.read().await;
            cfg.civitai_proxy
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        let Some(proxy_url) = proxy else {
            return Ok((
                self.http_client.clone(),
                self.http_client_no_redirect.clone(),
            ));
        };
        crate::config::validate_civitai_proxy(Some(&proxy_url))
            .map_err(crate::error::AppError::Other)?;
        let mut cache = self.civitai_proxy_client_cache.lock().unwrap();
        if let Some((cached_url, client, no_redirect)) = cache.as_ref() {
            if cached_url == &proxy_url {
                return Ok((client.clone(), no_redirect.clone()));
            }
        }
        let proxy_cfg = reqwest::Proxy::all(&proxy_url).map_err(|_| {
            crate::error::AppError::Other("Invalid CivitAI proxy configuration".into())
        })?;
        let no_redirect_proxy = reqwest::Proxy::all(&proxy_url).map_err(|_| {
            crate::error::AppError::Other("Invalid CivitAI proxy configuration".into())
        })?;
        let client = reqwest::Client::builder()
            .proxy(proxy_cfg)
            .build()
            .map_err(|_| {
                crate::error::AppError::Other("Failed to initialize CivitAI proxy client".into())
            })?;
        let no_redirect = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .proxy(no_redirect_proxy)
            .build()
            .map_err(|_| {
                crate::error::AppError::Other("Failed to initialize CivitAI proxy client".into())
            })?;
        *cache = Some((proxy_url, client.clone(), no_redirect.clone()));
        Ok((client, no_redirect))
    }

    pub async fn base_url(&self) -> String {
        let config = self.config.read().await;
        config.server_url.clone()
    }

    /// Resolve the ComfyUI base URL for an optional target worker.
    /// When `worker_id` is `Some`, fails strictly if the worker does not exist
    /// or is disabled instead of falling back to another GPU.
    pub async fn base_url_for_worker(
        &self,
        worker_id: Option<u32>,
    ) -> Result<String, crate::error::AppError> {
        use crate::comfyui::gpu_manager::WorkerStatus;
        if let Some(wid) = worker_id {
            let worker = self.gpu_manager.worker(wid).ok_or_else(|| {
                crate::error::AppError::Other(format!("GPU worker {wid} not found"))
            })?;
            if *worker.status.read().await == WorkerStatus::Disabled {
                return Err(crate::error::AppError::Other(format!(
                    "GPU worker {wid} ({}) is disabled.",
                    worker.label()
                )));
            }
            return Ok(worker.base_url());
        }
        if let Some(worker) = self.gpu_manager.first_ready_worker().await {
            return Ok(worker.base_url());
        }
        if let Some(worker) = self
            .gpu_manager
            .workers_snapshot()
            .into_iter()
            .find(|w| !w.is_on_demand())
        {
            if *worker.status.read().await != WorkerStatus::Disabled {
                return Ok(worker.base_url());
            }
        }
        Ok(self.base_url().await)
    }

    /// Resolve the optional Bearer auth token for the worker matching `worker_id`
    /// (or the default non-on-demand worker when `worker_id` is `None`).
    pub async fn auth_token_for_worker(&self, worker_id: Option<u32>) -> Option<String> {
        use crate::comfyui::gpu_manager::WorkerStatus;
        if let Some(wid) = worker_id {
            return self.gpu_manager.worker(wid).and_then(|w| w.auth_token());
        }
        if let Some(worker) = self
            .gpu_manager
            .workers_snapshot()
            .into_iter()
            .find(|w| !w.is_on_demand())
        {
            if *worker.status.read().await != WorkerStatus::Disabled {
                return worker.auth_token();
            }
        }
        None
    }

    /// Resolve `(base_url, auth_token)` together for a target worker.
    pub async fn endpoint_for_worker(
        &self,
        worker_id: Option<u32>,
    ) -> Result<(String, Option<String>), crate::error::AppError> {
        let base_url = self.base_url_for_worker(worker_id).await?;
        let auth_token = self.auth_token_for_worker(worker_id).await;
        Ok((base_url, auth_token))
    }

    /// Request cancellation of an in-progress model download by filename (#399).
    pub fn request_download_cancel(&self, filename: &str) {
        if let Ok(mut set) = self.download_cancels.lock() {
            set.insert(filename.to_string());
        }
    }

    /// Whether a cancel has been requested for `filename`. Does not clear the flag.
    pub fn is_download_cancelled(&self, filename: &str) -> bool {
        self.download_cancels
            .lock()
            .map(|set| set.contains(filename))
            .unwrap_or(false)
    }

    /// Clear any pending cancel flag for `filename` (called when a download
    /// starts and when it finishes/aborts) so a later retry is not killed instantly.
    pub fn clear_download_cancel(&self, filename: &str) {
        if let Ok(mut set) = self.download_cancels.lock() {
            set.remove(filename);
        }
    }

    /// Free the prompt-assistant LLM's GPU memory before an image generation.
    ///
    /// The llama-server keeps its model fully resident in VRAM (≈5 GB for the
    /// 4B Q8) until its idle watchdog fires, so a compose/enhance immediately
    /// followed by a generation leaves ComfyUI competing for what's left and
    /// spilling into shared system memory. Unloading here is cheap (the child
    /// is killed in well under a second) and the next compose/enhance simply
    /// respawns it via `ensure_running`.
    #[cfg(any(feature = "desktop", feature = "server"))]
    pub async fn free_llm_vram_for_generation(&self) {
        if self.prompt_assistant.server.is_running() {
            log::info!("[generate] unloading llama-server to free VRAM before generation");
            self.prompt_assistant.server.unload().await;
        }
    }

    /// Free idle ComfyUI workers' VRAM before loading the prompt-assistant LLM.
    ///
    /// The mirror image of `free_llm_vram_for_generation`. On a shared GPU
    /// deployment a compose/enhance that lands right after a generation finds
    /// ComfyUI's diffusion model still resident in VRAM, so the free-VRAM check
    /// in `PromptAssistant::ensure_running` drops the LLM onto CPU. A 7B model on
    /// CPU is slow enough to trip Cloudflare's 100s proxy timeout (a 524 on the
    /// hosted instance). Unloading the models from workers that are not currently
    /// executing reclaims the VRAM so the LLM loads on the GPU instead. Workers
    /// that are reserved or running are skipped so an in-flight generation for
    /// another user is never disrupted; ComfyUI transparently reloads its model
    /// on the next generation.
    #[cfg(any(feature = "desktop", feature = "server"))]
    pub async fn free_comfyui_vram_for_llm(&self) {
        use crate::comfyui::gpu_manager::{detect_free_vram_mb, WorkerStatus};

        let before = tokio::task::spawn_blocking(detect_free_vram_mb)
            .await
            .ok()
            .flatten();

        let mut freed_any = false;
        for worker in self.gpu_manager.workers_snapshot() {
            if worker.is_remote() || worker.is_on_demand() {
                continue;
            }
            if worker.reserved.load(std::sync::atomic::Ordering::SeqCst) {
                continue;
            }
            if *worker.status.read().await == WorkerStatus::Running {
                continue;
            }
            log::info!(
                "[prompt-assistant] freeing ComfyUI VRAM on worker {} before LLM load",
                worker.id
            );
            let _ = worker
                .apply_auth(
                    self.http_client
                        .post(format!("{}/free", worker.base_url()))
                        .json(&serde_json::json!({
                            "unload_models": true,
                            "free_memory": true,
                        })),
                )
                .send()
                .await;
            freed_any = true;
        }

        if !freed_any {
            return;
        }

        // ComfyUI's /free only *flags* the unload; the worker thread reclaims the
        // VRAM a moment later. Wait until nvidia-smi reports the memory actually
        // came back (or give up after a short cap) so the subsequent free-VRAM
        // check in `ensure_running` sees the freed GPU and offloads to it instead
        // of falling back to CPU. Only meaningful on NVIDIA, where free VRAM is
        // observable; elsewhere `before` is None and we just settle briefly.
        let Some(before_mb) = before else {
            tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
            return;
        };
        for _ in 0..10 {
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            let now = tokio::task::spawn_blocking(detect_free_vram_mb)
                .await
                .ok()
                .flatten();
            if let Some(now_mb) = now {
                if now_mb >= before_mb.saturating_add(1024) {
                    log::info!(
                        "[prompt-assistant] ComfyUI VRAM reclaimed: {before_mb} -> {now_mb} MB free"
                    );
                    return;
                }
            }
        }
        log::warn!(
            "[prompt-assistant] ComfyUI VRAM not visibly reclaimed within timeout; \
             LLM may load on CPU"
        );
    }

    /// Hand an image the owner just saved to Eagle in the background. Only
    /// files in the owner's own gallery folder are sent, so a LAN user's saves
    /// (kept under `users/`) never land in the owner's Eagle library.
    fn send_saved_image_to_eagle(&self, payload: &serde_json::Value, folder_id: Option<String>) {
        let Some(name) = payload.get("filename").and_then(|v| v.as_str()) else {
            return;
        };
        if name.contains(['/', '\\']) || name.contains("..") {
            return;
        }
        let Some(path) = crate::config::gallery_dir().map(|dir| dir.join(name)) else {
            return;
        };
        if !path.is_file() {
            return;
        }
        let metadata = payload.get("metadata").cloned();
        let client = self.http_client.clone();
        tokio::spawn(async move {
            if let Err(e) =
                crate::eagle::add_from_path(&client, &path, metadata.as_ref(), folder_id.as_deref())
                    .await
            {
                log::warn!("Eagle export failed for {}: {}", path.display(), e);
            }
        });
    }

    pub async fn dispatch_webhook_event(
        &self,
        event: &str,
        mut payload: serde_json::Value,
    ) -> Result<(), String> {
        let cfg = self.config.read().await.clone();
        if event == "image_saved" && cfg.eagle_enabled && cfg.eagle_auto_send {
            self.send_saved_image_to_eagle(&payload, cfg.eagle_folder_id.clone());
        }
        let url = cfg.webhook_url.unwrap_or_default();
        if url.trim().is_empty() {
            return Ok(());
        }
        if !cfg.webhook_events.iter().any(|evt| evt == event) {
            return Ok(());
        }
        let parsed =
            reqwest::Url::parse(&url).map_err(|e| format!("Invalid webhook URL: {}", e))?;
        let host = parsed.host_str().unwrap_or_default();
        if !cfg.webhook_allow_private_targets && is_private_or_local_host(host) {
            return Err("Webhook target denied: private/localhost host".to_string());
        }

        if !cfg.webhook_include_sensitive {
            if let Some(obj) = payload.as_object_mut() {
                obj.remove("metadata");
                obj.remove("positive_prompt");
                obj.remove("negative_prompt");
            }
        }

        payload["event"] = serde_json::Value::String(event.to_string());
        payload["sent_at"] = serde_json::Value::String(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs().to_string())
                .unwrap_or_else(|_| "0".to_string()),
        );

        let client = self.http_client.clone();
        let url_string = parsed.to_string();
        tokio::spawn(async move {
            let mut wait_ms = 500_u64;
            for attempt in 1..=3 {
                let req = client
                    .post(&url_string)
                    .timeout(std::time::Duration::from_secs(8))
                    .json(&payload)
                    .send()
                    .await;
                match req {
                    Ok(resp) if resp.status().is_success() => return,
                    Ok(resp) => {
                        log::warn!(
                            "Webhook delivery failed (attempt {}): HTTP {}",
                            attempt,
                            resp.status()
                        );
                    }
                    Err(err) => {
                        log::warn!("Webhook delivery error (attempt {}): {}", attempt, err);
                    }
                }
                if attempt < 3 {
                    tokio::time::sleep(std::time::Duration::from_millis(wait_ms)).await;
                    wait_ms = wait_ms.saturating_mul(2);
                }
            }
        });

        Ok(())
    }

    /// Cancel a generation in a worker-aware fashion.
    ///
    /// If `prompt_id` is `Some(id)`:
    /// - Cancels the held prompt (if it never reached ComfyUI), OR
    /// - Looks up which worker owns the prompt, interrupts that worker,
    ///   and deletes the prompt from that worker's pending queue.
    /// - Falls back to all-worker fanout if the prompt isn't tracked yet.
    ///
    /// If `prompt_id` is `None`, every running worker is interrupted.
    /// In all cases, /free is issued on each affected worker to flush VRAM —
    /// rapid interrupts on Blackwell GPUs with cudaMallocAsync can leave
    /// VRAM in a corrupted state, producing all-black images on the next gen.
    pub async fn interrupt_prompt(
        &self,
        prompt_id: Option<&str>,
    ) -> Result<(), crate::error::AppError> {
        // 1. If a specific prompt is being cancelled and it's still held
        //    locally (never submitted to ComfyUI), cancel it there and stop.
        if let Some(pid) = prompt_id {
            let held_prompt = {
                let mut held = self.prompt_queue.held.lock().unwrap();
                held.iter()
                    .position(|hp| hp.placeholder_id == pid)
                    .map(|idx| held.remove(idx))
            };
            if let Some(hp) = held_prompt {
                {
                    let mut result = hp.result.lock().await;
                    *result = Some(Err("generation.error_cancelled".to_string()));
                }
                hp.submitted.notify_one();
                self.prompt_queue.remove(pid);
                self.prompt_queue.drain_notify.notify_one();
                self.broadcast_queue_positions();
                return Ok(());
            }
            if pid.starts_with("comfy-h3-")
                || pid.starts_with("comfy-img-")
                || pid.starts_with("comfy-music-")
            {
                self.prompt_queue.cancel_and_remove(pid);
                self.broadcast_queue_positions();
                return Ok(());
            }
        }

        // 2. Decide which workers to hit.
        //    - Specific prompt with a known worker -> just that one.
        //    - Otherwise -> running workers (or non-on-demand idle workers). Never
        //      probe/wake sleeping on-demand workers when no job targets them.
        use crate::comfyui::gpu_manager::WorkerStatus;
        let target_worker_ids: Vec<u32> =
            match prompt_id.and_then(|id| self.prompt_queue.recent_worker_of(id)) {
                Some(wid) => vec![wid],
                None => {
                    let workers = self.gpu_manager.workers_snapshot();
                    let mut running_ids = Vec::new();
                    for w in &workers {
                        if *w.status.read().await == WorkerStatus::Running {
                            running_ids.push(w.id);
                        }
                    }
                    if running_ids.is_empty() {
                        workers
                            .into_iter()
                            .filter(|w| !w.is_on_demand())
                            .map(|w| w.id)
                            .collect()
                    } else {
                        running_ids
                    }
                }
            };

        let mut was_running_before_interrupt = std::collections::HashSet::new();
        for wid in &target_worker_ids {
            if let Some(w) = self.gpu_manager.worker(*wid) {
                if *w.status.read().await == WorkerStatus::Running {
                    was_running_before_interrupt.insert(*wid);
                }
            }
        }

        for wid in &target_worker_ids {
            if let Some(worker) = self.gpu_manager.worker(*wid) {
                if worker.is_on_demand()
                    && !was_running_before_interrupt.contains(wid)
                    && prompt_id.is_none()
                {
                    continue;
                }
            }
            let _ = self.gpu_manager.interrupt(Some(*wid)).await;
        }

        // 3. Delete the specific prompt (and any aliases) from each targeted
        //    worker's pending queue so it doesn't resume on requeue.
        if let Some(pid) = prompt_id {
            let ids_to_delete = self.prompt_queue.cancel_and_remove(pid);

            for wid in &target_worker_ids {
                if let Some(worker) = self.gpu_manager.worker(*wid) {
                    if worker.is_on_demand() && !was_running_before_interrupt.contains(wid) {
                        continue;
                    }
                    let _ = worker
                        .apply_auth(
                            self.http_client
                                .post(format!("{}/queue", worker.base_url()))
                                .json(&serde_json::json!({ "delete": ids_to_delete })),
                        )
                        .send()
                        .await;
                }
            }
            self.broadcast_queue_positions();
        }

        // 4. Flush VRAM on every targeted worker (skip sleeping on-demand workers).
        for wid in &target_worker_ids {
            if let Some(worker) = self.gpu_manager.worker(*wid) {
                if worker.is_on_demand() && !was_running_before_interrupt.contains(wid) {
                    continue;
                }
                let _ = worker
                    .apply_auth(
                        self.http_client
                            .post(format!("{}/free", worker.base_url()))
                            .json(&serde_json::json!({
                                "unload_models": true,
                                "free_memory": true,
                            })),
                    )
                    .send()
                    .await;
            }
        }

        if prompt_id.is_some() {
            for wid in &target_worker_ids {
                self.gpu_manager.mark_worker_error_then_idle(*wid).await;
            }
            self.prompt_queue.drain_notify.notify_one();
        }

        Ok(())
    }

    /// Cancel every prompt owned by `username` — held, queued and currently
    /// running. This mirrors `clear_all_queues` but scoped to a single user so
    /// clicking "Cancel" wipes out *their* in-flight and pending prompts
    /// instead of just sending a global /interrupt that leaves stale entries
    /// in the ComfyUI worker queues (the source of "ghost cancel" runs where
    /// an old gen keeps producing while a new one starts).
    ///
    /// `username == None` matches admin-owned prompts (single-user desktop
    /// mode, where every prompt has `owner = None`, results in all prompts
    /// being cancelled — the desired desktop behavior).
    pub async fn interrupt_user_prompts(
        &self,
        username: Option<&str>,
    ) -> Result<(), crate::error::AppError> {
        let owner_filter: Option<String> = username.map(|s| s.to_string());

        // 1. Drain this user's held (not-yet-submitted) prompts so their
        //    background submission tasks exit cleanly.
        let owned_held: Vec<HeldPrompt> = {
            let mut held = self.prompt_queue.held.lock().unwrap();
            let mut kept: Vec<HeldPrompt> = Vec::with_capacity(held.len());
            let mut taken: Vec<HeldPrompt> = Vec::new();
            for hp in held.drain(..) {
                if hp.username == owner_filter {
                    taken.push(hp);
                } else {
                    kept.push(hp);
                }
            }
            *held = kept;
            taken
        };
        for hp in owned_held {
            {
                let mut result = hp.result.lock().await;
                *result = Some(Err("generation.error_cancelled".to_string()));
            }
            hp.submitted.notify_one();
            self.prompt_queue.remove(&hp.placeholder_id);
        }

        // 2. Collect this user's queued prompt_ids (both running and pending).
        let owned_ids: Vec<String> = {
            let queue = self.prompt_queue.queue.read().unwrap();
            queue
                .iter()
                .filter(|(_, owner)| owner == &owner_filter)
                .map(|(id, _)| id.clone())
                .collect()
        };

        // 3. Resolve which workers are currently running owned prompts, and
        //    drop the prompts (plus aliases) from internal tracking.
        use crate::comfyui::gpu_manager::WorkerStatus;
        let mut workers_to_interrupt: std::collections::HashSet<u32> =
            std::collections::HashSet::new();
        let mut ids_to_delete: Vec<String> = Vec::new();
        for pid in &owned_ids {
            if let Some(wid) = self.prompt_queue.recent_worker_of(pid) {
                workers_to_interrupt.insert(wid);
            }
            for related in self.prompt_queue.cancel_and_remove(pid) {
                if !ids_to_delete.contains(&related) {
                    ids_to_delete.push(related);
                }
            }
        }

        // 4. Interrupt every worker that was executing one of this user's
        //    prompts. Other users' workers are left alone.
        for wid in &workers_to_interrupt {
            let _ = self.gpu_manager.interrupt(Some(*wid)).await;
        }

        // 5. Delete the owned ids (placeholder + real) from eligible workers'
        //    pending queues. Never send POST /queue to sleeping on-demand
        //    workers that weren't running this user's prompt.
        if !ids_to_delete.is_empty() {
            for worker in self.gpu_manager.workers_snapshot() {
                let is_targeted_running = workers_to_interrupt.contains(&worker.id)
                    || *worker.status.read().await == WorkerStatus::Running;
                if worker.is_on_demand() && !is_targeted_running {
                    continue;
                }
                let _ = worker
                    .apply_auth(
                        self.http_client
                            .post(format!("{}/queue", worker.base_url()))
                            .json(&serde_json::json!({ "delete": ids_to_delete })),
                    )
                    .send()
                    .await;
            }
        }

        // 6. Flush VRAM on each interrupted worker (avoids the black-image
        //    bug on Blackwell GPUs after a rapid interrupt).
        for wid in &workers_to_interrupt {
            if let Some(worker) = self.gpu_manager.worker(*wid) {
                let _ = worker
                    .apply_auth(
                        self.http_client
                            .post(format!("{}/free", worker.base_url()))
                            .json(&serde_json::json!({
                                "unload_models": true,
                                "free_memory": true,
                            })),
                    )
                    .send()
                    .await;
            }
        }

        // 7. Mark interrupted workers idle so the next prompt can dispatch
        //    immediately instead of waiting behind the cancelled one.
        for wid in &workers_to_interrupt {
            self.gpu_manager.mark_worker_error_then_idle(*wid).await;
        }

        self.prompt_queue.drain_notify.notify_one();
        self.broadcast_queue_positions();
        Ok(())
    }

    /// Bind a placeholder to ComfyUI's prompt id ([`PromptQueue::bind_alias`],
    /// whose return value this passes on) and hand the prompt's owner any
    /// output files recorded for that id before the bind. A cached prompt can
    /// finish before `/prompt` returns, so its outputs may be recorded while
    /// the owner is still unknown; without this they would be admin-only once
    /// the prompt queue forgets the id (after a restart, for instance).
    pub fn bind_prompt_alias(&self, placeholder_id: &str, comfyui_id: &str) -> bool {
        let was_deferred = self.prompt_queue.bind_alias(placeholder_id, comfyui_id);
        if let Some(owner) = self.prompt_queue.owner_of(comfyui_id) {
            self.output_owners.assign_owner(comfyui_id, &owner);
        }
        was_deferred
    }

    /// Track step progress / completion from emitted generation events.
    pub fn record_progress_event(&self, event: &str, payload: &serde_json::Value) {
        match event {
            "comfyui:progress" => {
                let step = payload.get("value").and_then(|v| v.as_u64()).unwrap_or(0);
                let max_steps = payload.get("max").and_then(|v| v.as_u64()).unwrap_or(0);
                let raw_pid = payload
                    .get("prompt_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let prompt_id = if raw_pid.is_empty() {
                    String::new()
                } else {
                    self.prompt_queue.resolve_alias(raw_pid)
                };
                let percent = if max_steps > 0 {
                    ((step as f64 / max_steps as f64) * 100.0).clamp(0.0, 100.0)
                } else {
                    0.0
                };
                if let Ok(mut guard) = self.current_progress.lock() {
                    *guard = Some(CurrentProgress {
                        prompt_id,
                        step,
                        max_steps,
                        percent,
                    });
                }
            }
            "comfyui:executing" if payload.get("node").is_some_and(|n| n.is_null()) => {
                let raw_pid = payload.get("prompt_id").and_then(|v| v.as_str());
                if let Ok(mut guard) = self.current_progress.lock() {
                    let clear = match (guard.as_ref(), raw_pid) {
                        (Some(cur), Some(pid)) => {
                            let resolved = self.prompt_queue.resolve_alias(pid);
                            cur.prompt_id.is_empty()
                                || cur.prompt_id == resolved
                                || cur.prompt_id == pid
                        }
                        (_, None) => true,
                        _ => false,
                    };
                    if clear {
                        *guard = None;
                    }
                }
            }
            "comfyui:execution_error" => {
                if let Ok(mut guard) = self.current_progress.lock() {
                    *guard = None;
                }
            }
            "mooshie:queue_update" if payload.get("total").and_then(|v| v.as_u64()) == Some(0) => {
                if let Ok(mut guard) = self.current_progress.lock() {
                    *guard = None;
                }
            }
            _ => {}
        }
    }

    /// Broadcast an event to SSE clients.
    pub fn broadcast(&self, event: &str, payload: serde_json::Value) {
        self.record_progress_event(event, &payload);
        let _ = self.event_tx.send(BroadcastEvent {
            event: event.to_string(),
            payload,
        });
    }

    /// The process-wide LAN account store, loaded from disk on first use.
    pub fn web_auth(&self) -> Arc<crate::auth::AuthState> {
        self.web_auth
            .get_or_init(|| Arc::new(crate::auth::AuthState::new()))
            .clone()
    }

    /// Broadcast queue position updates to all SSE clients.
    pub fn broadcast_queue_positions(&self) {
        let queue = self.prompt_queue.queue.read().unwrap();
        let total = queue.len();
        if total == 0 {
            self.broadcast(
                "mooshie:queue_update",
                serde_json::json!({ "total": 0_u32 }),
            );
            return;
        }
        for (pos, (prompt_id, _owner)) in queue.iter().enumerate() {
            self.broadcast(
                "mooshie:queue_update",
                serde_json::json!({
                    "prompt_id": prompt_id,
                    "position": pos,
                    "total": total,
                    "kind": self.prompt_queue.kind(prompt_id),
                }),
            );
        }
    }
}

#[cfg(test)]
mod prompt_queue_lock_tests {
    use super::{related_ids_in, HeldPrompt, PromptQueue};
    use std::collections::HashMap;
    use std::sync::Arc;

    fn held(placeholder: &str, user: Option<&str>) -> HeldPrompt {
        HeldPrompt {
            workflow: serde_json::Value::Null,
            username: user.map(str::to_string),
            placeholder_id: placeholder.to_string(),
            target_worker: None,
            submitted: Arc::new(tokio::sync::Notify::new()),
            result: Arc::new(tokio::sync::Mutex::new(None)),
        }
    }

    #[test]
    fn related_ids_resolve_both_directions() {
        let mut aliases = HashMap::new();
        aliases.insert("real-1".to_string(), "gen-1".to_string());
        aliases.insert("real-2".to_string(), "gen-1".to_string());
        let mut from_real = related_ids_in(&aliases, "real-1");
        from_real.sort();
        assert_eq!(from_real, vec!["gen-1", "real-1", "real-2"]);
        let mut from_placeholder = related_ids_in(&aliases, "gen-1");
        from_placeholder.sort();
        assert_eq!(from_placeholder, vec!["gen-1", "real-1", "real-2"]);
        assert_eq!(related_ids_in(&aliases, "other"), vec!["other"]);
    }

    #[test]
    fn cancellation_is_seen_through_aliases_and_cleared_by_cleanup() {
        let pq = PromptQueue::new();
        pq.insert("gen-1", None);
        pq.bind_alias("gen-1", "real-1");
        pq.cancel_and_remove("real-1");
        assert!(pq.is_cancelled("gen-1"));
        pq.cleanup_alias("gen-1");
        assert!(!pq.is_cancelled("gen-1"));
    }

    #[test]
    fn active_count_excludes_held_prompts() {
        let pq = PromptQueue::new();
        let alice = Some("alice".to_string());
        pq.insert("gen-1", alice.clone());
        pq.insert("gen-2", alice.clone());
        pq.insert("gen-3", None);
        pq.held.lock().unwrap().push(held("gen-2", Some("alice")));
        assert_eq!(pq.active_count_for_user(&alice), 1);
        assert_eq!(pq.active_count_for_user(&None), 1);
    }

    #[test]
    fn take_held_matches_real_id_aliases() {
        let pq = PromptQueue::new();
        pq.held.lock().unwrap().push(held("gen-1", None));
        pq.held.lock().unwrap().push(held("gen-2", None));
        pq.bind_alias("gen-1", "real-1");
        let taken = pq.take_held_related_to(&["real-1".to_string()]);
        assert_eq!(taken.len(), 1);
        assert_eq!(taken[0].placeholder_id, "gen-1");
        assert_eq!(pq.held.lock().unwrap().len(), 1);
    }

    /// Hammer the formerly inverted pairs (`is_cancelled` vs `cleanup_alias`,
    /// `active_count_for_user` vs `reorder_held_prompt`) from two threads. With
    /// the old lock order this could deadlock; the test fails on a timeout
    /// instead of hanging.
    #[test]
    fn concurrent_paths_do_not_deadlock() {
        let pq = Arc::new(PromptQueue::new());
        let user = Some("u".to_string());
        for i in 0..4 {
            let id = format!("gen-{i}");
            pq.insert(&id, user.clone());
            pq.held.lock().unwrap().push(held(&id, Some("u")));
        }
        pq.bind_alias("gen-0", "real-0");
        pq.cancel_and_remove("real-0");

        const ROUNDS: usize = 200_000;
        let (tx, rx) = std::sync::mpsc::channel();
        let start = Arc::new(std::sync::Barrier::new(2));
        let a = {
            let pq = Arc::clone(&pq);
            let user = user.clone();
            let tx = tx.clone();
            let start = Arc::clone(&start);
            std::thread::spawn(move || {
                start.wait();
                for _ in 0..ROUNDS {
                    let _ = pq.is_cancelled("gen-0");
                    let _ = pq.active_count_for_user(&user);
                }
                tx.send(()).unwrap();
            })
        };
        let b = {
            let pq = Arc::clone(&pq);
            std::thread::spawn(move || {
                start.wait();
                for i in 0..ROUNDS {
                    pq.cleanup_alias("gen-0");
                    pq.reorder_held_prompt("gen-1", i % 3, &user);
                }
                tx.send(()).unwrap();
            })
        };
        for _ in 0..2 {
            rx.recv_timeout(std::time::Duration::from_secs(30))
                .expect("PromptQueue lock-order deadlock");
        }
        a.join().unwrap();
        b.join().unwrap();
    }

    #[test]
    fn recent_worker_of_survives_finish_and_resolves_aliases() {
        let pq = PromptQueue::new();
        pq.insert("gen-1", None);
        pq.set_worker("gen-1", 2);
        pq.bind_alias("gen-1", "real-1");
        assert_eq!(pq.worker_of("gen-1"), Some(2));
        assert_eq!(pq.worker_of("real-1"), Some(2));

        pq.finish("gen-1");
        assert_eq!(pq.worker_of("gen-1"), None);
        assert_eq!(pq.recent_worker_of("gen-1"), Some(2));
        assert_eq!(pq.recent_worker_of("real-1"), Some(2));
    }
}

#[cfg(test)]
mod deferred_finish_tests {
    use super::{PromptQueue, DEFERRED_FINISH_CAP, DEFERRED_FINISH_TTL};

    fn parked(pq: &PromptQueue) -> usize {
        pq.deferred_finishes.read().unwrap().len()
    }

    #[test]
    fn early_finish_for_an_unbound_id_finishes_its_placeholder() {
        let pq = PromptQueue::new();
        pq.insert("placeholder", Some("alice".into()));
        pq.park_deferred_finish("real");
        assert_eq!(parked(&pq), 1);
        assert!(pq.bind_alias("placeholder", "real"));
        assert_eq!(parked(&pq), 0);
        assert_eq!(pq.len(), 0);
    }

    #[test]
    fn ids_the_queue_already_finished_are_not_parked() {
        let pq = PromptQueue::new();
        // Desktop: the WebSocket task finishes a directly inserted id, then the
        // cleanup reactor sees the same completion and finds nothing to finish.
        pq.insert("desktop-id", None);
        assert!(pq.finish("desktop-id").is_none());
        pq.park_deferred_finish("desktop-id");
        // Server: an id already bound as an alias was finished via its placeholder.
        pq.insert("placeholder", None);
        assert!(!pq.bind_alias("placeholder", "real"));
        pq.finish("placeholder");
        pq.park_deferred_finish("real");
        assert_eq!(parked(&pq), 0);
    }

    #[test]
    fn parked_ids_expire_and_stay_bounded() {
        let pq = PromptQueue::new();
        let stale = std::time::Instant::now()
            .checked_sub(DEFERRED_FINISH_TTL + std::time::Duration::from_secs(1));
        if let Some(stale) = stale {
            pq.deferred_finishes
                .write()
                .unwrap()
                .insert("stale".into(), stale);
            pq.park_deferred_finish("fresh");
            let map = pq.deferred_finishes.read().unwrap();
            assert!(!map.contains_key("stale") && map.contains_key("fresh"));
        }

        for i in 0..DEFERRED_FINISH_CAP + 50 {
            pq.park_deferred_finish(&format!("unbound-{i}"));
        }
        assert_eq!(parked(&pq), DEFERRED_FINISH_CAP);
        let last = format!("unbound-{}", DEFERRED_FINISH_CAP + 49);
        assert!(pq.deferred_finishes.read().unwrap().contains_key(&last));
    }
}

#[cfg(all(test, any(feature = "desktop", feature = "server")))]
mod prompt_assistant_reconcile_tests {
    use super::reconcile_prompt_assistant_config_fields;
    use crate::config::AppConfig;

    #[test]
    fn heals_wiped_setup_fields_when_an_assistant_is_installed() {
        let mut cfg = AppConfig::default();
        assert!(reconcile_prompt_assistant_config_fields(
            &mut cfg,
            Some("qwen3-4b-instruct".into())
        ));
        assert_eq!(
            cfg.prompt_assistant_model_id.as_deref(),
            Some("qwen3-4b-instruct")
        );
        assert!(cfg.prompt_assistant_setup_done);
    }

    #[test]
    fn heals_stale_model_id_and_is_noop_when_in_sync() {
        let mut cfg = AppConfig {
            prompt_assistant_model_id: Some("old-model".into()),
            prompt_assistant_setup_done: true,
            ..AppConfig::default()
        };
        assert!(reconcile_prompt_assistant_config_fields(
            &mut cfg,
            Some("qwen25-7b-instruct".into())
        ));
        assert_eq!(
            cfg.prompt_assistant_model_id.as_deref(),
            Some("qwen25-7b-instruct")
        );
        assert!(cfg.prompt_assistant_setup_done);

        assert!(!reconcile_prompt_assistant_config_fields(
            &mut cfg,
            Some("qwen25-7b-instruct".into())
        ));
    }

    #[test]
    fn noop_when_no_installed_assistant_is_resolved() {
        let mut cfg = AppConfig::default();
        assert!(!reconcile_prompt_assistant_config_fields(&mut cfg, None));
        assert_eq!(cfg.prompt_assistant_model_id, None);
        assert!(!cfg.prompt_assistant_setup_done);
    }
}

#[cfg(test)]
mod local_upload_tests {
    use super::AppState;
    use crate::config::AppConfig;

    #[test]
    fn store_and_get_local_upload_round_trips_and_evicts_past_cap() {
        let state = AppState::new(AppConfig::default());
        let first = state.store_local_upload(vec![1, 2, 3]);
        assert!(first.name.starts_with(AppState::LOCAL_UPLOAD_PREFIX));
        assert_eq!(state.get_local_upload(&first.name), Some(vec![1, 2, 3]));

        let mut names = vec![first.name.clone()];
        for i in 0..32u8 {
            names.push(state.store_local_upload(vec![i; 4]).name);
        }
        // First upload was evicted once capacity (32) was exceeded.
        assert_eq!(state.get_local_upload(&names[0]), None);
        // Latest upload remains present.
        assert_eq!(
            state.get_local_upload(names.last().unwrap()),
            Some(vec![31u8; 4])
        );
    }
}
