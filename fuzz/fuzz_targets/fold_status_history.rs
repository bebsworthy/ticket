#![no_main]

use libfuzzer_sys::fuzz_target;

// TCK-0130: the history.log fold — never panics on any bytes, and what it
// accepts is a fixed point of its own render.
fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    if let Ok(folded) = ticket::model::fold_status_history(&text, "todo") {
        let rendered: String = folded.iter().map(|e| format!("{}\n", e.token())).collect();
        assert_eq!(
            ticket::model::fold_status_history(&rendered, "todo").ok(),
            Some(folded)
        );
    }
});
