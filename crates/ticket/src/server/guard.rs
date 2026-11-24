//! The request boundary (SPEC §7 "Request boundary", TCK-s46e).
//!
//! `ticket serve` binds loopback and has no auth, so any page the human's
//! browser shows can send it requests. Two checks run before every route —
//! the API, the SSE feed and the static files — so a refused request
//! reaches no handler, opens no project and writes nothing:
//!
//! - **`Host`**, on every method: a loopback name or one the user listed
//!   ([`AllowedHosts`], TCK-vrm8), with any port. A DNS rebinding page is
//!   same-origin with us under its own name, so the name is the only thing
//!   that gives it away.
//! - **`Origin`**, on every method but GET, HEAD and OPTIONS: `http://` +
//!   the request's own host, or absent. A cross-site POST needs no CORS
//!   preflight; browsers always send `Origin` on it, curl and scripts
//!   never do. Under a listed name `https://` is ours too: what brings the
//!   request here may end TLS, and the server sees http either way.
//!
//! An ambiguous request (repeated header, request target and `Host` naming
//! different servers) is refused, never interpreted.

use std::fmt;

use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, Method, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::Response;
use serde_json::json;

use super::allowed_hosts::{AllowedHosts, SETTING};
use super::api::raw_error_response;
use super::AppState;

/// The names a request may always address the server by, with any port: an
/// SSH forward or the Vite proxy changes the port, never the name.
const LOOPBACK_NAMES: [&str; 3] = ["127.0.0.1", "localhost", "[::1]"];

/// A URL scheme: its prefix, and the port an authority without one means.
#[derive(Debug, Clone, Copy)]
struct Scheme {
    prefix: &'static str,
    port: u16,
}

const HTTP: Scheme = Scheme {
    prefix: "http://",
    port: 80,
};
const HTTPS: Scheme = Scheme {
    prefix: "https://",
    port: 443,
};

/// The middleware over the whole router.
pub(super) async fn guard(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let allowed = &state.allowed_hosts;
    match check(request.method(), request.uri(), request.headers(), allowed) {
        Ok(()) => next.run(request).await,
        Err(refusal) => {
            tracing::warn!("{} {}: {refusal}", request.method(), request.uri().path());
            refusal.response()
        }
    }
}

/// An authority that names this server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Authority<'a> {
    /// As the server spells it: lower case.
    name: &'a str,
    /// From [`AllowedHosts`], not [`LOOPBACK_NAMES`].
    listed: bool,
    port: Option<u16>,
}

impl<'a> Authority<'a> {
    /// `name` or `name:port`, the whole string: no userinfo, no trailing
    /// dot, no empty port, no other spelling of the address.
    fn parse(raw: &[u8], allowed: &'a AllowedHosts) -> Option<Authority<'a>> {
        let raw = std::str::from_utf8(raw).ok()?;
        let loopback = LOOPBACK_NAMES.into_iter().map(|name| (name, false));
        let listed = allowed.names().iter().map(|name| (name.as_str(), true));
        loopback.chain(listed).find_map(|(name, listed)| {
            let (head, rest) = raw.split_at_checked(name.len())?;
            if !head.eq_ignore_ascii_case(name) {
                return None;
            }
            let port = match rest.strip_prefix(':') {
                None if rest.is_empty() => None,
                // `u16::from_str` alone would take a leading `+`.
                Some(digits) if digits.bytes().all(|byte| byte.is_ascii_digit()) => {
                    Some(digits.parse().ok()?)
                }
                _ => return None,
            };
            Some(Authority { name, listed, port })
        })
    }

    /// The same name and port, as authorities of `scheme`.
    fn same(self, other: Authority<'_>, scheme: Scheme) -> bool {
        let port = |authority: Authority<'_>| authority.port.unwrap_or(scheme.port);
        self.name == other.name && port(self) == port(other)
    }

    /// The schemes a browser may have reached this name by.
    fn schemes(self) -> &'static [Scheme] {
        match self.listed {
            true => &[HTTP, HTTPS],
            false => &[HTTP],
        }
    }

    /// Whether `origin` is the origin of a page of this server.
    fn is_origin(self, origin: &[u8], allowed: &AllowedHosts) -> bool {
        self.schemes().iter().any(|scheme| {
            origin
                .strip_prefix(scheme.prefix.as_bytes())
                .and_then(|rest| Authority::parse(rest, allowed))
                .is_some_and(|origin| origin.same(self, *scheme))
        })
    }

    /// The origins [`Self::is_origin`] accepts, as browsers spell them.
    fn origins(self) -> Vec<String> {
        let origin = |scheme: &Scheme| match self.port {
            Some(port) if port != scheme.port => format!("{}{}:{port}", scheme.prefix, self.name),
            _ => format!("{}{}", scheme.prefix, self.name),
        };
        self.schemes().iter().map(origin).collect()
    }
}

/// Why a request was refused: the offending header, what it carried, what
/// it may carry.
#[derive(Debug, PartialEq, Eq)]
struct Refusal {
    header: &'static str,
    got: Vec<String>,
    /// Never the listed names: a rebinding page can read its refusal.
    accepted: Vec<String>,
}

impl Refusal {
    fn host(got: Vec<String>) -> Refusal {
        Refusal {
            header: "Host",
            got,
            accepted: LOOPBACK_NAMES.map(String::from).to_vec(),
        }
    }

    fn origin(got: Vec<String>, server: Authority<'_>) -> Refusal {
        Refusal {
            header: "Origin",
            got,
            accepted: server.origins(),
        }
    }

    /// 403 `forbidden` in the house envelope: like the routing 404/405, an
    /// HTTP-only code with no `ErrorKind` twin.
    fn response(&self) -> Response {
        raw_error_response(
            StatusCode::FORBIDDEN,
            "forbidden",
            self.to_string(),
            json!({ "header": self.header, "got": self.got, "accepted": self.accepted }),
        )
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let got = match self.got.as_slice() {
            [] => "none".to_string(),
            values => format!("`{}`", values.join("` and `")),
        };
        let accepted = self.accepted.join("`, `");
        if self.header == "Origin" {
            write!(
                f,
                "refused: the `Origin` header of a write must be `{accepted}` or absent — got {got}"
            )
        } else {
            write!(
                f,
                "refused: the `Host` header must be one of `{accepted}`, with any port, or a \
                 name listed as {SETTING} — got {got}"
            )
        }
    }
}

/// Both checks (module docs), pure.
fn check(
    method: &Method,
    uri: &Uri,
    headers: &HeaderMap,
    allowed: &AllowedHosts,
) -> Result<(), Refusal> {
    let server = check_host(uri, headers, allowed)?;
    if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return Ok(());
    }
    let origins: Vec<&[u8]> = values(headers, &header::ORIGIN);
    let own = match origins.as_slice() {
        [] => true,
        [origin] => server.is_origin(origin, allowed),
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
fn check_host<'a>(
    uri: &Uri,
    headers: &HeaderMap,
    allowed: &'a AllowedHosts,
) -> Result<Authority<'a>, Refusal> {
    let hosts = values(headers, &header::HOST);
    let target = uri
        .authority()
        .map(|authority| authority.as_str().as_bytes());
    let mut named = hosts.clone();
    named.extend(target);
    let parsed: Option<Vec<Authority<'_>>> = named
        .iter()
        .map(|raw| Authority::parse(raw, allowed))
        .collect();
    // A repeated `Host` is malformed (RFC 9112 §3.2) even when equal.
    match parsed.as_deref() {
        Some([server, rest @ ..])
            if hosts.len() <= 1 && rest.iter().all(|other| other.same(*server, HTTP)) =>
        {
            Ok(*server)
        }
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

    fn none() -> AllowedHosts {
        AllowedHosts::default()
    }

    /// `my-mac` beside the full name: one is a prefix of the other.
    fn listed() -> AllowedHosts {
        let text = r#"allowed_hosts = ["my-mac", "my-mac.example.ts.net"]"#;
        AllowedHosts::parse(text).expect("allowed hosts")
    }

    /// Without `allowed_hosts`.
    fn parse(raw: &str) -> Option<(String, Option<u16>)> {
        Authority::parse(raw.as_bytes(), &none()).map(|parsed| {
            assert!(!parsed.listed, "{raw:?}");
            (parsed.name.to_string(), parsed.port)
        })
    }

    #[test]
    fn loopback_names_parse_with_any_port() {
        let name = |name: &str, port| Some((name.to_string(), port));
        assert_eq!(parse("127.0.0.1"), name("127.0.0.1", None));
        assert_eq!(parse("127.0.0.1:7878"), name("127.0.0.1", Some(7878)));
        assert_eq!(parse("localhost:80"), name("localhost", Some(80)));
        assert_eq!(parse("LocalHost:5173"), name("localhost", Some(5173)));
        assert_eq!(parse("[::1]"), name("[::1]", None));
        assert_eq!(parse("[::1]:65535"), name("[::1]", Some(65535)));
    }

    #[test]
    fn everything_else_does_not_parse() {
        for raw in [
            "",
            ":7878",
            "evil.example",
            "my-mac.example.ts.net",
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
        assert_eq!(Authority::parse(b"localhost\xff", &none()), None);
    }

    #[test]
    fn listed_names_parse_with_any_port_and_exactly() {
        let allowed = listed();
        let parse = |raw: &str| {
            Authority::parse(raw.as_bytes(), &allowed)
                .map(|parsed| (parsed.name.to_string(), parsed.port, parsed.listed))
        };
        let full = "my-mac.example.ts.net";
        let name = |name: &str, port| Some((name.to_string(), port, true));
        assert_eq!(parse(full), name(full, None));
        assert_eq!(parse("my-mac.example.ts.net:7878"), name(full, Some(7878)));
        assert_eq!(parse("MY-Mac.Example.TS.net:443"), name(full, Some(443)));
        assert_eq!(parse("my-mac:80"), name("my-mac", Some(80)));
        let loopback = Some(("localhost".to_string(), Some(1), false));
        assert_eq!(parse("localhost:1"), loopback);
        for raw in [
            "example.ts.net",
            "ts.net",
            "my-mac.example",
            "my-mac.example.ts",
            "evil.my-mac.example.ts.net",
            "evil-my-mac.example.ts.net",
            "my-mac.example.ts.net.evil.example",
            "my-mac.example.ts.net-evil.example",
            "my-mac.example.ts.network",
            "my-macxexample.ts.net",
            "my-mac.evil.example",
            "my-mac.example.ts.net.",
            "my-mac.example.ts.net.:7878",
            "my-mac.",
            ".my-mac.example.ts.net",
            "evil.example@my-mac.example.ts.net",
            "my-mac.example.ts.net@evil.example",
            "my-mac.example.ts.net:80@evil.example",
            "my-mac.example.ts.net:",
            "my-mac.example.ts.net:+80",
            "my-mac.example.ts.net:65536",
            "my-mac.example.ts.net:80:80",
            "my-mac.example.ts.net:http",
            "my-mac.example.ts.net ",
            " my-mac.example.ts.net",
            "my-mac.example.ts.net\t",
            "my-mac.example.ts.net/",
            "http://my-mac.example.ts.net",
            "my-mac.example.ts.net, evil.example",
            "[my-mac.example.ts.net]",
            "my%2dmac.example.ts.net",
            // look-alikes: a full-width dot, a Cyrillic letter, a Kelvin sign
            "my-mac\u{ff0e}example.ts.net",
            "my-m\u{430}c.example.ts.net",
            "my-mac.example.ts.net\u{212a}",
            "xn--my-mc-7cd.example.ts.net",
        ] {
            assert_eq!(parse(raw), None, "{raw:?}");
        }
    }

    /// `check` on a parsed request target and raw header lines.
    fn run(method: &str, target: &str, lines: &[(&'static str, &str)]) -> Result<(), Refusal> {
        run_with(&none(), method, target, lines)
    }

    fn run_with(
        allowed: &AllowedHosts,
        method: &str,
        target: &str,
        lines: &[(&'static str, &str)],
    ) -> Result<(), Refusal> {
        let mut headers = HeaderMap::new();
        for (name, value) in lines {
            headers.append(*name, value.parse().expect("header value"));
        }
        check(
            &method.parse().expect("method"),
            &target.parse().expect("target"),
            &headers,
            allowed,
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

    /// A listed name may be reached over TLS that ends before us. The port
    /// is the origin's own: without one, what its scheme means.
    #[test]
    fn listed_names_take_http_and_https_origins_of_their_own() {
        let allowed = listed();
        let name = "my-mac.example.ts.net";
        let write = |host: &str, origin: &str| {
            let lines = [("host", host), ("origin", origin)];
            run_with(&allowed, "POST", "/", &lines)
        };
        for (port, origin) in [
            ("", "http://my-mac.example.ts.net"),
            ("", "http://my-mac.example.ts.net:80"),
            ("", "https://my-mac.example.ts.net"),
            ("", "https://my-mac.example.ts.net:443"),
            (":80", "http://my-mac.example.ts.net"),
            (":443", "https://my-mac.example.ts.net"),
            (":7878", "http://my-mac.example.ts.net:7878"),
            (":7878", "https://my-mac.example.ts.net:7878"),
            (":7878", "http://My-Mac.example.ts.net:7878"),
        ] {
            let host = format!("{name}{port}");
            assert_eq!(write(&host, origin), Ok(()), "{host} {origin}");
        }
        for (port, origin) in [
            ("", ""),
            ("", "null"),
            ("", "my-mac.example.ts.net"),
            ("", "ftp://my-mac.example.ts.net"),
            ("", "https:/my-mac.example.ts.net"),
            ("", "https://my-mac.example.ts.net/"),
            ("", "https://my-mac.example.ts.net."),
            ("", "https://my-mac.example.ts.net:7878"),
            ("", "https://my-mac.example.ts.net:80"),
            ("", "http://my-mac.example.ts.net:443"),
            ("", "https://evil.my-mac.example.ts.net"),
            ("", "https://my-mac.example.ts.net.evil.example"),
            ("", "https://my-mac.example.ts.net@evil.example"),
            ("", "https://evil.example"),
            // Another accepted name is another origin.
            ("", "https://my-mac"),
            ("", "http://localhost"),
            (":80", "https://my-mac.example.ts.net"),
            (":443", "http://my-mac.example.ts.net"),
            (":7878", "http://my-mac.example.ts.net"),
            (":7878", "https://my-mac.example.ts.net"),
            (":7878", "http://my-mac.example.ts.net:3000"),
        ] {
            let host = format!("{name}{port}");
            assert_eq!(refused(write(&host, origin)), "Origin", "{host} {origin}");
        }
        let host = ("host", name);
        let own = ("origin", "https://my-mac.example.ts.net");
        let lines = [host, own, own];
        assert_eq!(refused(run_with(&allowed, "PUT", "/", &lines)), "Origin");
        assert_eq!(run_with(&allowed, "DELETE", "/", &[host]), Ok(()));
        // The listed names widen nothing else.
        assert_eq!(refused(write("localhost", "https://localhost")), "Origin");
        assert_eq!(
            refused(write("localhost:443", "https://localhost")),
            "Origin"
        );
        assert_eq!(
            refused(write("localhost", &format!("http://{name}"))),
            "Origin"
        );
        assert_eq!(refused(write("other.example.ts.net", "")), "Host");
    }

    #[test]
    fn listed_names_agree_across_target_and_host() {
        let allowed = listed();
        let host = ("host", "my-mac.example.ts.net:7878");
        let get = |target: &str, lines: &[_]| run_with(&allowed, "GET", target, lines);
        assert_eq!(get("http://my-mac.example.ts.net:7878/", &[host]), Ok(()));
        assert_eq!(get("http://my-mac.example.ts.net:7878/", &[]), Ok(()));
        for target in [
            "http://my-mac.example.ts.net/",
            "http://my-mac:7878/",
            "http://localhost:7878/",
            "http://evil.example/",
            "http://user@my-mac.example.ts.net:7878/",
        ] {
            assert_eq!(refused(get(target, &[host])), "Host", "{target}");
        }
        assert_eq!(refused(get("/", &[host, host])), "Host");
        let local = ("host", "localhost:7878");
        assert_eq!(refused(get("/", &[host, local])), "Host");
        assert_eq!(refused(get("/", &[local, host])), "Host");
    }

    #[test]
    fn refusals_name_the_header_and_the_accepted_forms() {
        assert_eq!(
            run("GET", "/", &[("host", "evil.example:7878")])
                .expect_err("refused")
                .to_string(),
            "refused: the `Host` header must be one of `127.0.0.1`, `localhost`, `[::1]`, \
             with any port, or a name listed as `allowed_hosts` in ~/.config/ticket/serve.toml — got \
             `evil.example:7878`"
        );
        assert_eq!(
            run("GET", "/", &[]).expect_err("refused").to_string(),
            "refused: the `Host` header must be one of `127.0.0.1`, `localhost`, `[::1]`, \
             with any port, or a name listed as `allowed_hosts` in ~/.config/ticket/serve.toml — got \
             none"
        );
        // The listed names stay out of it.
        assert_eq!(
            run_with(&listed(), "GET", "/", &[("host", "evil.example")]),
            run("GET", "/", &[("host", "evil.example")])
        );
        let lines = [("host", "LOCALHOST:7878"), ("origin", "null")];
        assert_eq!(
            run("POST", "/", &lines).expect_err("refused").to_string(),
            "refused: the `Origin` header of a write must be `http://localhost:7878` or \
             absent — got `null`"
        );
        let lines = [("host", "my-mac:7878"), ("origin", "null")];
        assert_eq!(
            run_with(&listed(), "POST", "/", &lines)
                .expect_err("refused")
                .to_string(),
            "refused: the `Origin` header of a write must be `http://my-mac:7878`, \
             `https://my-mac:7878` or absent — got `null`"
        );
    }
}
