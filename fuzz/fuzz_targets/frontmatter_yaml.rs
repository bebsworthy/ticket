#![no_main();

use libfuzzer_sys::fuzz_target;

// The frontmatter YAML edge surface in isolation: arbitrary bytes are
// wrapped in the strict `---\n ... \n---\n` envelope shape (with the
// opening delimiter sometimes mangled — the strict-scan class) so the
// fuzzer spends its budget inside serde_yaml's edges rather than
// rediscovering the envelope.

fuzz_target!(|data: &[u8]| {
    let wrapped = format!("---\n{}\n---\n", String::from_utf8_lossy(data));
    let _ = ticket::mirror::import::parse_ticket_md(wrapped.as_bytes(), "TCK-0001");
    let mangled = format!("---\n{}", String::from_utf8_lossy(data));
    let _ = ticket::mirror::import::parse_ticket_md(mangled.as_bytes(), "TCK-0001");
});
