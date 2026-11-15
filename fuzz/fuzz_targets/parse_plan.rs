#![no_main]

use libfuzzer_sys::fuzz_target;
use ticket::plan::ParsedStream;

// TCK-w7ea: the `plan set` input. Invariants: no panic on any bytes; a
// rejection is a line-numbered `Invalid`; an accepted plan rendered in
// the plain form (`## name after a, b` / `- ID`) parses back to the same
// streams (line numbers aside). Mirrored on stable by
// `fuzz_target_property("parse_plan")` (crates/ticket/tests/fuzz_parsers.rs,
// which also carries `render_plan`/`plan_shape`) — keep the two in step.

fn render_plan(streams: &[ParsedStream]) -> String {
    let mut out = String::new();
    for stream in streams {
        out.push_str(&format!("## {}", stream.name));
        if !stream.after.is_empty() {
            out.push_str(&format!(" after {}", stream.after.join(", ")));
        }
        out.push('\n');
        for item in &stream.items {
            out.push_str(&format!("- {}\n", item.id));
        }
    }
    out
}

type PlanShape = Vec<(String, Vec<String>, Vec<String>)>;

fn plan_shape(streams: &[ParsedStream]) -> PlanShape {
    streams
        .iter()
        .map(|stream| {
            (
                stream.name.clone(),
                stream.after.clone(),
                stream.items.iter().map(|item| item.id.clone()).collect(),
            )
        })
        .collect()
}

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    match ticket::plan::parse_plan(&text) {
        Ok(streams) => {
            let again = ticket::plan::parse_plan(&render_plan(&streams));
            assert_eq!(
                again.ok().map(|again| plan_shape(&again)),
                Some(plan_shape(&streams)),
                "an accepted plan round-trips"
            );
        }
        Err(err) => assert!(
            err.kind == ticket::error::ErrorKind::Invalid && err.message.starts_with("line "),
            "{err:?}"
        ),
    }
});
