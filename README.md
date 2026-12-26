<p align="center"><img src="assets/logo.png" width="160" alt="NexusDiscord logo"></p>

# NexusDiscord

Two-way chat between a [Pumpkin](https://pumpkinmc.org) Minecraft server and one Discord channel.

- Game chat, joins, leaves and server start/stop go to Discord.
- Discord messages show up in game. Bots and webhooks are ignored, so nothing loops.
- @everyone and other pings typed in game are disabled.

The logo is in `assets/`. Use `logo.png` as your bot and webhook avatar if you like.

## 1. Discord setup
1. Create an app at https://discord.com/developers/applications, then open **Bot**.
2. Copy the bot token, and turn on **Message Content Intent**.
3. Invite it (OAuth2 > URL Generator, scope `bot`) with View Channel, Send Messages and Read Message History.
4. Turn on Developer Mode in Discord, right click your channel, **Copy Channel ID**.
5. Optional: channel settings > Integrations > Webhooks > new webhook, copy its URL.
   With it, game chat appears under each player's name and head (heads come from mc-heads.net).

## 2. Build
A compiled `nexus_discord.wasm` is included. To rebuild:

    rustup update stable
    rustup target add wasm32-unknown-unknown
    cargo build --release

This differs from the Pumpkin docs, which use `wasm32-wasip3`. The settings are in `.cargo/config.toml`.

## 3. Install
1. Copy `nexus_discord.wasm` into the server's `plugins/` folder.
2. Start the server and approve the two permissions (`http.outbound`, `fs.write.data`).
3. Fill in the `config.toml` the plugin creates in its data folder (`plugins/data/NexusDiscord/`), then restart.

## Notes
- Treat `config.toml` like a password file. If the token leaks, reset it.
- Discord is polled every 3 seconds (`poll_seconds`), so incoming messages have a short delay.
- Messages are queued (up to 200). A message that fails for a reason other than rate limiting is dropped.
- Written for `pumpkin-plugin-api` 0.3.0. Pumpkin changes quickly, so match the API to your server version.
