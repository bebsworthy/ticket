//! The request boundary (SPEC §7 "Request boundary", TCK-s46e).
//!
//! `ticket serve` binds loopback and has no auth, so any page the human's
//! browser shows can send it requests. Two checks run before every route —
//! the API, the SSE feed and the static files — so a refused request
//! reaches no handler, opens no project and writes nothing:
//!
//! - **`Host`**, on every method: a loopback name, with any port. A DNS
//!   rebinding page is same-origin with us under its own name, so the name
//!   is the only thing that gives it away.
//! - **`Origin`**, on every method but GET, HEAD and OPTIONS: `http://` +
//!   the request's own host, or absent. A cross-site POST needs no CORS
//!   preflight; browsers always send `Origin` on it, curl and scripts
//!   never do.
//!
//! An ambiguous request (repeated header, request target and `Host` naming
//! different servers) is refused, never interpreted.

use std::fmt;

use axum::extract::Request;
use axum::http::{header, HeaderMap, Method, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::Response;
use serde_json::json;

use super::api::raw_error_response;

/// The names a request may address the server by, with any port: an SSH
/// forward or the Vite proxy changes the port, never the name.
const LOOPBACK_NAMES: [&str; 3] = ["127.0.0.1", "localhost", "[::1]"];

/// The port an `http` authority without one means.
const HTTP_PORT: u16 = 80;

/// The middleware over the whole router.
pub(super) async fn guard(request: Request, next: Next) -> Response {
    match check(request.method(), request.uri(), request.headers()) {
        Ok(()) => next.run(request).await,
        Err(refusal) => {
            tracing::warn!("{} {}: {refusal}", request.method(), request.uri().path());
            refusal.response()
        }
    }
}

/// A loopback authority: one of [`LOOPBACK_NAMES`] and its port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Loopback {
    name: &'static str,
    port: u16,
}

impl Loopback {
    /// `name` or `name:port`, the whole string: no userinfo, no trailing
    /// dot, no empty port, no other spelling of the address.
    fn parse(raw: &[u8]) -> Option<Loopback> {
        let raw = std::str::from_utf8(raw).ok()?;
        LOOPBACK_NAMES.into_iter().find_map(|name| {
            let (head, rest) = raw.split_at_checked(name.len())?;
            if !head.eq_ignore_ascii_case(name) {
                return None;
            }
            let port = match rest.strip_prefix(':') {
                None if rest.is_empty() => HTTP_PORT,
                // `u16::from_str` alone would take a leading `+`.
                Some(digits) if digits.bytes().all(|byte| byte.is_ascii_digit()) => {
                    digits.parse().ok()?
                }
                _ => return None,
            };
            Some(Loopback { name, port })
        })
    }
}

impl fmt::Display for Loopback {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name)?;
        match self.port {
            HTTP_PORT => Ok(()),
            port => write!(f, ":{port}"),
        }
    }
}

/// Why a request was refused: the offending header, what it carried, what
/// it may carry.
#[derive(Debug, PartialEq, Eq)]
struct Refusal {
    header: &'static str,
    got: Vec<String>,
    /// Set for an `Origin` refusal: the server as the request named it.
    server: Option<Loopback>,
}

impl Refusal {
    fn host(got: Vec<String>) -> Refusal {
        Refusal {
            header: "Host",
            got,
            server: None,
        }
    }

    fn origin(got: Vec<String>, server: Loopback) -> Refusal {
        Refusal {
            header: "Origin",
            got,
            server: Some(server),
        }
    }

    fn accepted(&self) -> Vec<String> {
        match self.server {
            Some(server) => vec![format!("http://{server}")],
            None => LOOPBACK_NAMES.map(String::from).to_vec(),
        }
    }

    /// 403 `forbidden` in the house envelope: like the routing 404/405, an
    /// HTTP-only code with no `ErrorKind` twin.
    fn response(&self) -> Response {
        raw_error_response(
            StatusCode::FORBIDDEN,
            "forbidden",
            self.to_string(),
            json!({ "header": self.header, "got": self.got, "accepted": self.accepted() }),
        )
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let got = match self.got.as_slice() {
            [] => "none".to_string(),
            values => format!("`{}`", values.join("` and `")),
        };
        let accepted = self.accepted();
        match self.server {
            Some(_) => write!(
                f,
                "refused: the `Origin` header of a write must be `{}` or absent — got {got}",
                accepted.join("`, `")
            ),
            None => write!(
                f,
                "refused: the `Host` header must be one of `{}`, with any port — got {got}",
                accepted.join("`, `")
            ),
        }
    }
}

/// Both checks (module docs), pure.
fn check(method: &Method, uri: &Uri, headers: &HeaderMap) -> Result<(), Refusal> {
    let server = check_host(uri, headers)?;
    if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return Ok(());
    }
    let origins: Vec<&[u8]> = values(headers, &header::ORIGIN);
    let own = match origins.as_slice() {
        [] => true,
        [origin] => origin
            .strip_prefix(b"http://")
            .and_then(Loopback::parse)
            .is_some_and(|origin| origin == server),
        _ => false,
    };
    if own {
        Ok(())
    } else {
        Err(Refusal::origin(lossy(&origins), server))
    }
}

/// The server the request addresses: the request target's authority
/// (absolute-form; HTTP/2's `:authority`, were it ever enabled) and the
/// `Host` header — at least one, and all agreeing.
fn check_host(uri: &Uri, headers: &HeaderMap) -> Result<Loopback, Refusal> {
    let hosts = values(headers, &header::HOST);
    let target = uri
        .authority()
        .map(|authority| authority.as_str().as_bytes());
    let mut named = hosts.clone();
    named.extend(target);
    let server = named.first().and_then(|raw| Loopback::parse(raw));
    // A repeated `Host` is malformed (RFC 9112 §3.2) even when equal.
    let agree = hosts.len() <= 1 && named.iter().all(|raw| Loopback::parse(raw) == server);
    match server {
        Some(server) if agree => Ok(server),
        _ => Err(Refusal::host(lossy(&named))),
    }
}

fn values<'a>(headers: &'a HeaderMap, name: &header::HeaderName) -> Vec<&'a [u8]> {
    headers
        .get_all(name)
        .iter()
        .map(header::HeaderValue::as_bytes)
        .collect()
}

fn lossy(raw: &[&[u8]]) -> Vec<String> {
    raw.iter()
        .map(|raw| String::from_utf8_lossy(raw).into_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(raw: &str) -> Option<(&'static str, u16)> {
        Loopback::parse(raw.as_bytes()).map(|parsed| (parsed.name, parsed.port))
    }

    #[test]
    fn loopback_names_parse_with_any_port() {
        assert_eq!(parse("127.0.0.1"), Some(("127.0.0.1", 80)));
        assert_eq!(parse("127.0.0.1:7878"), Some(("127.0.0.1", 7878)));
        assert_eq!(parse("localhost:80"), Some(("localhost", 80)));
        assert_eq!(parse("LocalHost:5173"), Some(("localhost", 5173)));
        assert_eq!(parse("[::1]"), Some(("[::1]", 80)));
        assert_eq!(parse("[::1]:65535"), Some(("[::1]", 65535)));
    }

    #[test]
    fn everything_else_does_not_parse() {
        for raw in [
            "",
            ":7878",
            "evil.example",
            "localhost.evil.example",
            "127.0.0.1.evil.example:7878",
            "evil.localhost",
            "evil.example:127.0.0.1",
            // userinfo
            "localhost@evil.example",
            "localhost:7878@evil.example",
            "evil@127.0.0.1:7878",
            // trailing dots
            "localhost.",
            "localhost.:7878",
            "127.0.0.1.",
            // other spellings of loopback
            "127.1",
            "127.0.0.2",
            "0x7f.0.0.1",
            "2130706433",
            "0.0.0.0",
            "::1",
            "::1:7878",
            "[::1",
            "[::1]7878",
            "[0:0:0:0:0:0:0:1]",
            "[::ffff:127.0.0.1]",
            "[::1%25lo0]",
            // ports
            "localhost:",
            "localhost:+80",
            "localhost:-1",
            "localhost:65536",
            "localhost:80:80",
            "localhost:80 ",
            "localhost :80",
            "localhost:http",
            "localhost/",
            "http://localhost",
            "127.0.0.1, evil.example",
            "lo\u{212a}alhost",
        ] {
            assert_eq!(parse(raw), None, "{raw:?}");
        }
        assert_eq!(Loopback::parse(b"localhost\xff"), None);
    }

    /// `check` on a parsed request target and raw header lines.
    fn run(method: &str, target: &str, lines: &[(&'static str, &str)]) -> Result<(), Refusal> {
        let mut headers = HeaderMap::new();
        for (name, value) in lines {
            headers.append(*name, value.parse().expect("header value"));
        }
        check(
            &method.parse().expect("method"),
            &target.parse().expect("target"),
            &headers,
        )
    }

    fn refused(result: Result<(), Refusal>) -> &'static str {
        result.expect_err("refused").header
    }

    /// The authority comes from the request target too (absolute-form,
    /// which is also how HTTP/2's `:authority` arrives): either source may
    /// name the server, and both must agree.
    #[test]
    fn target_authority_and_host_must_agree() {
        assert_eq!(run("GET", "http://127.0.0.1:7878/", &[]), Ok(()));
        let host = [("host", "127.0.0.1:7878")];
        assert_eq!(run("GET", "http://127.0.0.1:7878/", &host), Ok(()));
        for target in [
            "http://evil.example/",
            "http://localhost@evil.example/",
            "http://user@127.0.0.1:7878/",
            "http://127.0.0.1:7879/",
            "http://localhost:7878/",
        ] {
            assert_eq!(refused(run("GET", target, &host)), "Host", "{target}");
        }
        assert_eq!(
            refused(run("GET", "http://evil.example/", &[])),
            "Host",
            "absolute-form alone is checked"
        );
        assert_eq!(
            refused(run("GET", "http://127.0.0.1/", &[("host", "evil.example")])),
            "Host"
        );
    }

    #[test]
    fn missing_and_repeated_hosts_are_refused() {
        assert_eq!(refused(run("GET", "/", &[])), "Host");
        let host = ("host", "127.0.0.1");
        assert_eq!(refused(run("GET", "/", &[host, host])), "Host");
        let evil = ("host", "evil.example");
        assert_eq!(refused(run("GET", "/", &[host, evil])), "Host");
        assert_eq!(refused(run("GET", "/", &[evil, host])), "Host");
    }

    #[test]
    fn origin_is_compared_with_the_host_on_writes_only() {
        let host = ("host", "localhost:7878");
        let with = |method: &str, origin: &str| run(method, "/", &[host, ("origin", origin)]);
        for method in ["POST", "PUT", "PATCH", "DELETE", "TRACE", "PURGE"] {
            assert_eq!(run(method, "/", &[host]), Ok(()), "{method}");
            assert_eq!(with(method, "http://localhost:7878"), Ok(()), "{method}");
            for origin in [
                "",
                "null",
                "http://evil.example",
                "http://localhost",
                "http://localhost:3000",
                "http://127.0.0.1:7878",
                "https://localhost:7878",
                "http://localhost:7878/",
                "http://localhost:7878.evil.example",
                "http://evil@localhost:7878",
                "localhost:7878",
                "http://http://localhost:7878",
                "http://localhost:7878 http://localhost:7878",
            ] {
                assert_eq!(
                    refused(with(method, origin)),
                    "Origin",
                    "{method} {origin:?}"
                );
            }
        }
        for method in ["GET", "HEAD", "OPTIONS"] {
            assert_eq!(with(method, "http://evil.example"), Ok(()), "{method}");
        }
        // Method names are case-sensitive: `get` is not GET.
        assert_eq!(refused(with("get", "http://evil.example")), "Origin");

        let own = ("origin", "http://localhost:7878");
        assert_eq!(refused(run("POST", "/", &[host, own, own])), "Origin");
        // `http` without a port is port 80, however either side spells it.
        let origin = ("origin", "http://localhost:80");
        assert_eq!(run("POST", "/", &[("host", "localhost"), origin]), Ok(()));
        let origin = ("origin", "http://localhost");
        assert_eq!(
            run("POST", "/", &[("host", "localhost:80"), origin]),
            Ok(())
        );
    }

    #[test]
    fn refusals_name_the_header_and_the_accepted_forms() {
        assert_eq!(
            run("GET", "/", &[("host", "evil.example:7878")])
                .expect_err("refused")
                .to_string(),
            "refused: the `Host` header must be one of `127.0.0.1`, `localhost`, `[::1]`, \
             with any port — got `evil.example:7878`"
        );
        assert_eq!(
            run("GET", "/", &[]).expect_err("refused").to_string(),
            "refused: the `Host` header must be one of `127.0.0.1`, `localhost`, `[::1]`, \
             with any port — got none"
        );
        let lines = [("host", "LOCALHOST:7878"), ("origin", "null")];
        assert_eq!(
            run("POST", "/", &lines).expect_err("refused").to_string(),
            "refused: the `Origin` header of a write must be `http://localhost:7878` or \
             absent — got `null`"
        );
    }
}
