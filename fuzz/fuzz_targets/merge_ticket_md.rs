#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // Invariants (TCK-0135): the merge driver core never panics on any
    // triple (split on 0xFF), and a clean result always parses. The
    // description merger is a stub: no git subprocess under the fuzzer.
    let mut parts = data.splitn(3, |byte| *byte == 0xFF);
    let base = parts.next().unwrap_or_default();
    let ours = parts.next().unwrap_or_default();
    let theirs = parts.next().unwrap_or_default();
    let mut body = |_: &str, o: &str, t: &str, _: usize| Ok((format!("{o}{t}"), true));
    if let ticket::mirror::merge::MergeOutcome::Merged { text, conflicts } =
        ticket::mirror::merge::merge_texts(base, ours, theirs, 7, &mut body)
    {
        if conflicts.is_empty() {
            assert!(ticket::mirror::import::parse_ticket_md_any(text.as_bytes()).is_ok());
        }
    }
});
