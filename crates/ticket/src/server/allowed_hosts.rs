//! The host names `ticket serve` answers to beside the loopback ones
//! (SPEC §7 "Request boundary", TCK-vrm8): `allowed_hosts` in
//! `~/.config/ticket/serve.toml`, read once at startup.
//!
//! A file in the home directory and nothing else: no project file,
//! environment variable or flag adds a name, so neither a cloned repository
//! nor the directory the server starts in can widen the boundary, and the
//! server launchd starts reads the same setting as one in a terminal.

use std::io::ErrorKind as Io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;

use crate::error::{ErrorKind, TicketError};

/// The setting, as messages name it.
pub(super) const SETTING: &str = "`allowed_hosts` in ~/.config/ticket/serve.toml";

/// RFC 1035 §2.3.4.
const MAX_NAME: usize = 253;
const MAX_LABEL: usize = 63;

/// The names of the setting: lower case, each once, in file order. Empty
/// without the setting.
#[derive(Debug, Clone, Default)]
pub struct AllowedHosts(Arc<[String]>);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ServeFile {
    #[serde(default)]
    allowed_hosts: Vec<String>,
}

impl AllowedHosts {
    /// The setting of this process's user. No home directory, no setting.
    pub(super) fn load_default() -> Result<AllowedHosts, TicketError> {
        match crate::project::home_dir() {
            Ok(home) => AllowedHosts::at(&AllowedHosts::path_with(&home)),
            Err(_) => Ok(AllowedHosts::default()),
        }
    }

    fn path_with(home: &Path) -> PathBuf {
        home.join(".config").join("ticket").join("serve.toml")
    }

    /// The setting in the file at `path`; a missing file is no setting.
    /// Anything else that is not a list of names is an error: a name never
    /// goes missing in silence.
    fn at(path: &Path) -> Result<AllowedHosts, TicketError> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if matches!(err.kind(), Io::NotFound | Io::NotADirectory) => {
                return Ok(AllowedHosts::default());
            }
            Err(err) => {
                return Err(TicketError::new(
                    ErrorKind::Io,
                    format!("cannot read {}: {err}", path.display()),
                ));
            }
        };
        AllowedHosts::parse(&text).map_err(|why| {
            TicketError::new(ErrorKind::Invalid, format!("{}: {why}", path.display()))
        })
    }

    pub(super) fn parse(text: &str) -> Result<AllowedHosts, String> {
        let file: ServeFile =
            toml::from_str(text).map_err(|err| format!("cannot parse the file: {err}"))?;
        let mut names: Vec<String> = Vec::new();
        for entry in &file.allowed_hosts {
            let name = host_name(entry)?;
            if !names.contains(&name) {
                names.push(name);
            }
        }
        Ok(AllowedHosts(names.into()))
    }

    pub(super) fn names(&self) -> &[String] {
        &self.0
    }
}

/// `entry` in lower case, if it is a host name as a browser puts it in
/// `Host` (with any port).
fn host_name(entry: &str) -> Result<String, String> {
    let name = entry.to_ascii_lowercase();
    if name == "localhost" {
        return Err("`allowed_hosts`: `localhost` is always accepted — remove it".to_string());
    }
    let labels: Vec<&str> = name.split('.').collect();
    let label = |label: &&str| {
        (1..=MAX_LABEL).contains(&label.len())
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    // A browser reads a name whose last label is a number as an IPv4
    // address, whatever its other labels.
    let numeric = labels.last().is_some_and(|last| {
        last.bytes().all(|b| b.is_ascii_digit())
            || last
                .strip_prefix("0x")
                .is_some_and(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))
    });
    if name.len() > MAX_NAME || !labels.iter().all(label) || numeric {
        return Err(format!(
            "`allowed_hosts`: {entry:?} is not a host name like `my-mac.example.ts.net` — \
             letters, digits, `-` and `.` only (an international name in its `xn--` form), \
             with no scheme, port, path, wildcard, trailing dot or IP address"
        ));
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(entries: &str) -> Result<Vec<String>, String> {
        AllowedHosts::parse(&format!("allowed_hosts = [{entries}]"))
            .map(|allowed| allowed.names().to_vec())
    }

    #[test]
    fn names_are_lower_case_and_listed_once() {
        assert_eq!(
            names(
                r#""My-Mac.Example.ts.net", "my-mac.example.ts.net", "my-mac", "xn--bcher-kva.example""#
            ),
            Ok(vec![
                "my-mac.example.ts.net".to_string(),
                "my-mac".to_string(),
                "xn--bcher-kva.example".to_string(),
            ])
        );
        assert_eq!(
            names(r#""1.2.3.4.example""#),
            Ok(vec!["1.2.3.4.example".into()])
        );
        assert_eq!(names(""), Ok(vec![]));
        assert!(AllowedHosts::parse("").expect("empty").names().is_empty());
    }

    #[test]
    fn everything_but_a_host_name_is_an_error() {
        let long_label = "a".repeat(64);
        let long_name = vec!["a".repeat(63); 4].join(".");
        for entry in [
            "",
            " ",
            ".",
            "*",
            "*.example.ts.net",
            "my-*.example.ts.net",
            ".example.ts.net",
            "my-mac..ts.net",
            "my-mac.example.ts.net.",
            "http://my-mac.example.ts.net",
            "//my-mac.example.ts.net",
            "my-mac.example.ts.net/",
            "my-mac.example.ts.net/KITE",
            "my-mac.example.ts.net:7878",
            "my-mac.example.ts.net:",
            "user@my-mac.example.ts.net",
            " my-mac.example.ts.net",
            "my-mac.example.ts.net\\n",
            "my-mac.example.ts.net, other.example",
            "my_mac.example",
            "-my-mac.example",
            "my-mac-.example",
            "bücher.example",
            "my-mac.example。ts.net",
            "127.0.0.1",
            "100.64.0.1",
            "0.0.0.0",
            "127.1",
            "2130706433",
            "0x7f000001",
            "evil.0x7f",
            "evil.1",
            "[::1]",
            "::1",
            "fd7a::1",
            &long_label,
            &long_name,
        ] {
            let refused = names(&format!("\"ok.example\", \"{entry}\""));
            let message = refused.expect_err(entry);
            assert!(
                message.contains("is not a host name"),
                "{entry:?}: {message}"
            );
        }
        for entry in ["localhost", "LocalHost"] {
            let message = names(&format!("{entry:?}")).expect_err(entry);
            assert!(message.contains("always accepted"), "{message}");
        }
    }

    #[test]
    fn a_file_that_is_not_the_setting_is_an_error() {
        for text in [
            "allowed_hosts = \"my-mac.example.ts.net\"",
            "allowed_hosts = [1]",
            "allowed_hosts",
            "allowed_host = [\"my-mac.example.ts.net\"]",
            "[serve]\nallowed_hosts = []",
        ] {
            let message = AllowedHosts::parse(text).expect_err(text);
            assert!(message.contains("cannot parse"), "{message}");
        }
    }

    #[test]
    fn a_missing_file_is_no_setting_and_an_unreadable_one_an_error() {
        let home = tempfile::tempdir().expect("home");
        let path = AllowedHosts::path_with(home.path());
        assert!(AllowedHosts::at(&path).expect("missing").names().is_empty());
        std::fs::create_dir_all(&path).expect("a directory in its place");
        let err = AllowedHosts::at(&path).expect_err("a directory");
        assert!(err.to_string().contains("serve.toml"), "{err}");
        let below_a_file = home.path().join("file");
        std::fs::write(&below_a_file, "").expect("file");
        let path = AllowedHosts::path_with(&below_a_file);
        assert!(AllowedHosts::at(&path)
            .expect("no directory")
            .names()
            .is_empty());
    }
}
