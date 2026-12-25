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

/// Games themselves run over UDP and `rbxcdn.com` is not blocked.
const ROBLOX_DOMAINS: &[&str] = &["roblox.com", "ro.blox.com"];

pub fn is_roblox(host: &str) -> bool {
    is_in(host, ROBLOX_DOMAINS)
}

/// True for a domain that we open, or any subdomain of one.
pub fn is_ours(host: &str) -> bool {
    is_in(host, DISCORD_DOMAINS) || is_roblox(host)
}

fn is_in(host: &str, domains: &[&str]) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    domains.iter().any(|d| host.strip_suffix(d).is_some_and(|rest| rest.is_empty() || rest.ends_with('.')))
}

#[cfg(test)]
mod tests {
    use super::is_ours;

    #[test]
    fn matches_ours_and_subdomains() {
        for h in [
            "discord.com",
            "Gateway.Discord.GG",
            "cdn.discordapp.com.",
            "rotterdam1.discord.media",
            "apis.roblox.com",
        ] {
            assert!(is_ours(h), "{h}");
        }
    }

    #[test]
    fn ignores_everything_else() {
        for h in [
            "notdiscord.com",
            "discord.com.evil.net",
            "riotgames.com",
            "valorant.com",
            "notroblox.com",
            "setup.rbxcdn.com",
            "com",
            "",
        ] {
            assert!(!is_ours(h), "{h}");
        }
    }
}
