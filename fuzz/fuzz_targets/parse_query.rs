#![no_main]

use libfuzzer_sys::fuzz_target;
use ticket::query::parse::{parse, MAX_BYTES};

// TCK-yj16: the query language. Invariants: no panic on any text, a query
// that is read prints as one that reads the same, and an error stands on a
// character.
fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    match parse(&text) {
        Ok(query) => {
            let mut end = 0;
            for term in &query.terms {
                assert!(end <= term.span.start && text.get(term.span.clone()).is_some());
                end = term.span.end;
            }
            // Escapes may make it too long.
            let printed = query.to_string();
            if printed.len() <= MAX_BYTES {
                assert_eq!(parse(&printed), Ok(query));
            }
        }
        Err(err) => {
            assert!(text.is_char_boundary(err.position));
            let _ = err.in_query(&text);
        }
    }
});
