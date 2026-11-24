#![no_main]

use libfuzzer_sys::fuzz_target;
use ticket::streams::ParsedStream;

// TCK-w7ea: the `stream set` input. Invariants: no panic on any bytes; a
// rejection is a line-numbered `Invalid`; an accepted input rendered in
// the plain form (`## name after a, b` / `- ID`) parses back to the same
// streams (line numbers aside). Mirrored on stable by
// `fuzz_target_property("parse_streams")` (crates/ticket/tests/engine/fuzz.rs,
// which also carries `render_streams`/`stream_shape`) — keep the two in step.

fn render_streams(streams: &[ParsedStream]) -> String {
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

type StreamShape = Vec<(String, Vec<String>, Vec<String>)>;

fn stream_shape(streams: &[ParsedStream]) -> StreamShape {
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
    match ticket::streams::parse_streams(&text) {
        Ok(streams) => {
            let again = ticket::streams::parse_streams(&render_streams(&streams));
            assert_eq!(
                again.ok().map(|again| stream_shape(&again)),
                Some(stream_shape(&streams)),
                "an accepted input round-trips"
            );
        }
        Err(err) => assert!(
            err.kind == ticket::error::ErrorKind::Invalid && err.message.starts_with("line "),
            "{err:?}"
        ),
    }
});
