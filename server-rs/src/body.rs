//! A request's body, and what happens to the rest of it when the answer comes early.

use std::pin::Pin;
use std::task::{Context, Poll};

use axum::body::{Body, Bytes};
use http_body_util::BodyExt;
use hyper::body::{Frame, SizeHint};
use tokio::runtime::Handle;

/// The body of a request that may be a large file, or is on its way to the Python server.
///
/// The answer can come before the whole body was read, such as a 413 for a file that is too large,
/// or the Python server can die while it reads. A client that is still sending then sees a broken
/// connection instead of the answer, unless someone reads the rest. So the rest is read, and thrown
/// away.
pub struct UploadBody {
    body: Body,
}

impl UploadBody {
    pub fn new(body: Body) -> Self {
        Self { body }
    }
}

impl Drop for UploadBody {
    fn drop(&mut self) {
        if hyper::body::Body::is_end_stream(&self.body) {
            return;
        }
        // There is no runtime left once the front door is stopping.
        if let Ok(runtime) = Handle::try_current() {
            let mut rest = std::mem::take(&mut self.body);
            runtime.spawn(async move { while let Some(Ok(_)) = rest.frame().await {} });
        }
    }
}

impl hyper::body::Body for UploadBody {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        Pin::new(&mut self.body).poll_frame(context)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    // The declared length, so the Python server is told it too.
    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}
