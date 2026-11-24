//! How long a claim's lease runs (TCK-6whs, SPEC §4.1 "Leases"): the
//! duration text of `--ttl` and `claim_ttl`, and the project default. The
//! lease itself is `model::Lease`, its writes are `store/leases.rs`.

use crate::error::{ErrorKind, TicketError};
use crate::project::config::read_config;
use crate::project::resolution::ResolvedProject;

/// The longest lease: 30 days.
const TTL_MAX_SECS: i64 = 30 * 24 * 60 * 60;

/// A duration in seconds: a whole number and one unit (`90s`, `30m`, `4h`,
/// `2d`). `what` names it in the message (`--ttl`).
pub fn parse_ttl(what: &str, text: &str) -> Result<i64, TicketError> {
    let invalid = |problem: &str| {
        TicketError::new(
            ErrorKind::Invalid,
            format!(
                "{what} {text:?} {problem} — a whole number and a unit, s, m, h or d, at most \
                 30d: 30m, 4h, 2d"
            ),
        )
    };
    let unit = match text.chars().last() {
        Some('s') => 1,
        Some('m') => 60,
        Some('h') => 60 * 60,
        Some('d') => 24 * 60 * 60,
        _ => return Err(invalid("is not a duration")),
    };
    let number = &text[..text.len() - 1];
    if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(invalid("is not a duration"));
    }
    match number
        .parse::<i64>()
        .ok()
        .and_then(|number| number.checked_mul(unit))
    {
        Some(0) => Err(invalid("is no time at all")),
        Some(secs) if secs <= TTL_MAX_SECS => Ok(secs),
        _ => Err(invalid("is too long")),
    }
}

/// The lease of a new claim by `actor`: the one asked for, else for an agent
/// the project's `claim_ttl`. A human's claim has a lease only when asked for.
pub(crate) fn claim_ttl(
    resolved: &ResolvedProject,
    actor: &str,
    asked: Option<i64>,
) -> Result<Option<i64>, TicketError> {
    if asked.is_some() || !crate::actor::is_agent(actor) {
        return Ok(asked);
    }
    read_config(&resolved.root)?
        .and_then(|config| config.claim_ttl)
        .map(|text| parse_ttl("claim_ttl in .ticket/config.toml:", &text))
        .transpose()
}

/// A `--ttl` argument (or the API's `ttl`), when given.
pub(crate) fn asked_ttl(text: Option<&str>) -> Result<Option<i64>, TicketError> {
    text.map(|text| parse_ttl("--ttl", text)).transpose()
}

#[cfg(test)]
mod tests {
    use super::parse_ttl;

    #[test]
    fn a_ttl_is_a_whole_number_and_a_unit() {
        for (text, secs) in [
            ("1s", 1),
            ("90s", 90),
            ("30m", 1800),
            ("4h", 14_400),
            ("2d", 172_800),
            ("30d", 2_592_000),
        ] {
            assert_eq!(parse_ttl("--ttl", text).unwrap(), secs, "{text}");
        }
        for text in [
            "",
            "h",
            "2",
            "0m",
            "-1h",
            "+1h",
            "1.5h",
            "1h30m",
            "2 h",
            "31d",
            "2H",
            "é",
            "99999999999999999999d",
            "200000000000000000d",
        ] {
            assert!(parse_ttl("--ttl", text).is_err(), "{text:?}");
        }
    }
}
