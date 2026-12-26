//! Text cleanup in both directions. No host calls, so it is unit testable.

use serde_json::Value;

const MAX_INGAME: usize = 256;

/// Escapes Discord markdown so player text shows literally.
pub fn escape_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(
            c,
            '\\' | '*' | '_' | '~' | '`' | '|' | '>' | '#' | '[' | ']'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Turns a Discord message object into one safe line of game chat.
pub fn discord_to_game(message: &Value) -> Option<String> {
    let mut text = message["content"].as_str().unwrap_or("").to_string();

    for user in message["mentions"].as_array().into_iter().flatten() {
        let Some(id) = user["id"].as_str() else {
            continue;
        };
        let name = format!("@{}", display_name(user));
        text = text
            .replace(&format!("<@{id}>"), &name)
            .replace(&format!("<@!{id}>"), &name);
    }
    if message["attachments"]
        .as_array()
        .is_some_and(|a| !a.is_empty())
    {
        text.push_str(" [attachment]");
    }
    if message["sticker_items"]
        .as_array()
        .is_some_and(|a| !a.is_empty())
    {
        text.push_str(" [sticker]");
    }

    let text = clean(&shorten_custom_emoji(&text));
    (!text.is_empty()).then_some(text)
}

pub fn display_name(user: &Value) -> String {
    let name = user["global_name"]
        .as_str()
        .or_else(|| user["username"].as_str())
        .unwrap_or("unknown");
    clean(name)
}

/// Removes Minecraft formatting codes and control characters, then caps the length.
fn clean(text: &str) -> String {
    let filtered: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .filter(|&c| c != '§')
        .collect();
    filtered.trim().chars().take(MAX_INGAME).collect()
}

/// `<:pog:123>` and `<a:pog:123>` become `:pog:`.
fn shorten_custom_emoji(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let emoji = tail.find('>').and_then(|end| {
            let inner = &tail[1..end];
            let inner = inner
                .strip_prefix("a:")
                .or_else(|| inner.strip_prefix(':'))?;
            let (name, id) = inner.split_once(':')?;
            id.bytes()
                .all(|b| b.is_ascii_digit())
                .then_some((name, end))
        });
        if let Some((name, end)) = emoji {
            out.push_str(&format!(":{name}:"));
            rest = &tail[end + 1..];
        } else {
            out.push('<');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cleans_discord_messages() {
        let m = json!({
            "content": "hi <@42>\n§cred <:pog:99> <3",
            "mentions": [{"id": "42", "username": "alex"}],
        });
        assert_eq!(
            discord_to_game(&m).as_deref(),
            Some("hi @alex cred :pog: <3")
        );
        assert_eq!(discord_to_game(&json!({"content": ""})), None);
    }

    #[test]
    fn escapes_markdown() {
        assert_eq!(escape_markdown("a_b **c**"), "a\\_b \\*\\*c\\*\\*");
    }
}
