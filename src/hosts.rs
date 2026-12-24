//! The only domains whose connections are modified.

const DISCORD_DOMAINS: &[&str] = &[
    "discord.com",
    "discord.gg",
    "discord.media",
    "discordapp.com",
    "discordapp.net",
    "discord.co",
    "discord.dev",
    "discord.gift",
    "discord.gifts",
    "discord.new",
    "discordstatus.com",
    "discordcdn.com",
    "discordsays.com",
    "discordactivities.com",
    "dis.gd",
];

/// True for a Discord domain or any subdomain of one.
pub fn is_discord(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    DISCORD_DOMAINS
        .iter()
        .any(|d| host.strip_suffix(d).is_some_and(|rest| rest.is_empty() || rest.ends_with('.')))
}

#[cfg(test)]
mod tests {
    use super::is_discord;

    #[test]
    fn matches_discord_and_subdomains() {
        for h in ["discord.com", "Gateway.Discord.GG", "cdn.discordapp.com.", "rotterdam1.discord.media"] {
            assert!(is_discord(h), "{h}");
        }
    }

    #[test]
    fn ignores_everything_else() {
        for h in ["notdiscord.com", "discord.com.evil.net", "riotgames.com", "valorant.com", "com", ""] {
            assert!(!is_discord(h), "{h}");
        }
    }
}
