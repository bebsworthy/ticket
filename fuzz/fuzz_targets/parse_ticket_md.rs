#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // Invariants (TCK-0031): no panic, no hang, result Ok or an error
    // carrying a position / known semantic class. `dir_id` is constant:
    // id/dir mismatch is one of the known classes.
    let _ = ticket::mirror::import::parse_ticket_md(data, "TCK-0001");
});
