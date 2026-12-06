//! RouterOS reads: the error type, the session traits, and the snapshot read.

use crate::settings::{Router, Sources};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
pub const PRINT_TIMEOUT: Duration = Duration::from_secs(10);
const ATTEMPTS: u32 = 2;
const RETRY_DELAY: Duration = Duration::from_secs(2);

pub type RosRow = BTreeMap<String, String>;

/// Why a router read failed. The text never holds a secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    /// TCP connect refused or timed out.
    Unreachable(String),
    /// The router refused the login.
    Login(String),
    /// TLS handshake or certificate problem.
    Tls(String),
    /// A command did not complete in time.
    Timeout(String),
    /// The router answered `!trap`.
    Trap(String),
    /// Any other protocol or connection problem.
    Protocol(String),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (kind, text) = match self {
            ReadError::Unreachable(t) => ("unreachable", t),
            ReadError::Login(t) => ("login refused", t),
            ReadError::Tls(t) => ("TLS error", t),
            ReadError::Timeout(t) => ("timeout", t),
            ReadError::Trap(t) => ("router error", t),
            ReadError::Protocol(t) => ("protocol error", t),
        };
        write!(f, "{kind}: {text}")
    }
}

impl std::error::Error for ReadError {}

/// One open API session to one router. It only reads.
pub trait RouterSession: Send {
    /// Send `<path>/print` with `=.proplist=<proplist>` and return all rows.
    fn print(
        &mut self,
        path: &str,
        proplist: &str,
    ) -> impl Future<Output = Result<Vec<RosRow>, ReadError>> + Send;
    /// `<path>/print` of the rows whose `key` is one of `values`. The real session filters on
    /// the router, so a large table does not come over the API; this default filters after the read.
    fn print_where(
        &mut self,
        path: &str,
        proplist: &str,
        key: &str,
        values: &[&str],
    ) -> impl Future<Output = Result<Vec<RosRow>, ReadError>> + Send {
        async move {
            let rows = self.print(path, proplist).await?;
            Ok(rows
                .into_iter()
                .filter(|r| r.get(key).is_some_and(|v| values.contains(&v.as_str())))
                .collect())
        }
    }
    /// Send one command `path` with `=key=value` words and return the reply rows.
    fn command(
        &mut self,
        path: &str,
        attrs: &[(&str, &str)],
    ) -> impl Future<Output = Result<Vec<RosRow>, ReadError>> + Send;
}

/// Opens sessions to routers.
pub trait Connector: Send + Sync {
    type Session: RouterSession;
    fn connect(&self, r: &Router) -> impl Future<Output = Result<Self::Session, ReadError>> + Send;
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub ppp_secret: Vec<RosRow>,
    pub ppp_active: Vec<RosRow>,
    pub ppp_profile: Vec<RosRow>,
    pub dhcp_server: Vec<RosRow>,
    pub dhcp_lease: Vec<RosRow>,
    pub hotspot_active: Vec<RosRow>,
    pub hotspot_user: Vec<RosRow>,
    pub hotspot_profile: Vec<RosRow>,
}

/// Read the tables of the enabled sources. Each call has its own `timeout`.
pub async fn read_snapshot<S: RouterSession>(
    s: &mut S,
    src: Sources,
    timeout: Duration,
) -> Result<Snapshot, ReadError> {
    let mut snap = Snapshot::default();
    // (enabled, path, proplist, slot), in read order.
    let tables: [(bool, &str, &str, &mut Vec<RosRow>); 8] = [
        (
            src.pppoe,
            "/ppp/secret",
            "name,profile,comment,caller-id,disabled,inactive",
            &mut snap.ppp_secret,
        ),
        (
            src.pppoe,
            "/ppp/active",
            "name,address,caller-id,comment",
            &mut snap.ppp_active,
        ),
        (
            src.pppoe,
            "/ppp/profile",
            "name,comment,rate-limit",
            &mut snap.ppp_profile,
        ),
        (
            src.dhcp,
            "/ip/dhcp-server",
            "name,comment,disabled",
            &mut snap.dhcp_server,
        ),
        (
            src.dhcp,
            "/ip/dhcp-server/lease",
            "server,address,active-address,mac-address,host-name,comment,status",
            &mut snap.dhcp_lease,
        ),
        (
            src.hotspot,
            "/ip/hotspot/active",
            "user,address,mac-address",
            &mut snap.hotspot_active,
        ),
        (
            src.hotspot,
            "/ip/hotspot/user",
            "name,profile,comment,disabled,inactive",
            &mut snap.hotspot_user,
        ),
        (
            src.hotspot,
            "/ip/hotspot/user/profile",
            "name,rate-limit",
            &mut snap.hotspot_profile,
        ),
    ];
    for (on, path, fields, slot) in tables {
        if !on {
            continue;
        }
        *slot = tokio::time::timeout(timeout, s.print(path, fields))
            .await
            .map_err(|_| {
                ReadError::Timeout(format!(
                    "{path}/print took more than {} s",
                    timeout.as_secs()
                ))
            })??;
    }
    Ok(snap)
}

/// Read one router, with 2 attempts. A failed attempt drops the session.
/// A login error is not retried: the same password gives the same answer.
/// A kept session that fails gets one free reconnect, as an idle session can be dead.
pub async fn read_router<C: Connector>(
    c: &C,
    session: &mut Option<C::Session>,
    r: &Router,
) -> Result<Snapshot, ReadError> {
    let mut last = ReadError::Protocol("no attempt".into());
    let mut free_reconnect = session.is_some();
    let mut n = 0;
    while n < ATTEMPTS {
        if n > 0 {
            tokio::time::sleep(RETRY_DELAY).await;
        }
        if session.is_none() {
            // The connector reports a failed TCP connect as Unreachable; a hung login is a Timeout.
            let limit = CONNECT_TIMEOUT + PRINT_TIMEOUT;
            match tokio::time::timeout(limit, c.connect(r)).await {
                Ok(Ok(s)) => *session = Some(s),
                Ok(Err(e @ ReadError::Login(_))) => return Err(e),
                Ok(Err(e)) => {
                    last = e;
                    n += 1;
                    continue;
                }
                Err(_) => {
                    last = ReadError::Timeout(format!(
                        "connect and login took more than {} s",
                        limit.as_secs()
                    ));
                    n += 1;
                    continue;
                }
            }
        }
        let s = session.as_mut().expect("session was set above");
        match read_snapshot(s, r.sources(), PRINT_TIMEOUT).await {
            Ok(snap) => return Ok(snap),
            Err(e) => {
                *session = None;
                last = e;
                if std::mem::take(&mut free_reconnect) {
                    continue;
                }
            }
        }
        n += 1;
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Role;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const SEC: Duration = Duration::from_secs(1);

    #[derive(Default)]
    struct FakeSession {
        paths: Vec<String>,
        fail: bool,
        hang: bool,
    }
    impl RouterSession for FakeSession {
        async fn print(&mut self, path: &str, _p: &str) -> Result<Vec<RosRow>, ReadError> {
            self.paths.push(path.to_string());
            if self.hang {
                std::future::pending::<()>().await;
            }
            if self.fail {
                return Err(ReadError::Protocol("dead".into()));
            }
            Ok(vec![RosRow::from([("name".into(), path.into())])])
        }
        async fn command(
            &mut self,
            _path: &str,
            _attrs: &[(&str, &str)],
        ) -> Result<Vec<RosRow>, ReadError> {
            Ok(vec![])
        }
    }

    struct FakeConnector {
        connects: AtomicUsize,
        // The next connect results, front first. An empty queue gives a good session.
        script: Mutex<Vec<Result<(), ReadError>>>,
    }
    impl FakeConnector {
        fn new(script: Vec<Result<(), ReadError>>) -> Self {
            Self {
                connects: AtomicUsize::new(0),
                script: Mutex::new(script),
            }
        }
    }
    impl Connector for FakeConnector {
        type Session = FakeSession;
        async fn connect(&self, _r: &Router) -> Result<FakeSession, ReadError> {
            self.connects.fetch_add(1, Ordering::SeqCst);
            let next = {
                let mut q = self.script.lock().unwrap();
                if q.is_empty() { Ok(()) } else { q.remove(0) }
            };
            next.map(|()| FakeSession::default())
        }
    }

    fn router() -> Router {
        Router {
            name: "r1".into(),
            role: Role::Distribution,
            address: "192.0.2.1".into(),
            port: 8728,
            tls: false,
            tls_ca_file: None,
            username: "u".into(),
            password: "p".into(),
            pppoe: Some(false),
            dhcp: Some(true),
            hotspot: Some(false),
            latitude: None,
            longitude: None,
        }
    }

    #[tokio::test]
    async fn reads_only_enabled_tables() {
        let mut s = FakeSession::default();
        let src = Sources {
            pppoe: false,
            dhcp: true,
            hotspot: false,
        };
        read_snapshot(&mut s, src, SEC).await.unwrap();
        assert_eq!(s.paths, ["/ip/dhcp-server", "/ip/dhcp-server/lease"]);
    }

    #[tokio::test]
    async fn reads_all_tables_in_order() {
        let mut s = FakeSession::default();
        let src = Sources {
            pppoe: true,
            dhcp: true,
            hotspot: true,
        };
        let snap = read_snapshot(&mut s, src, SEC).await.unwrap();
        assert_eq!(s.paths.len(), 8);
        assert_eq!(s.paths[3], "/ip/dhcp-server");
        assert_eq!(snap.hotspot_profile[0]["name"], "/ip/hotspot/user/profile");
    }

    #[tokio::test]
    async fn login_error_is_not_retried() {
        let c = FakeConnector::new(vec![Err(ReadError::Login("bad".into()))]);
        let mut session = None;
        let e = read_router(&c, &mut session, &router()).await.unwrap_err();
        assert!(matches!(e, ReadError::Login(_)));
        assert_eq!(c.connects.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn connect_error_gets_two_attempts() {
        let c = FakeConnector::new(vec![
            Err(ReadError::Unreachable("x".into())),
            Err(ReadError::Unreachable("x".into())),
        ]);
        let mut session = None;
        assert!(read_router(&c, &mut session, &router()).await.is_err());
        assert_eq!(c.connects.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn dead_kept_session_reconnects_once() {
        let c = FakeConnector::new(vec![]);
        let mut session = Some(FakeSession {
            fail: true,
            ..Default::default()
        });
        read_router(&c, &mut session, &router()).await.unwrap();
        assert_eq!(c.connects.load(Ordering::SeqCst), 1);
        assert!(session.is_some());
    }

    #[tokio::test]
    async fn timeout_is_reported() {
        let mut s = FakeSession {
            hang: true,
            ..Default::default()
        };
        let src = Sources {
            pppoe: true,
            dhcp: false,
            hotspot: false,
        };
        let e = read_snapshot(&mut s, src, Duration::from_millis(10))
            .await
            .unwrap_err();
        assert!(matches!(e, ReadError::Timeout(_)));
    }
}
