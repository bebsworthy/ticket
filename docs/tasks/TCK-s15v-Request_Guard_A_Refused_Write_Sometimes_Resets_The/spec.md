## Cause (measured on the code before the fix)

- The guard answers without reading the body. hyper 1.12 then polls the body once (`poll_drain_or_close_read`) and, if the rest is not there yet, stops reading and closes. Body bytes that arrive later meet a closed socket, and the kernel answers with a reset.
- The test client writes head and body separately and reads to EOF, so it fails when the server closes between the two writes. A 20 ms gap between them fails 200 of 200; a 100 KiB body in one write fails 188 of 200.
- Not the guard's alone: 404, 405, a GET with a body, the static files and the 16 MiB body limit do the same.

## What to build

One layer around the whole router, outside the guard (`server/unread.rs`): it wraps the request body, and when a body is dropped before its end, a task reads the rest and throws it away. The answer does not wait for it.

- Bounds: at most 1 MiB more and at most 1 s. A body that declares more than 1 MiB still to come is not read at all. Past a bound the connection closes as before this change, where a client that is still sending may see a reset.
- A request with `Expect: 100-continue` whose body nobody asked for is not read: the client waits for our answer and sends nothing.
- The guard is unchanged: a refused request reaches no handler, opens no project, writes nothing. Nothing read by the layer is kept.
- 1 s is below the 2 s shutdown deadline.

## Tests

- Refused write (Origin, Host), 404, 405, GET with a body, static: the client gets the whole answer and a clean EOF with the body sent after the answer, and with 900 KiB in one write.
- A stalled, a trickling and an endless chunked body: answered at once, closed within the bound; other requests are served meanwhile.
- Unit: the size bound, the declared-length skip, the time bound, `Expect`.
- The existing assertions stay as they are; the test client is not made tolerant.

Docs: SPEC §7 "Request boundary" (0.9.74), ARCHITECTURE, CHANGELOG.
