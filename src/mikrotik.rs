//! The real router session on `mikrotik-rs` 0.9. Reads use `print` and `listen`.

use crate::routeros::{CONNECT_TIMEOUT, Connector, ReadError, RosRow, RouterSession};
use crate::settings::Router;
use mikrotik_rs::{CommandBuilder, DeviceError, Event, MikrotikDevice};
use rustls::pki_types::ServerName;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedReceiver;

pub struct MikrotikConnector;

pub struct MikrotikSession {
    device: MikrotikDevice,
}

/// The rustls client config for a router: its CA file, or the public CAs.
pub(crate) fn tls_client_config(
    ca_file: Option<&str>,
) -> Result<Arc<rustls::ClientConfig>, ReadError> {
    let mut roots = rustls::RootCertStore::empty();
    match ca_file {
        None => roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned()),
        Some(path) => {
            let tls =
                |e: &dyn std::fmt::Display| ReadError::Tls(format!("tls_ca_file {path}: {e}"));
            let pem = std::fs::read(path).map_err(|e| tls(&e))?;
            for cert in rustls_pemfile::certs(&mut pem.as_slice()) {
                roots.add(cert.map_err(|e| tls(&e))?).map_err(|e| tls(&e))?;
            }
            if roots.is_empty() {
                return Err(tls(&"no certificate found"));
            }
        }
    }
    // shortcut: the ring provider has no post-quantum key exchange; RouterOS has none either. Move to aws-lc when it has.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| ReadError::Tls(e.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(cfg))
}

/// Map a `mikrotik-rs` error to a `ReadError`. A TLS error inside an I/O error is a TLS error.
fn map_err(e: DeviceError) -> ReadError {
    match e {
        DeviceError::Connection(io) => {
            let tls = io
                .get_ref()
                .is_some_and(|inner| inner.downcast_ref::<rustls::Error>().is_some());
            if tls {
                ReadError::Tls(io.to_string())
            } else {
                use std::io::ErrorKind::*;
                match io.kind() {
                    ConnectionRefused | TimedOut | HostUnreachable | NetworkUnreachable => {
                        ReadError::Unreachable(io.to_string())
                    }
                    // The TCP connect passed: a reset or an early close is a protocol problem.
                    _ => ReadError::Protocol(io.to_string()),
                }
            }
        }
        DeviceError::Authentication { response } => ReadError::Login(response.message),
        DeviceError::Login(e) => ReadError::Login(e.to_string()),
        DeviceError::Tls(e) => ReadError::Tls(e.to_string()),
        other => ReadError::Protocol(other.to_string()),
    }
}

impl Connector for MikrotikConnector {
    type Session = MikrotikSession;

    fn connect(
        &self,
        r: &Router,
    ) -> impl Future<Output = Result<MikrotikSession, ReadError>> + Send {
        let (address, port, tls, ca) = (r.address.clone(), r.port, r.tls, r.tls_ca_file.clone());
        let (user, password) = (r.username.clone(), r.password.clone());
        async move {
            let addr = (address.clone(), port);
            // Only a failed TCP connect means "unreachable". A hung login or TLS handshake is a timeout.
            match tokio::time::timeout(
                CONNECT_TIMEOUT,
                tokio::net::TcpStream::connect(addr.clone()),
            )
            .await
            {
                Ok(Ok(_probe)) => {}
                Ok(Err(e)) => return Err(ReadError::Unreachable(format!("{address}:{port}: {e}"))),
                Err(_) => {
                    return Err(ReadError::Unreachable(format!(
                        "{address}:{port}: TCP connect took more than {} s",
                        CONNECT_TIMEOUT.as_secs()
                    )));
                }
            }
            let device = if tls {
                let cfg = tls_client_config(ca.as_deref())?;
                let name = ServerName::try_from(address.clone())
                    .map_err(|e| ReadError::Tls(format!("address {address}: {e}")))?;
                MikrotikDevice::builder(addr)
                    .credentials(&user, Some(&password))
                    .tls_config(cfg, name)
                    .connect()
                    .await
            } else {
                MikrotikDevice::connect(addr, &user, Some(&password)).await
            };
            device
                .map(|device| MikrotikSession { device })
                .map_err(map_err)
        }
    }
}

impl MikrotikSession {
    /// Start `<path>/listen`: the router sends each change until the receiver is dropped.
    pub(crate) async fn listen(
        &self,
        path: &str,
        proplist: &str,
    ) -> Result<UnboundedReceiver<Event>, ReadError> {
        let command = CommandBuilder::new()
            .command(&format!("{path}/listen"))
            .attribute(".proplist", Some(proplist))
            .build();
        self.device.send_command(command).await.map_err(map_err)
    }
}

impl RouterSession for MikrotikSession {
    fn print(
        &mut self,
        path: &str,
        proplist: &str,
    ) -> impl Future<Output = Result<Vec<RosRow>, ReadError>> + Send {
        let command = CommandBuilder::new()
            .command(&format!("{path}/print"))
            .attribute(".proplist", Some(proplist))
            .build();
        run(self.device.clone(), command)
    }

    fn print_where(
        &mut self,
        path: &str,
        proplist: &str,
        key: &str,
        values: &[&str],
    ) -> impl Future<Output = Result<Vec<RosRow>, ReadError>> + Send {
        // A print without a query word gives all rows: no value asks for nothing.
        let command =
            (!values.is_empty()).then(|| print_where_command(path, proplist, key, values));
        let device = self.device.clone();
        async move {
            match command {
                Some(c) => run(device, c).await,
                None => Ok(Vec::new()),
            }
        }
    }

    fn command(
        &mut self,
        path: &str,
        attrs: &[(&str, &str)],
    ) -> impl Future<Output = Result<Vec<RosRow>, ReadError>> + Send {
        let mut b = CommandBuilder::new().command(path);
        for (k, v) in attrs {
            b = b.attribute(k, Some(v));
        }
        run(self.device.clone(), b.build())
    }
}

/// `<path>/print` with the API query `?key=v1 ?key=v2 ... ?#|...|`: the rows where `key` is one of
/// `values`. `values` must not be empty.
fn print_where_command(
    path: &str,
    proplist: &str,
    key: &str,
    values: &[&str],
) -> mikrotik_rs::Command {
    let mut b = CommandBuilder::new()
        .command(&format!("{path}/print"))
        .attribute(".proplist", Some(proplist));
    for v in values {
        b = b.query_equal(key, v);
    }
    if values.len() > 1 {
        b = b.query_operations(std::iter::repeat_n(
            mikrotik_rs::QueryOperator::Or,
            values.len() - 1,
        ));
    }
    b.build()
}

pub(crate) fn to_row(response: mikrotik_rs::ReplyResponse) -> RosRow {
    let raw = response.attributes_raw;
    response
        .attributes
        .into_iter()
        .map(|(k, v)| {
            let v = v.unwrap_or_else(|| {
                // shortcut: a value that is not UTF-8 is read as Latin-1; CP1252
                // differs only in 0x80-0x9F. Use a codepage crate if that matters.
                raw.get(&k)
                    .and_then(|b| b.as_ref())
                    .map_or(String::new(), |b| b.iter().map(|&c| c as char).collect())
            });
            (k, v)
        })
        .collect()
}

/// Send one command and collect its rows; `!trap` becomes `ReadError::Trap`.
async fn run(
    device: MikrotikDevice,
    command: mikrotik_rs::Command,
) -> Result<Vec<RosRow>, ReadError> {
    let mut rx = device.send_command(command).await.map_err(map_err)?;
    let mut rows = Vec::new();
    while let Some(event) = rx.recv().await {
        match event {
            Event::Reply { response, .. } => rows.push(to_row(response)),
            Event::Done { .. } | Event::Empty { .. } => return Ok(rows),
            Event::Trap { response, .. } => return Err(ReadError::Trap(response.message)),
            Event::Fatal { reason } => {
                return Err(ReadError::Protocol(format!("{reason:?}")));
            }
        }
    }
    Err(ReadError::Protocol(
        "the connection closed before the command completed".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has(data: &[u8], word: &str) -> bool {
        data.windows(word.len()).any(|w| w == word.as_bytes())
    }

    #[test]
    fn print_where_filters_on_the_router() {
        let c = print_where_command(
            "/ip/firewall/address-list",
            ".id,list",
            "list",
            &["a", "b", "c"],
        );
        let d = c.data();
        assert!(has(d, "/ip/firewall/address-list/print"));
        assert!(has(d, "=.proplist=.id,list"));
        for w in ["?list=a", "?list=b", "?list=c", "?#||"] {
            assert!(has(d, w), "{w}");
        }
        let one = print_where_command("/x", "y", "list", &["a"]);
        assert!(has(one.data(), "?list=a") && !has(one.data(), "?#"));
    }
}
