//! TCK-w7ea: the deterministic xorshift64* behind the in-crate property
//! tests of private parsers (`questions::parse_batch`,
//! `search::title_query`, `git_state::parse_packed_refs`). The same
//! generator as `tests/fuzz_parsers.rs` (integration tests cannot share
//! in-crate test code): seedable, no deps, a failure replays exactly.

/// Iterations per in-crate property (kept at 10⁴ so `cargo test --lib`
/// stays fast; the integration harness carries the heavy budgets).
pub(crate) const ITERATIONS: u64 = 10_000;

pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Rng {
        Rng(seed | 1)
    }
    pub(crate) fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub(crate) fn below(&mut self, bound: usize) -> usize {
        (self.next_u64() % bound as u64) as usize
    }
    pub(crate) fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
    /// Byte-level mutation of `text`: splice dictionary tokens in, delete
    /// slices, insert random chars — the result is always valid UTF-8.
    pub(crate) fn mutate(&mut self, text: &str, tokens: &[&str]) -> String {
        let mut chars: Vec<char> = text.chars().collect();
        for _ in 0..=self.below(4) {
            let at = self.below(chars.len() + 1);
            let len = self.below((chars.len() - at).min(12) + 1);
            match self.below(3) {
                0 => {
                    let token: Vec<char> = self.pick(tokens).chars().collect();
                    chars.splice(at..at + len, token);
                }
                1 => {
                    chars.drain(at..at + len);
                }
                _ => {
                    let ch = char::from_u32(self.next_u64() as u32 % 0x3000).unwrap_or('?');
                    chars.insert(at, ch);
                }
            }
        }
        chars.into_iter().collect()
    }
}
