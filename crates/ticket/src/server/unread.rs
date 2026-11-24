//! The part of a request body no one read (SPEC §7 "Request boundary",
//! TCK-s15v).
//!
//! An answer may come before its request's body: the guard's 403, a 404 or
//! 405, a handler that takes no body, the body limit. hyper then closes the
//! connection, and body bytes that arrive at a closed socket make the kernel
//! reset it. The reset can overtake the answer, so the client sees a network
//! error. So the rest of such a body is read and thrown away (RFC 9112 §9.6),
//! while the answer is already on its way: bounded in size and in time, for
//! the sender may be a hostile page. Past a bound the connection just closes.

use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::{Body, BodyDataStream, HttpBody};
use axum::extract::Request;
use axum::http::header;
use axum::middleware::Next;
use axum::response::Response;
use futures_util::{Stream, StreamExt};

/// More than this is not read out. A client with a larger body had better
/// send `Expect: 100-continue` (curl does, from 1 MiB).
const MAX_REST: usize = 1024 * 1024;

/// How long the rest may take. Below the server's shutdown deadline: a
/// stalled sender must not turn a clean stop into a forced one.
const MAX_TIME: Duration = Duration::from_secs(1);
const _: () = assert!(MAX_TIME.as_millis() < super::SHUTDOWN_DEADLINE.as_millis());

/// The middleware over the whole router, outside the guard.
pub(super) async fn read_out(request: Request, next: Next) -> Response {
    let expects = request.headers().contains_key(header::EXPECT);
    next.run(request.map(|body| {
        if body.is_end_stream() {
            return body;
        }
        Body::from_stream(Watched {
            rest: Some(body.into_data_stream()),
            withheld: expects,
        })
    }))
    .await
}

/// A request body that is read out if it is dropped before its end.
struct Watched {
    /// `None` once it ended or failed.
    rest: Option<BodyDataStream>,
    /// The client waits for `100 Continue` before it sends the body, and no
    /// one has asked for it. Reading it out would be asking.
    withheld: bool,
}

impl Stream for Watched {
    type Item = <BodyDataStream as Stream>::Item;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.withheld = false;
        let Some(rest) = &mut self.rest else {
            return Poll::Ready(None);
        };
        let polled = rest.poll_next_unpin(cx);
        if matches!(polled, Poll::Ready(None | Some(Err(_)))) {
            self.rest = None;
        }
        polled
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        let Some(mut rest) = self.rest.take() else {
            return;
        };
        if self.withheld || rest.is_end_stream() {
            return;
        }
        // No runtime, no connection to keep.
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move { discard(&mut rest, MAX_REST, MAX_TIME).await });
        }
    }
}

/// Read `rest` to its end and keep nothing. Stops after `max` bytes or
/// `time`, and does not start when the request declares more than `max`.
async fn discard(rest: &mut BodyDataStream, max: usize, time: Duration) {
    if HttpBody::size_hint(rest).lower() > max as u64 {
        return;
    }
    let read = async {
        let mut left = max;
        while let Some(Ok(chunk)) = rest.next().await {
            match left.checked_sub(chunk.len()) {
                Some(after) => left = after,
                None => return,
            }
        }
    };
    // Which bound ended it makes no difference.
    let _ = tokio::time::timeout(time, read).await;
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use futures_util::stream;

    use super::*;

    const LONG: Duration = Duration::from_secs(60);
    /// For what ends on its own.
    const SOON: Duration = Duration::from_secs(10);

    /// `chunks` chunks of 10 bytes, then nothing more and no end; and how
    /// many were asked for.
    fn endless(chunks: usize) -> (Body, Arc<AtomicUsize>) {
        let taken = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&taken);
        let sent = stream::iter(0..chunks).map(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            Ok::<_, std::io::Error>(vec![0_u8; 10])
        });
        (Body::from_stream(sent.chain(stream::pending())), taken)
    }

    fn rest(body: Body) -> BodyDataStream {
        body.into_data_stream()
    }

    #[tokio::test]
    async fn discarding_stops_past_the_size_bound() {
        let (body, taken) = endless(1000);
        let mut body = rest(body);
        let done = discard(&mut body, 35, LONG);
        tokio::time::timeout(SOON, done).await.expect("ends");
        assert_eq!(taken.load(Ordering::SeqCst), 4);
    }

    #[tokio::test]
    async fn discarding_stops_past_the_time_bound() {
        let (body, taken) = endless(2);
        let mut body = rest(body);
        let done = discard(&mut body, 1000, Duration::from_millis(20));
        tokio::time::timeout(SOON, done).await.expect("ends");
        assert_eq!(taken.load(Ordering::SeqCst), 2);
    }

    /// Declared: `Content-Length`, which a body in memory stands in for.
    #[tokio::test]
    async fn a_body_declared_too_long_is_not_read() {
        let mut body = rest(Body::from(vec![0_u8; 36]));
        discard(&mut body, 35, LONG).await;
        assert_eq!(body.next().await.expect("unread").expect("bytes").len(), 36);

        let mut body = rest(Body::from(vec![0_u8; 36]));
        discard(&mut body, 36, LONG).await;
        assert!(body.next().await.is_none(), "read out");
    }
}
