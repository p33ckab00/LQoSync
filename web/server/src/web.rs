//! The page, its files and the event stream.
use crate::access::{self, Access};
use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use std::convert::Infallible;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Semaphore, watch};

/// More viewers than this get 503, so they cannot use all memory.
const VIEWERS: usize = 200;
/// Cloudflare closes a stream that is silent for 100 s. The page sees a lost stream after 45 s.
const PING: Duration = Duration::from_secs(15);

const INDEX: &str = include_str!("../../ui/dist/index.html");
const JS: &[u8] = include_bytes!("../../ui/dist/ui.js");
const WASM: &[u8] = include_bytes!("../../ui/dist/ui_bg.wasm");
const CSS: &[u8] = include_bytes!("../../ui/dist/style.css");
const FONT: &[u8] = include_bytes!("../../ui/dist/atkinson-next.woff2");
const ICON: &[u8] = include_bytes!("../../ui/dist/favicon.svg");

/// Trunk puts the start script into the page. Move it to a file, so that the page allows no inline script.
/// Each address gets the version of the build. Cloudflare keeps `.js` and `.css` files but not
/// `.wasm`, so without it a new install could give an old `ui.js` with a new `ui_bg.wasm`.
fn split(index: &str) -> (String, String) {
    let mut h = DefaultHasher::new();
    (JS, WASM, CSS).hash(&mut h);
    let v = format!("{:016x}", h.finish());
    let mut index = index.to_string();
    for f in ["/ui.js", "/ui_bg.wasm", "/style.css"] {
        index = index.replace(&format!("'{f}'"), &format!("'{f}?v={v}'"));
        index = index.replace(&format!("\"{f}\""), &format!("\"{f}?v={v}\""));
    }
    let open = "<script type=\"module\">";
    let parts = index
        .split_once(open)
        .and_then(|(a, r)| r.split_once("</script>").map(|(js, b)| (a, js, b)));
    let (a, js, b) = parts.expect("the index of Trunk has a start script");
    (
        format!("{a}<script type=\"module\" src=\"/boot.js?v={v}\"></script>{b}"),
        js.to_string(),
    )
}

#[derive(Clone)]
struct App {
    state: watch::Receiver<Arc<str>>,
    viewers: Arc<Semaphore>,
}

fn file(mime: &'static str, body: Vec<u8>) -> axum::routing::MethodRouter<App> {
    let mut h = DefaultHasher::new();
    body.hash(&mut h);
    let tag = format!("\"{:016x}\"", h.finish());
    let body = axum::body::Bytes::from(body);
    get(move |req: HeaderMap| async move {
        let head = [
            (header::CONTENT_TYPE, mime.to_string()),
            (header::ETAG, tag.clone()),
            // Ask each time: a new version must show at once, also behind Cloudflare.
            (header::CACHE_CONTROL, "no-cache".into()),
        ];
        // A proxy that compresses the file makes the tag weak (`W/"..."`).
        let same = req
            .get(header::IF_NONE_MATCH)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains(&tag));
        if same {
            (StatusCode::NOT_MODIFIED, head).into_response()
        } else {
            (head, body).into_response()
        }
    })
}

async fn live(State(app): State<App>) -> Response {
    let Ok(permit) = app.viewers.try_acquire_owned() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "Too many viewers").into_response();
    };
    let mut rx = app.state;
    rx.mark_changed();
    let ping = tokio::time::interval_at(tokio::time::Instant::now() + PING, PING);
    let stream = futures_util::stream::unfold((rx, ping, permit), |(mut rx, mut ping, p)| async {
        let ev = loop {
            tokio::select! {
                r = rx.changed() => {
                    r.ok()?;
                    let s = rx.borrow_and_update().clone();
                    // Empty: the first state is not ready.
                    if !s.is_empty() {
                        break Event::default().data(&*s);
                    }
                }
                _ = ping.tick() => break Event::default().event("ping").data(crate::now().to_string()),
            }
        };
        Some((Ok::<_, Infallible>(ev), (rx, ping, p)))
    });
    Sse::new(stream).into_response()
}

/// No valid token of Cloudflare Access: 403, also for the files of the page.
async fn guard(State(access): State<Access>, req: Request, next: Next) -> Response {
    let token = req
        .headers()
        .get(access::HEADER)
        .and_then(|v| v.to_str().ok());
    if token.is_some_and(|t| access.allows(t)) {
        next.run(req).await
    } else {
        (StatusCode::FORBIDDEN, "Log in through Cloudflare Access.").into_response()
    }
}

async fn headers(mut r: Response) -> Response {
    let h = r.headers_mut();
    for (k, v) in [
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; \
             font-src 'self'; img-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; \
             frame-ancestors 'none'",
        ),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
    ] {
        h.insert(k, HeaderValue::from_static(v));
    }
    r
}

pub fn app(state: watch::Receiver<Arc<str>>, access: Access) -> Router {
    let (index, boot) = split(INDEX);
    Router::new()
        .route("/", file("text/html; charset=utf-8", index.into_bytes()))
        .route("/boot.js", file("text/javascript", boot.into_bytes()))
        .route("/ui.js", file("text/javascript", JS.into()))
        .route("/ui_bg.wasm", file("application/wasm", WASM.into()))
        .route("/style.css", file("text/css; charset=utf-8", CSS.into()))
        .route("/atkinson-next.woff2", file("font/woff2", FONT.into()))
        .route("/favicon.svg", file("image/svg+xml", ICON.into()))
        .route("/live", get(live))
        .layer(axum::middleware::from_fn_with_state(access, guard))
        .layer(axum::middleware::map_response(headers))
        .with_state(App {
            state,
            viewers: Arc::new(Semaphore::new(VIEWERS)),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    fn app(rx: watch::Receiver<Arc<str>>) -> Router {
        super::app(rx, crate::access::tests::access())
    }

    async fn call(r: &Router, path: &str, tag: Option<&str>) -> Response {
        let mut q = Request::get(path).header(access::HEADER, crate::access::tests::token());
        if let Some(t) = tag {
            q = q.header(header::IF_NONE_MATCH, t);
        }
        r.clone()
            .oneshot(q.body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn serves_the_page_and_has_no_way_to_write() {
        let (_tx, rx) = watch::channel(Arc::from(""));
        let app = app(rx);
        let r = call(&app, "/", None).await;
        assert_eq!(r.status(), 200);
        assert!(r.headers().contains_key(header::CONTENT_SECURITY_POLICY));
        let tag = r.headers()[header::ETAG].to_str().unwrap().to_string();
        let body = r.into_body().collect().await.unwrap().to_bytes();
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert!(body.contains("/boot.js?v=") && !body.contains("import init"));
        assert!(body.contains("/style.css?v="), "{body}");
        let boot = call(&app, "/boot.js", None)
            .await
            .into_body()
            .collect()
            .await
            .unwrap();
        let boot = String::from_utf8(boot.to_bytes().to_vec()).unwrap();
        assert!(
            boot.contains("'/ui.js?v=") && boot.contains("'/ui_bg.wasm?v="),
            "{boot}"
        );
        // The version is only for the caches: the address with it gives the same file.
        assert_eq!(call(&app, "/ui.js?v=1", None).await.status(), 200);
        // Every file that the page and its scripts name is here.
        for f in [
            "/boot.js",
            "/ui.js",
            "/ui_bg.wasm",
            "/style.css",
            "/favicon.svg",
        ] {
            assert_eq!(call(&app, f, None).await.status(), 200, "{f}");
        }
        assert_eq!(
            call(&app, "/", Some(&format!("W/{tag}"))).await.status(),
            304
        );
        assert_eq!(call(&app, "/settings.toml", None).await.status(), 404);
        for m in ["POST", "PUT", "DELETE"] {
            let q = Request::builder()
                .method(m)
                .uri("/live")
                .header(access::HEADER, crate::access::tests::token());
            let r = app.clone().oneshot(q.body(Body::empty()).unwrap()).await;
            assert_eq!(r.unwrap().status(), 405);
        }
    }

    #[tokio::test]
    async fn refuses_a_request_without_a_good_token() {
        let (_tx, rx) = watch::channel(Arc::from("{}"));
        let app = app(rx);
        for path in ["/", "/live", "/ui.js", "/ui_bg.wasm"] {
            for t in [None, Some("a.b.c")] {
                let mut q = Request::get(path);
                if let Some(t) = t {
                    q = q.header(access::HEADER, t);
                }
                let r = app
                    .clone()
                    .oneshot(q.body(Body::empty()).unwrap())
                    .await
                    .unwrap();
                assert_eq!(r.status(), 403, "{path} {t:?}");
                assert!(r.headers().contains_key(header::CONTENT_SECURITY_POLICY));
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn streams_the_state_then_changes_then_pings() {
        let (tx, rx) = watch::channel(Arc::from("{\"a\":1}"));
        let r = call(&app(rx), "/live", None).await;
        assert_eq!(r.headers()[header::CONTENT_TYPE], "text/event-stream");
        let mut body = r.into_body();
        let mut next = async || {
            let f = body.frame().await.unwrap().unwrap().into_data().unwrap();
            String::from_utf8(f.to_vec()).unwrap()
        };
        assert_eq!(next().await, "data: {\"a\":1}\n\n");
        tx.send_replace("{\"a\":2}".into());
        assert_eq!(next().await, "data: {\"a\":2}\n\n");
        assert!(next().await.contains("event: ping"));
    }

    #[tokio::test]
    async fn the_number_of_viewers_has_a_limit() {
        let (_tx, rx) = watch::channel(Arc::from("{}"));
        let app = app(rx);
        let mut open = Vec::new();
        for _ in 0..VIEWERS {
            open.push(call(&app, "/live", None).await);
        }
        assert_eq!(call(&app, "/live", None).await.status(), 503);
        open.pop();
        assert_eq!(call(&app, "/live", None).await.status(), 200);
    }
}
