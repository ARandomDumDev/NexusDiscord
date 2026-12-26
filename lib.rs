mod bridge;
mod config;
mod discord;
mod format;

use std::sync::{Arc, OnceLock};

use pumpkin_plugin_api::{
    Context, EventHandler, EventPriority, EventRef, Plugin, PluginMetadata, Server,
    events::{PlayerChatEvent, PlayerJoinEvent, PlayerLeaveEvent},
    permissions, scheduler,
};
use tracing::{error, info};

use bridge::{Bridge, Outgoing};
use config::Config;

struct Chat(Arc<Bridge>);
impl EventHandler<PlayerChatEvent> for Chat {
    async fn handle(&self, _server: Server, event: EventRef<'_, PlayerChatEvent>) {
        let Ok(chat) = event.get() else { return };
        if !chat.cancelled {
            self.0.push(Outgoing::Chat {
                player: chat.player.get_name(),
                message: chat.message,
            });
        }
    }
}

struct Join(Arc<Bridge>);
impl EventHandler<PlayerJoinEvent> for Join {
    async fn handle(&self, _server: Server, event: EventRef<'_, PlayerJoinEvent>) {
        let Ok(join) = event.get() else { return };
        if !join.cancelled {
            let name = format::escape_markdown(&join.player.get_name());
            self.0
                .push(Outgoing::Notice(format!("➡️ **{name}** joined the server")));
        }
    }
}

struct Leave(Arc<Bridge>);
impl EventHandler<PlayerLeaveEvent> for Leave {
    async fn handle(&self, _server: Server, event: EventRef<'_, PlayerLeaveEvent>) {
        let Ok(leave) = event.get() else { return };
        // A cancelled leave event only hides the in-game message; respect that here too.
        if !leave.cancelled {
            let name = format::escape_markdown(&leave.player.get_name());
            self.0
                .push(Outgoing::Notice(format!("⬅️ **{name}** left the server")));
        }
    }
}

struct DiscordLink {
    bridge: OnceLock<Arc<Bridge>>,
}

impl Plugin for DiscordLink {
    fn new() -> Self {
        Self {
            bridge: OnceLock::new(),
        }
    }

    fn metadata(&self) -> PluginMetadata {
        PluginMetadata {
            name: "NexusDiscord".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            authors: vec!["you".into()],
            description: "Two-way chat link between Minecraft and Discord".into(),
            dependencies: vec![],
            permissions: vec![
                permissions::HTTP_OUTBOUND.into(),
                permissions::FS_WRITE_DATA.into(),
            ],
        }
    }

    async fn on_load(&self, context: Context) -> pumpkin_plugin_api::Result<()> {
        let config = match Config::load().await {
            Ok(config) => config,
            Err(why) => {
                // Stay loaded so the server starts cleanly while you fill in the config.
                error!("NexusDiscord is disabled: {why}");
                return Ok(());
            }
        };
        let (joins, leaves, status) = (
            config.relay_joins,
            config.relay_leaves,
            config.relay_server_status,
        );
        let bridge = Arc::new(Bridge::new(config));
        let _ = self.bridge.set(bridge.clone());

        // Non-blocking: these only observe, after other plugins have had their say.
        context.register_event_handler::<PlayerChatEvent, _>(
            Chat(bridge.clone()),
            EventPriority::Lowest,
            false,
        );
        if joins {
            context.register_event_handler::<PlayerJoinEvent, _>(
                Join(bridge.clone()),
                EventPriority::Lowest,
                false,
            );
        }
        if leaves {
            context.register_event_handler::<PlayerLeaveEvent, _>(
                Leave(bridge.clone()),
                EventPriority::Lowest,
                false,
            );
        }
        if status {
            bridge.push(Outgoing::Notice("🟢 Server started".into()));
        }

        scheduler::schedule_repeating_task(20, 20, move |server| {
            let bridge = bridge.clone();
            async move { bridge.run(server).await }
        });
        info!("NexusDiscord enabled");
        Ok(())
    }

    async fn on_unload(&self, _context: Context) -> pumpkin_plugin_api::Result<()> {
        if let Some(bridge) = self.bridge.get()
            && bridge.config.relay_server_status
            && bridge
                .send(&Outgoing::Notice("🔴 Server stopped".into()))
                .await
                .is_err()
        {
            error!("Could not send the shutdown notice to Discord");
        }
        Ok(())
    }
}

pumpkin_plugin_api::register_plugin!(DiscordLink);
