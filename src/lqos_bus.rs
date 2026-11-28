//! A read-only client of the lqosd bus (`/run/lqos/bus`). The bus is an internal LibreQoS
//! interface: the framing was verified on LibreQoS 3.0.7.202611272107 and can change.
//!
//! Framing: the client sends `LREQ` and the server answers `LREP`. Each body then has a header
//! of u64 LE `0`, u64 LE total length, and u32 LE first-chunk length. A longer body continues
//! in chunks, each with a u32 LE length. The body is CBOR.
use anyhow::Context;
use ciborium::Value;
use std::path::Path;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

/// The reply does not have the expected framing or content: the LibreQoS bus format changed.
#[derive(Debug)]
pub(crate) struct FormatError(pub(crate) String);

impl std::fmt::Display for FormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for FormatError {}

fn format_error(text: impl Into<String>) -> anyhow::Error {
    FormatError(text.into()).into()
}

/// The reply announces a body larger than `MAX_BODY`: more circuits than this reader allows.
#[derive(Debug)]
pub(crate) struct TooLarge(pub(crate) u64);

impl std::fmt::Display for TooLarge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the lqosd bus reply is too large ({} bytes)", self.0)
    }
}

impl std::error::Error for TooLarge {}

/// The largest reply body that the client reads. A live reply was about 509 bytes for each
/// circuit address (2026-11-28), so this holds about 65,000 addresses.
pub(crate) const MAX_BODY: u64 = 32 * 1024 * 1024;

/// Send one session with `requests` and return the `responses` in order.
pub(crate) async fn request(
    path: &Path,
    requests: Vec<Value>,
    limit: Duration,
) -> anyhow::Result<Vec<Value>> {
    tokio::time::timeout(limit, exchange(path, requests))
        .await
        .context("the lqosd bus did not answer in time")?
}

async fn exchange(path: &Path, requests: Vec<Value>) -> anyhow::Result<Vec<Value>> {
    let mut s = UnixStream::connect(path)
        .await
        .with_context(|| format!("cannot connect to {}", path.display()))?;
    s.write_all(b"LREQ").await?;
    let mut magic = [0u8; 4];
    s.read_exact(&mut magic).await?;
    if &magic != b"LREP" {
        return Err(format_error("the lqosd bus sent a wrong magic number"));
    }
    let mut body = Vec::new();
    let session = Value::Map(vec![(
        Value::Text("requests".into()),
        Value::Array(requests),
    )]);
    ciborium::into_writer(&session, &mut body)?;
    let mut out = Vec::with_capacity(20 + body.len());
    out.extend(0u64.to_le_bytes());
    out.extend((body.len() as u64).to_le_bytes());
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    s.write_all(&out).await?;
    let mut header = [0u8; 20];
    s.read_exact(&mut header).await?;
    let total = u64::from_le_bytes(header[8..16].try_into()?);
    let first = u64::from(u32::from_le_bytes(header[16..20].try_into()?));
    if total > MAX_BODY {
        return Err(TooLarge(total).into());
    }
    if first > total {
        return Err(format_error("the lqosd bus reply has a bad chunk length"));
    }
    let mut reply = vec![0u8; first as usize];
    s.read_exact(&mut reply).await?;
    while (reply.len() as u64) < total {
        let mut len = [0u8; 4];
        s.read_exact(&mut len).await?;
        let len = u64::from(u32::from_le_bytes(len));
        if reply.len() as u64 + len > total {
            return Err(format_error("the lqosd bus reply has a bad chunk length"));
        }
        let at = reply.len();
        reply.resize(at + len as usize, 0);
        s.read_exact(&mut reply[at..]).await?;
    }
    let value: Value = ciborium::from_reader(reply.as_slice())
        .map_err(|e| format_error(format!("the lqosd bus reply is not CBOR: {e}")))?;
    let Value::Map(pairs) = value else {
        return Err(format_error("the lqosd bus reply is not a map"));
    };
    pairs
        .into_iter()
        .find(|(k, _)| k.as_text() == Some("responses"))
        .and_then(|(_, v)| v.into_array().ok())
        .ok_or_else(|| format_error("the lqosd bus reply has no responses"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ciborium::Value;
    use std::path::PathBuf;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{UnixListener, UnixStream};

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    fn cbor(v: &Value) -> Vec<u8> {
        let mut out = Vec::new();
        ciborium::into_writer(v, &mut out).unwrap();
        out
    }

    fn map(pairs: Vec<(&str, Value)>) -> Value {
        Value::Map(
            pairs
                .into_iter()
                .map(|(k, v)| (Value::Text(k.into()), v))
                .collect(),
        )
    }

    /// The server side of one session: handshake, then the decoded request body.
    async fn read_request(s: &mut UnixStream) -> Value {
        let mut magic = [0u8; 4];
        s.read_exact(&mut magic).await.unwrap();
        assert_eq!(&magic, b"LREQ");
        s.write_all(b"LREP").await.unwrap();
        let mut h = [0u8; 20];
        s.read_exact(&mut h).await.unwrap();
        assert_eq!(u64::from_le_bytes(h[0..8].try_into().unwrap()), 0);
        let total = u64::from_le_bytes(h[8..16].try_into().unwrap()) as usize;
        assert_eq!(
            u32::from_le_bytes(h[16..20].try_into().unwrap()) as usize,
            total
        );
        let mut body = vec![0u8; total];
        s.read_exact(&mut body).await.unwrap();
        ciborium::from_reader(body.as_slice()).unwrap()
    }

    /// A reply body in chunks of at most `chunk` bytes, as lqosd sends it.
    async fn write_reply(s: &mut UnixStream, body: &[u8], chunk: usize) {
        let first = body.len().min(chunk);
        let mut out = Vec::new();
        out.extend(0u64.to_le_bytes());
        out.extend((body.len() as u64).to_le_bytes());
        out.extend((first as u32).to_le_bytes());
        out.extend(&body[..first]);
        for part in body[first..].chunks(chunk) {
            out.extend((part.len() as u32).to_le_bytes());
            out.extend(part);
        }
        s.write_all(&out).await.unwrap();
    }

    /// One listener in a new temporary folder; `serve` handles the first connection.
    async fn server<F, Fut>(serve: F) -> (tempfile::TempDir, PathBuf)
    where
        F: FnOnce(UnixStream) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = ()> + Send,
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bus");
        let listener = UnixListener::bind(&path).unwrap();
        tokio::spawn(async move {
            let (s, _) = listener.accept().await.unwrap();
            serve(s).await;
        });
        (dir, path)
    }

    fn responses(items: Vec<Value>) -> Vec<u8> {
        cbor(&map(vec![("responses", Value::Array(items))]))
    }

    #[tokio::test]
    async fn a_ping_round_trips_through_the_framing() {
        let (_d, sock) = server(|mut s| async move {
            let req = read_request(&mut s).await;
            let Value::Map(m) = &req else {
                panic!("not a map")
            };
            assert_eq!(m.len(), 1, "only the requests key, no persist");
            assert_eq!(
                req,
                map(vec![(
                    "requests",
                    Value::Array(vec![Value::Text("Ping".into())])
                )])
            );
            write_reply(&mut s, &responses(vec![Value::Text("Ack".into())]), 8192).await;
        })
        .await;
        let r = request(&sock, vec![Value::Text("Ping".into())], secs(2))
            .await
            .unwrap();
        assert_eq!(r, vec![Value::Text("Ack".into())]);
    }

    #[tokio::test]
    async fn a_reply_in_several_chunks_is_joined() {
        let big = Value::Text("x".repeat(10_200));
        let body = responses(vec![big.clone()]);
        assert!(body.len() > 8192);
        let (_d, sock) = server(move |mut s| async move {
            read_request(&mut s).await;
            write_reply(&mut s, &body, 8192).await;
        })
        .await;
        let r = request(&sock, vec![Value::Text("GetAllCircuits".into())], secs(2))
            .await
            .unwrap();
        assert_eq!(r, vec![big]);
    }

    #[tokio::test]
    async fn half_precision_floats_decode() {
        // CBOR f16: 0xf9 then 0x5060 (35.0) and 0x60b0 (600.0), in a two-item array.
        let mut body = cbor(&map(vec![("responses", Value::Array(vec![]))]));
        body.truncate(body.len() - 1);
        body.extend([0x81, 0x82, 0xf9, 0x50, 0x60, 0xf9, 0x60, 0xb0]);
        let (_d, sock) = server(move |mut s| async move {
            read_request(&mut s).await;
            write_reply(&mut s, &body, 8192).await;
        })
        .await;
        let r = request(&sock, vec![], secs(2)).await.unwrap();
        let Value::Array(a) = &r[0] else {
            panic!("not an array: {r:?}")
        };
        assert_eq!(a.as_slice(), [Value::Float(35.0), Value::Float(600.0)]);
    }

    #[tokio::test]
    async fn a_wrong_magic_is_an_error() {
        let (_d, sock) = server(|mut s| async move {
            let mut magic = [0u8; 4];
            s.read_exact(&mut magic).await.unwrap();
            s.write_all(b"NOPE").await.unwrap();
        })
        .await;
        let e = request(&sock, vec![], secs(2)).await.unwrap_err();
        assert!(e.to_string().contains("magic"), "{e}");
        assert!(e.downcast_ref::<FormatError>().is_some());
    }

    #[tokio::test]
    async fn a_body_over_the_limit_is_rejected_before_reading() {
        let (_d, sock) = server(|mut s| async move {
            read_request(&mut s).await;
            let mut h = Vec::new();
            h.extend(0u64.to_le_bytes());
            h.extend((MAX_BODY + 1).to_le_bytes());
            h.extend(8192u32.to_le_bytes());
            s.write_all(&h).await.unwrap();
            tokio::time::sleep(secs(5)).await;
        })
        .await;
        let e = request(&sock, vec![], secs(2)).await.unwrap_err();
        assert!(e.to_string().contains("too large"), "{e}");
        assert!(
            e.downcast_ref::<TooLarge>().is_some(),
            "not a format error: {e}"
        );
        assert!(e.downcast_ref::<FormatError>().is_none());
    }

    // The limit holds the measured reply of 60,000 addresses. Live 2026-11-28: 14_256 bytes for
    // 28 circuit addresses (about 509 bytes each).
    const _: () = assert!(MAX_BODY >= 60_000 * 14_256 / 28);

    #[tokio::test]
    async fn a_silent_server_times_out() {
        let (_d, sock) = server(|s| async move {
            tokio::time::sleep(secs(5)).await;
            drop(s);
        })
        .await;
        assert!(
            request(&sock, vec![], Duration::from_millis(200))
                .await
                .is_err()
        );
    }
}
