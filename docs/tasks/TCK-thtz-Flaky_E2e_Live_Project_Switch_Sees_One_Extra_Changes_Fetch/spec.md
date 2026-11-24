# Two flaky e2e families: find the cause, fix the right side

Method, for each failing test: reproduce it every time (a delayed response, a
delayed event, a MutationObserver on the rendered document, a request trace),
name the cause, then fix the side that is wrong.

1. `resilience.spec.ts`, live project switch. One of:
   - the `/changes` fetch is the RSB view's own (late first load, or the
     answer to an RSB event): the test waits for it before it clears its list;
   - it is caused by the RES event or a leftover of the RES feed: the app is
     fixed.
2. `comments.spec.ts` (a), (c), (g). If the app renders the same document and
   the same comments again after load, it must not replace the DOM: a reader's
   selection would be lost. Fix it there (an unchanged answer is no change). A
   render that does change something is legitimate: the test waits for the
   state it needs.

No sleeps, no retries, no weaker assertions.

Tests: the app side of a fix gets a unit test and an e2e test that fail
without it. Done when each affected test passes 100 repeats under load
(`--repeat-each`), `just check` and `just e2e` are green. A CHANGELOG line only
if the app changes.
