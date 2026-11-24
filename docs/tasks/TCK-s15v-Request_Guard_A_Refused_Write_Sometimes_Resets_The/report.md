## Result
The cause was on the server: it answered without reading the request body, hyper stopped reading and closed, and body bytes that arrived at the closed socket were answered with a reset. The test client, which writes head and body separately and reads to EOF, was right. `server/unread.rs`, one layer around the router, now reads out a body that was dropped before its end, while the answer is already on its way. Guard, existing tests and test client are unchanged.

| Request | Reset before | Reset after |
|---|---|---|
| Refused write, body 20 ms after the head | 200 of 200 | 0 of 200 |
| Refused write, 100 KiB in one write | 188 of 200 (189 in a second run) | 0 of 200 |
| Refused write, 900 KiB in one write | 189 of 200 (181 in a second run) | 0 of 200 |
| Host 403, 404, 405, GET with a body, POST to a static file (20 ms gap) | 200 of 200 each | 0 of 200 each |
| Refused write of 8 MiB; body limit with 24 MiB | 20 of 20 | 20 of 20 (past the bound) |

`cargo test --test server guard::`: 1 of 100 runs failed before, 0 of 200 after.

What the ticket feared is narrower on macOS loopback: the raw client always received the answer before the reset. curl got its 403 every time. Node's `fetch` lost the answer at 900 KB (1 of 20) and 8 MiB (6 of 20); after the fix, 0 of 20 at 900 KB.

## Decisions
### One layer for every early answer, not the guard alone
404, 405 and the routes that take no body had the same fault. Undo cost: low. Source: my call
### At most 1 MiB and 1 s, after the answer
Bounded because the sender may be a hostile page. 1 MiB covers documents, and curl asks first (`Expect`) above it; 1 s is below the 2 s shutdown deadline. A body declared larger is not read. Undo cost: low. Source: my call
### `Expect: 100-continue` is not drained
Reading would send `100 Continue` and invite the body. Undo cost: low. Source: my call

## Left out
Bodies past the bound can still be reset, so a refused upload of several MiB, or one over the 16 MiB body limit by more than 1 MiB, may still show a network error.

## Checked
`just check`, `cargo test --features embeddings`, `just e2e`, the 200 loop, the new `unread::` tests 60 times; the new tests fail without the layer, without the bounds and without the `Expect` rule. Not covered: Linux, a real browser against a refused write, a tunnel, the perf leg.
