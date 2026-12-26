use serde::Deserialize;
use wasip3::filesystem::{
    preopens,
    types::{Descriptor, DescriptorFlags, ErrorCode, OpenFlags, PathFlags},
};
use wasip3::wit_stream;

const FILE: &str = "config.toml";
const MAX_SIZE: usize = 64 * 1024;

const TEMPLATE: &str = r#"# Discord chat link settings. Restart the server after editing.

# Bot token from https://discord.com/developers/applications (keep it secret)
bot_token = ""
# ID of the channel to link (Developer Mode -> right click channel -> Copy Channel ID)
channel_id = ""
# Optional: webhook URL for that same channel, so messages show the player's name and head
webhook_url = ""

# How often to check Discord for new messages, in seconds
poll_seconds = 3
relay_joins = true
relay_leaves = true
relay_server_status = true
"#;

#[derive(Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub bot_token: String,
    pub channel_id: String,
    pub webhook_url: String,
    pub poll_seconds: u64,
    pub relay_joins: bool,
    pub relay_leaves: bool,
    pub relay_server_status: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bot_token: String::new(),
            channel_id: String::new(),
            webhook_url: String::new(),
            poll_seconds: 3,
            relay_joins: true,
            relay_leaves: true,
            relay_server_status: true,
        }
    }
}

impl Config {
    /// Reads the config, writing a template first if there is none.
    pub async fn load() -> Result<Self, String> {
        // The plugin's data folder is mounted as `data` inside the WASM sandbox.
        let (dir, _) = preopens::get_directories()
            .into_iter()
            .find(|(_, name)| name == "data")
            .ok_or("no data folder: is fs.write.data allowed?")?;
        let text = match open(&dir, OpenFlags::empty(), DescriptorFlags::READ).await {
            Ok(file) => read(&file).await?,
            Err(ErrorCode::NoEntry) => {
                write_template(&dir).await?;
                TEMPLATE.to_string()
            }
            Err(e) => return Err(format!("cannot open {FILE}: {e:?}")),
        };
        Self::parse(&text)
    }

    fn parse(text: &str) -> Result<Self, String> {
        // The parser's full error quotes the offending line, which may hold the token.
        let mut c: Self =
            toml::from_str(text).map_err(|e| format!("invalid config.toml: {}", e.message()))?;
        c.bot_token = c.bot_token.trim().to_string();
        c.channel_id = c.channel_id.trim().to_string();
        c.webhook_url = c.webhook_url.trim().to_string();
        if c.bot_token.is_empty() || c.channel_id.is_empty() {
            return Err("set bot_token and channel_id in the plugin's config.toml".into());
        }
        if !c.channel_id.bytes().all(|b| b.is_ascii_digit()) {
            return Err("channel_id must be digits only".into());
        }
        if !c.webhook_url.is_empty()
            && !c
                .webhook_url
                .starts_with("https://discord.com/api/webhooks/")
        {
            return Err("webhook_url must start with https://discord.com/api/webhooks/".into());
        }
        c.poll_seconds = c.poll_seconds.clamp(2, 60);
        Ok(c)
    }
}

async fn open(
    dir: &Descriptor,
    open_flags: OpenFlags,
    flags: DescriptorFlags,
) -> Result<Descriptor, ErrorCode> {
    dir.open_at(PathFlags::empty(), FILE.to_string(), open_flags, flags)
        .await
}

async fn read(file: &Descriptor) -> Result<String, String> {
    let (mut stream, done) = file.read_via_stream(0);
    let mut data = Vec::new();
    loop {
        let (result, chunk) = stream.read(Vec::with_capacity(4096)).await;
        data.extend_from_slice(&chunk);
        if data.len() > MAX_SIZE {
            return Err(format!("{FILE} is too large"));
        }
        if matches!(result, wasip3::wit_bindgen::StreamResult::Dropped) {
            break;
        }
    }
    done.await
        .map_err(|e| format!("cannot read {FILE}: {e:?}"))?;
    String::from_utf8(data).map_err(|_| format!("{FILE} is not UTF-8"))
}

async fn write_template(dir: &Descriptor) -> Result<(), String> {
    let fail = |e: ErrorCode| format!("cannot write {FILE}: {e:?}");
    let file = open(dir, OpenFlags::CREATE, DescriptorFlags::WRITE)
        .await
        .map_err(fail)?;
    let (mut tx, rx) = wit_stream::new();
    let done = file.write_via_stream(rx, 0);
    let send = async move {
        tx.write_all(TEMPLATE.as_bytes().to_vec()).await;
        drop(tx);
    };
    let (result, ()) = futures::join!(std::future::IntoFuture::into_future(done), send);
    result.map_err(fail)
}

#[cfg(test)]
mod tests {
    use super::Config;

    #[test]
    fn template_needs_credentials_then_parses() {
        assert!(Config::parse(super::TEMPLATE).is_err());
        let filled = super::TEMPLATE
            .replace("bot_token = \"\"", "bot_token = \"abc\"")
            .replace("channel_id = \"\"", "channel_id = \"123\"");
        assert_eq!(Config::parse(&filled).map(|c| c.poll_seconds), Ok(3));
    }
}
