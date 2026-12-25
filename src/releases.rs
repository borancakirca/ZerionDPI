//! Asks GitHub whether there is a newer ZerionDPI. Nothing is installed by
//! itself; the panel only shows a button.

use crate::http::Download;
use serde_json::Value;

const LATEST: &str = "https://api.github.com/repos/borancakirca/ZerionDPI/releases/latest";

/// The newest version, if it is newer than this one.
pub fn newer(port: u16) -> Option<String> {
    let mut download =
        Download { port, allowed: |h| h == "api.github.com", max_size: 1024 * 1024, progress: &mut |_| {} };
    let answer: Value = serde_json::from_slice(&download.get(LATEST).ok()?).ok()?;
    let version = answer.get("tag_name")?.as_str()?.trim_start_matches('v').to_owned();
    (parse(&version)? > parse(env!("CARGO_PKG_VERSION"))?).then_some(version)
}

fn parse(version: &str) -> Option<[u32; 3]> {
    let numbers: Vec<u32> = version.split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    numbers.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn compares_versions_as_numbers() {
        assert!(parse("0.10.0") > parse("0.9.3"));
        assert!(parse(env!("CARGO_PKG_VERSION")).is_some());
        assert_eq!(parse("1.0"), None);
        assert_eq!(parse("1.0.0-beta"), None);
    }
}
