//! Telegram notices: which events are sent, the message text, and the HTTPS send.
use crate::settings::Telegram;
use rustls::pki_types::ServerName;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const HOST: &str = "api.telegram.org";
const MAX_LIST: usize = 15;
/// Telegram limit for one message: 4096 UTF-16 units. An icon is one char but two units,
/// so some space stays free for the icons.
const MAX_CHARS: usize = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Start,
    Changes,
    Errors,
    ApplyFailed,
    Wan,
}

impl Event {
    /// The name used in `notify` in settings.
    pub fn name(self) -> &'static str {
        match self {
            Event::Start => "start",
            Event::Changes => "changes",
            Event::Errors => "errors",
            Event::ApplyFailed => "apply_failed",
            Event::Wan => "wan",
        }
    }

    /// The icon and the title of the message.
    fn title(self) -> (&'static str, &'static str) {
        match self {
            Event::Start => ("🚀", "started"),
            Event::Changes => ("👥", "client changes"),
            Event::Errors => ("❌", "errors"),
            Event::ApplyFailed => ("⚠️", "apply failed"),
            Event::Wan => ("🌐", "WAN"),
        }
    }
}

/// `Dec 14, 8:22 AM` in the time zone of the host.
pub fn local_time(t: u64) -> String {
    let t = t as libc::time_t;
    let mut buf = [0u8; 64];
    // SAFETY: `localtime_r` writes only to `tm`, and zero is a valid `tm`. `strftime` writes
    // at most `buf.len()` bytes and returns the count without the end byte.
    let n = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        let format = c"%b %-d, %-I:%M %p".as_ptr();
        libc::strftime(buf.as_mut_ptr().cast(), buf.len(), format, &tm)
    };
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

/// The first lines of each message: the title and the time of the event.
fn head(ev: Event, now: u64) -> Vec<String> {
    let (icon, title) = ev.title();
    vec![
        format!("{icon} <b>lqosync: {title}</b>"),
        format!("🕒 {}", local_time(now)),
    ]
}

#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct Summary {
    pub added: Vec<String>,
    pub updated: Vec<String>,
    pub removed: Vec<String>,
    pub errors: Vec<String>,
    pub waiting: Option<String>,
}

/// True when Telegram is on, has a token and a chat, and the event is in `notify`.
pub fn should_send(t: &Telegram, ev: Event) -> bool {
    t.enabled
        && !t.bot_token.is_empty()
        && !t.chat_id.is_empty()
        && t.notify.iter().any(|n| n == ev.name())
}

/// Escape a value for Telegram HTML.
pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn section(out: &mut Vec<String>, icon: &str, title: &str, items: &[String]) {
    if items.is_empty() {
        return;
    }
    out.push(format!("\n{icon} <b>{title} ({})</b>", items.len()));
    out.extend(items.iter().take(MAX_LIST).map(|i| format!("• {}", esc(i))));
    if items.len() > MAX_LIST {
        out.push(format!("… and {} more", items.len() - MAX_LIST));
    }
}

/// The HTML text for one event. `now`: the time of the event.
pub fn message(ev: Event, s: &Summary, now: u64) -> String {
    let mut out = head(ev, now);
    section(&mut out, "🟢", "Added", &s.added);
    section(&mut out, "🔵", "Updated", &s.updated);
    section(&mut out, "🔴", "Removed", &s.removed);
    section(&mut out, "❌", "Errors", &s.errors);
    if let Some(w) = &s.waiting {
        out.push(format!("\n⏳ Waiting: {}", esc(w)));
    }
    out.join("\n")
}

/// The text of the `wan` event: one line for each WAN event.
pub fn wan_message(lines: &[String], now: u64) -> String {
    let mut out = head(Event::Wan, now);
    out.push(String::new());
    out.extend(lines.iter().map(|l| {
        let icon = if l.contains(" down: ") {
            "🔴"
        } else {
            "🟢"
        };
        format!("{icon} {}", esc(l))
    }));
    out.join("\n")
}

/// Cut `text` into parts of at most `max` characters, at line ends where possible.
// shortcut: counts chars, Telegram counts UTF-16 units; upgrade if names with many emoji fail.
pub fn split(text: &str, max: usize) -> Vec<String> {
    let max = max.max(1);
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut cur_len = 0;
    for line in text.split('\n') {
        let mut chars: Vec<char> = line.chars().collect();
        // A line longer than one part is cut into full parts first.
        while chars.len() > max {
            if !cur.is_empty() {
                parts.push(std::mem::take(&mut cur));
                cur_len = 0;
            }
            parts.push(chars.drain(..max).collect());
        }
        let n = chars.len();
        let need = if cur.is_empty() { n } else { cur_len + 1 + n };
        if need > max && !cur.is_empty() {
            parts.push(std::mem::take(&mut cur));
            cur_len = 0;
        }
        if !cur.is_empty() {
            cur.push('\n');
            cur_len += 1;
        }
        cur.extend(chars);
        cur_len += n;
    }
    if !cur.is_empty() || parts.is_empty() {
        parts.push(cur);
    }
    parts
}

/// One HTTP/1.1 POST with a JSON body. The error never contains `path` (it holds the token).
pub async fn post_json<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    host: &str,
    path: &str,
    body: &str,
) -> Result<(), String> {
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(req.as_bytes())
        .await
        .map_err(|e| format!("cannot send the request: {e}"))?;
    stream
        .flush()
        .await
        .map_err(|e| format!("cannot send the request: {e}"))?;
    // Connection: close, so read to the end. 64 KiB at most.
    let mut resp = Vec::new();
    let mut chunk = [0u8; 4096];
    while resp.len() < 64 * 1024 {
        match stream.read(&mut chunk).await {
            Ok(0) => break,
            Ok(n) => resp.extend_from_slice(&chunk[..n]),
            // A server can close TLS without close_notify after the full answer.
            Err(_) if !resp.is_empty() => break,
            Err(e) => return Err(format!("no answer: {e}")),
        }
    }
    let text = String::from_utf8_lossy(&resp);
    let code: u16 = text
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .ok_or("the answer has no HTTP status")?;
    if (200..300).contains(&code) {
        return Ok(());
    }
    // shortcut: the description is the text after the first "description":" ; a chunked body still works if it is in one chunk.
    let desc = text
        .split_once("\"description\":\"")
        .and_then(|(_, r)| r.split('"').next())
        .unwrap_or_default();
    Err(format!("HTTP {code}: {desc}"))
}

async fn send_part(t: &Telegram, text: &str) -> Result<(), String> {
    let body = serde_json::json!({
        "chat_id": t.chat_id, "text": text,
        "parse_mode": "HTML", "disable_web_page_preview": true
    })
    .to_string();
    let path = format!("/bot{}/sendMessage", t.bot_token);
    let tcp = tokio::net::TcpStream::connect((HOST, 443))
        .await
        .map_err(|e| format!("cannot connect to Telegram: {e}"))?;
    let name = ServerName::try_from(HOST).map_err(|_| "bad Telegram host".to_string())?;
    let tls = tokio_rustls::TlsConnector::from(
        crate::mikrotik::tls_client_config(None)
            .map_err(|e| format!("Telegram TLS setup failed: {e}"))?,
    )
    .connect(name, tcp)
    .await
    .map_err(|e| format!("Telegram TLS failed: {e}"))?;
    post_json(tls, HOST, &path, &body).await
}

/// Send the text, in parts if it is long. 10 s for all parts. No error text has the token.
pub async fn send(t: &Telegram, text: &str) -> Result<(), String> {
    let work = async {
        for part in split(text, MAX_CHARS) {
            send_part(t, &part).await?;
        }
        Ok(())
    };
    let r = tokio::time::timeout(Duration::from_secs(10), work)
        .await
        .map_err(|_| "Telegram send timed out".to_string())?;
    // Last guard: a lower layer must not leak the token.
    r.map_err(|e: String| {
        if t.bot_token.is_empty() {
            e
        } else {
            e.replace(&t.bot_token, "<token>")
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tg() -> Telegram {
        Telegram {
            enabled: true,
            bot_token: "SECRET".into(),
            chat_id: "42".into(),
            ..Telegram::default()
        }
    }

    fn names(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("c{i}")).collect()
    }

    #[test]
    fn changes_message_lists_at_most_15() {
        let s = Summary {
            added: names(20),
            updated: names(1),
            ..Summary::default()
        };
        let m = message(Event::Changes, &s, 0);
        let head = format!("👥 <b>lqosync: client changes</b>\n🕒 {}\n", local_time(0));
        assert!(m.starts_with(&head), "{m}");
        assert!(m.contains("Added (20)") && m.contains("Updated (1)"), "{m}");
        assert!(m.contains("c14") && !m.contains("c15"), "{m}");
        assert!(m.contains("… and 5 more"), "{m}");
        assert!(!m.contains("Removed") && !m.contains("Errors"), "{m}");
    }

    #[test]
    fn names_are_html_escaped() {
        let s = Summary {
            errors: vec!["<b>&x".into()],
            waiting: Some("a<b".into()),
            ..Summary::default()
        };
        let m = message(Event::Errors, &s, 0);
        assert!(
            m.contains("&lt;b&gt;&amp;x") && m.contains("Waiting: a&lt;b"),
            "{m}"
        );
    }

    #[test]
    fn local_time_is_the_time_of_the_host() {
        // `date` uses the same time zone, so the test passes in each zone.
        for t in [0, 1_797_207_730, 1_797_230_000] {
            let out = std::process::Command::new("date")
                .env("LC_ALL", "C")
                .args(["-d", &format!("@{t}"), "+%b %-d, %-I:%M %p"])
                .output()
                .unwrap();
            assert_eq!(local_time(t), String::from_utf8(out.stdout).unwrap().trim());
        }
    }

    #[test]
    fn wan_lines_have_the_icon_of_their_state() {
        let m = wan_message(
            &[
                "WAN1 down: 13 clients moved to WAN2".into(),
                "WAN1 up: 13 clients moved back".into(),
                "all WANs down: no client moved".into(),
            ],
            0,
        );
        assert!(m.contains("\n🔴 WAN1 down: 13"), "{m}");
        assert!(m.contains("\n🟢 WAN1 up: 13"), "{m}");
        assert!(m.contains("\n🔴 all WANs down"), "{m}");
    }

    #[test]
    fn event_off_in_settings_sends_nothing() {
        let mut t = tg();
        assert!(should_send(&t, Event::Changes));
        t.notify.retain(|n| n != "changes");
        assert!(!should_send(&t, Event::Changes));
        assert!(should_send(&t, Event::ApplyFailed));
        t.enabled = false;
        assert!(!should_send(&t, Event::ApplyFailed));
        t.enabled = true;
        t.chat_id.clear();
        assert!(!should_send(&t, Event::ApplyFailed));
    }

    #[test]
    fn split_keeps_parts_in_the_limit() {
        let t = "aaaa\nbbbb\ncccccccccc";
        let p = split(t, 8);
        assert!(p.iter().all(|x| x.chars().count() <= 8), "{p:?}");
        assert_eq!(p.concat().replace('\n', ""), t.replace('\n', ""));
    }

    #[test]
    fn split_counts_multibyte_chars() {
        let t = "é".repeat(5000);
        let p = split(&t, MAX_CHARS);
        assert_eq!(p.len(), 2);
        assert!(p.iter().all(|x| x.chars().count() <= MAX_CHARS));
        assert_eq!(p.concat(), t);
    }

    async fn server(answer: &'static str) -> (u16, tokio::task::JoinHandle<String>) {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let h = tokio::spawn(async move {
            let (mut c, _) = l.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 1024];
            while !buf.ends_with(b"}") {
                let n = c.read(&mut chunk).await.unwrap();
                buf.extend_from_slice(&chunk[..n]);
            }
            c.write_all(answer.as_bytes()).await.unwrap();
            c.shutdown().await.unwrap();
            String::from_utf8(buf).unwrap()
        });
        (port, h)
    }

    #[tokio::test]
    async fn post_json_writes_the_request_and_reads_ok() {
        let (port, h) = server("HTTP/1.1 200 OK\r\n\r\n{\"ok\":true}").await;
        let s = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        post_json(s, "api.telegram.org", "/botT/sendMessage", r#"{"a":1}"#)
            .await
            .unwrap();
        let req = h.await.unwrap();
        assert!(
            req.starts_with("POST /botT/sendMessage HTTP/1.1\r\n"),
            "{req}"
        );
        assert!(req.contains("Connection: close\r\n"), "{req}");
        assert!(
            req.contains("Host: api.telegram.org\r\n") && req.contains("Content-Length: 7\r\n")
        );
        assert!(req.ends_with(r#"{"a":1}"#), "{req}");
    }

    #[tokio::test]
    async fn post_json_error_has_the_description_and_no_token() {
        let (port, _h) = server(
            "HTTP/1.1 400 Bad Request\r\n\r\n{\"ok\":false,\"description\":\"chat not found\"}",
        )
        .await;
        let s = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        let e = post_json(s, "h", "/botSECRET/sendMessage", "{}")
            .await
            .unwrap_err();
        assert!(e.contains("400") && e.contains("chat not found"), "{e}");
        assert!(!e.contains("SECRET"), "{e}");
    }
}
