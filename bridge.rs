//! Shared state: an outgoing queue plus the once-a-second worker that talks to Discord.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use pumpkin_plugin_api::{Server, TextComponent};
use tracing::warn;

use crate::config::Config;
use crate::discord::{self, Error};
use crate::format;

const MAX_QUEUE: usize = 200;
const SENDS_PER_RUN: usize = 4;

#[derive(Clone)]
pub enum Outgoing {
    Chat { player: String, message: String },
    Notice(String),
}

pub struct Bridge {
    pub config: Config,
    queue: Mutex<VecDeque<Outgoing>>,
    last_id: Mutex<Option<String>>,
    busy: AtomicBool,
    seconds: AtomicU64,
    wait_until: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Bridge {
    pub fn new(config: Config) -> Self {
        Self {
            config,
            queue: Mutex::default(),
            last_id: Mutex::default(),
            busy: AtomicBool::new(false),
            seconds: AtomicU64::new(0),
            wait_until: AtomicU64::new(0),
        }
    }

    /// Never waits on the network, so it is safe to call from event handlers.
    pub fn push(&self, item: Outgoing) {
        let mut queue = lock(&self.queue);
        if queue.len() >= MAX_QUEUE {
            queue.pop_front();
        }
        queue.push_back(item);
    }

    pub async fn send(&self, item: &Outgoing) -> Result<(), Error> {
        let c = &self.config;
        match item {
            Outgoing::Chat { player, message } if !c.webhook_url.is_empty() => {
                discord::send_as_player(&c.webhook_url, player, message).await
            }
            Outgoing::Chat { player, message } => {
                let text = format!(
                    "**{}**: {}",
                    format::escape_markdown(player),
                    format::escape_markdown(message)
                );
                let text: String = text.chars().take(2000).collect();
                discord::send_as_bot(&c.bot_token, &c.channel_id, &text).await
            }
            Outgoing::Notice(text) => discord::send_as_bot(&c.bot_token, &c.channel_id, text).await,
        }
    }

    /// Called every second. Runs never overlap.
    pub async fn run(&self, server: Server) {
        let now = self.seconds.fetch_add(1, Ordering::Relaxed);
        if self.busy.swap(true, Ordering::Acquire) {
            return;
        }
        if now >= self.wait_until.load(Ordering::Relaxed)
            && let Err(error) = self.sync(&server, now).await
        {
            let wait = match error {
                Error::RateLimited(seconds) => seconds,
                Error::Failed(why) => {
                    warn!("Discord request failed: {why}");
                    15
                }
            };
            self.wait_until.store(now + wait, Ordering::Relaxed);
        }
        self.busy.store(false, Ordering::Release);
    }

    async fn sync(&self, server: &Server, now: u64) -> Result<(), Error> {
        for _ in 0..SENDS_PER_RUN {
            let Some(item) = lock(&self.queue).pop_front() else {
                break;
            };
            if let Err(error) = self.send(&item).await {
                // Retry rate limits. Drop other failures so one bad message cannot jam the queue.
                if matches!(error, Error::RateLimited(_)) {
                    lock(&self.queue).push_front(item);
                }
                return Err(error);
            }
        }

        if !now.is_multiple_of(self.config.poll_seconds) {
            return Ok(());
        }
        let after = lock(&self.last_id).clone();
        let c = &self.config;
        let messages = discord::messages(&c.bot_token, &c.channel_id, after.as_deref()).await?;
        if let Some(id) = messages.last().and_then(|m| m["id"].as_str()) {
            *lock(&self.last_id) = Some(id.to_string());
        } else if after.is_none() {
            // Empty channel: start from the beginning next time.
            *lock(&self.last_id) = Some("0".to_string());
        }
        // The first poll only marks our place, so old history is not replayed.
        if after.is_none() {
            return Ok(());
        }

        for m in &messages {
            // Skipping bots and webhooks also stops our own messages echoing back.
            if m["author"]["bot"].as_bool() == Some(true) || m["webhook_id"].is_string() {
                continue;
            }
            if let Some(text) = format::discord_to_game(m) {
                let sender = format!("Discord | {}", format::display_name(&m["author"]));
                server
                    .broadcast_message(TextComponent::text(&text), TextComponent::text(&sender))
                    .await;
            }
        }
        Ok(())
    }
}
