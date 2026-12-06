//! Proof that LibreQoS imported the written pair and that the bridge applied it.
//! Ported from lqosync3 `import_evidence.rs`, `worker_util/ipc.rs` and `apply_evidence.rs`.
//! The bridge report also has `content_key` and `desired_world_content_key`. lqosync does not use them.
use crate::build::Row;
use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::net::IpAddr;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt, Interest};
use tokio::net::UnixStream;

/// A proof that waits for later cycles, kept in `/var/lib/lqosync/pending.json`.
/// Fields of older versions in the file are ignored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    pub since: u64,
    pub cycles: u32,
    /// True after the `apply_failed` notice for this pending. One notice for each pending.
    #[serde(default)]
    pub notified: bool,
    pub nonce: String,
}

// ---- Control plane ----

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Device {
    circuit_id: String,
    circuit_name: String,
    device_id: String,
    device_name: String,
    parent_node: String,
    #[serde(default)]
    parent_node_id: Option<String>,
    #[serde(default)]
    anchor_node_id: Option<String>,
    mac: String,
    #[serde(default)]
    comment: String,
    ipv4: Vec<(std::net::Ipv4Addr, u8)>,
    ipv6: Vec<(std::net::Ipv6Addr, u8)>,
    download_min_mbps: f32,
    upload_min_mbps: f32,
    download_max_mbps: f32,
    upload_max_mbps: f32,
}

impl Device {
    fn normalize(&mut self) -> anyhow::Result<()> {
        ensure!(
            [
                self.download_min_mbps,
                self.upload_min_mbps,
                self.download_max_mbps,
                self.upload_max_mbps
            ]
            .into_iter()
            .all(|n| n.is_finite() && n >= 0.0),
            "invalid imported rate"
        );
        ensure!(
            self.ipv4.iter().all(|(_, p)| *p <= 32) && self.ipv6.iter().all(|(_, p)| *p <= 128),
            "invalid imported prefix"
        );
        self.ipv4.sort_unstable();
        self.ipv4.dedup();
        self.ipv6.sort_unstable();
        self.ipv6.dedup();
        // Only a real MAC gets one form. A username in the MAC column keeps its case.
        if let Some(mac) = crate::collect::norm_mac(&self.mac) {
            self.mac = mac;
        }
        Ok(())
    }
}

type Devices = BTreeMap<(String, String), Device>;

/// True when `<lqos_state>/topology/topology_import.json` holds exactly this pair.
/// For the LibreQoS source `libreqos_network` (LibreQoS 3.0.11), the import has no network
/// and no device comment: only the devices without the comment are compared.
pub fn control_plane_ok(lqos_state: &Path, network: &str, rows: &[Row]) -> bool {
    let Ok((network, mut devices)) = expected(network, rows) else {
        return false;
    };
    let Some(artifact) = std::fs::read_to_string(lqos_state.join("topology/topology_import.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
    else {
        return false;
    };
    let imported = &artifact["imported"];
    let lqnet = artifact["source"] == "libreqos_network";
    if lqnet {
        devices.values_mut().for_each(|d| d.comment.clear());
    }
    compare(
        (!lqnet).then_some(&network),
        &devices,
        &imported["compatibility_network_json"],
        &imported["shaped_devices"],
    )
    .unwrap_or(false)
}

fn expected(network: &str, rows: &[Row]) -> anyhow::Result<(Value, Devices)> {
    let network: Value = serde_json::from_str(network).context("invalid expected network")?;
    ensure!(network.is_object(), "expected network must be an object");
    let rate = |s: &str| -> anyhow::Result<f32> {
        Ok(if s.trim().is_empty() {
            0.0
        } else {
            s.trim().parse()?
        })
    };
    let id = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_string());
    let mut devices = Devices::new();
    for r in rows {
        let mut d = Device {
            circuit_id: r.circuit_id.trim().to_string(),
            circuit_name: r.circuit_name.trim().to_string(),
            device_id: r.device_id.trim().to_string(),
            device_name: r.device_name.trim().to_string(),
            parent_node: r.parent_node.trim().to_string(),
            parent_node_id: id(&r.parent_node_id),
            anchor_node_id: id(&r.anchor_node_id),
            mac: r.mac.trim().to_string(),
            comment: r.comment.trim().to_string(),
            ipv4: addresses(&r.ipv4, 32)?,
            ipv6: addresses(&r.ipv6, 128)?,
            download_min_mbps: rate(&r.down_min)?,
            upload_min_mbps: rate(&r.up_min)?,
            download_max_mbps: rate(&r.down_max)?,
            upload_max_mbps: rate(&r.up_max)?,
        };
        d.normalize()?;
        ensure!(
            devices
                .insert((d.circuit_id.clone(), d.device_id.clone()), d)
                .is_none(),
            "duplicate expected device identity"
        );
    }
    Ok((network, devices))
}

fn compare(
    want_net: Option<&Value>,
    want: &Devices,
    network: &Value,
    devices: &Value,
) -> anyhow::Result<bool> {
    let list = devices.as_array().context("imported devices missing")?;
    if list.len() != want.len() || want_net.is_some_and(|w| !same_json(network, w)) {
        return Ok(false);
    }
    let mut seen = HashSet::with_capacity(list.len());
    for item in list {
        let mut got = Device::deserialize(item).context("invalid imported device")?;
        got.normalize()?;
        let key = (got.circuit_id.clone(), got.device_id.clone());
        let Some((identity, w)) = want.get_key_value(&key) else {
            return Ok(false);
        };
        ensure!(seen.insert(identity), "duplicate imported device identity");
        // LibreQoS fills an empty CSV parent ID. An explicit ID must match.
        if w.parent_node_id.is_none() {
            got.parent_node_id = None;
        }
        if &got != w {
            return Ok(false);
        }
    }
    Ok(true)
}

fn addresses<T: std::str::FromStr>(text: &str, width: u8) -> anyhow::Result<Vec<(T, u8)>> {
    text.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let (addr, prefix) = s.split_once('/').map_or((s, None), |(a, p)| (a, Some(p)));
            let parsed: IpAddr = addr.parse().context("invalid desired address")?;
            ensure!(
                parsed.is_ipv4() == (width == 32),
                "wrong desired address family"
            );
            let prefix: u8 = prefix.map(str::parse).transpose()?.unwrap_or(width);
            ensure!(prefix <= width, "invalid desired prefix");
            let addr = addr
                .parse::<T>()
                .map_err(|_| anyhow::anyhow!("invalid desired address family"))?;
            Ok((addr, prefix))
        })
        .collect()
}

/// JSON equality where 620 equals 620.0, but only when f64 keeps every integer bit.
fn same_json(a: &Value, b: &Value) -> bool {
    use Value::{Array, Number, Object};
    match (a, b) {
        (Number(x), Number(y)) => {
            if x == y {
                return true;
            }
            if x.is_f64() == y.is_f64() {
                return false;
            }
            let integer = if x.is_f64() { y } else { x };
            const EXACT: i64 = 1i64 << 53;
            integer
                .as_i64()
                .is_some_and(|n| (-EXACT..=EXACT).contains(&n))
                && x.as_f64() == y.as_f64()
        }
        (Array(x), Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same_json(p, q)),
        (Object(x), Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, p)| y.get(k).is_some_and(|q| same_json(p, q)))
        }
        _ => a == b,
    }
}

// ---- Dataplane ----

/// The applied state that the bridge reports.
#[derive(Debug, Clone, PartialEq)]
pub struct Dataplane {
    pub generation: String,
    pub circuits: BTreeSet<String>,
    pub capacity: Option<u32>,
}

#[derive(Deserialize)]
enum State {
    Report(Report),
    Unavailable(serde::de::IgnoredAny),
}

#[derive(Deserialize)]
struct Report {
    generation: String,
    report_schema: u32,
    transaction: Vec<u8>,
    #[serde(default)]
    applied_circuit_capacity: Option<u32>,
}

/// The LibreQoS runtime state from `<lqos_state>/topology/topology_runtime_status.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct Runtime {
    /// True when `schema_version` is 1, `ready` is true and the shaping generation is 64 hex.
    pub ready: bool,
    /// Empty when the file has no shaping generation.
    pub shaping_generation: String,
}

/// None when the file is missing or is not JSON.
pub fn read_runtime(lqos_state: &Path) -> Option<Runtime> {
    let path = lqos_state.join("topology/topology_runtime_status.json");
    let v: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let shaping_generation = v["shaping_generation"].as_str().unwrap_or("").to_string();
    let hex =
        shaping_generation.len() == 64 && shaping_generation.bytes().all(|b| b.is_ascii_hexdigit());
    Some(Runtime {
        ready: v["schema_version"] == 1 && v["ready"] == true && hex,
        shaping_generation,
    })
}

/// True when the runtime is ready, the bridge applied its shaping generation,
/// and the applied circuits are exactly the circuits of `rows`.
/// Generations are content hashes: a write that keeps the same world keeps the same generation.
pub fn dataplane_ok(d: &Dataplane, rt: &Runtime, rows: &[Row]) -> bool {
    let want: BTreeSet<String> = rows
        .iter()
        .map(|r| r.circuit_id.trim().to_string())
        .collect();
    // Subset, not equal: the bridge also holds dynamic circuits of unknown IPs.
    rt.ready && d.generation == rt.shaping_generation && want.is_subset(&d.circuits)
}

/// Ask the bridge analytics socket for its applied state. Time limit: 2 s.
/// `Ok(None)`: the bridge has no report yet. All other failures are errors.
pub async fn read_dataplane(socket: &Path) -> anyhow::Result<Option<Dataplane>> {
    let (state, peer_pid): (State, u32) = request_with_peer(
        socket,
        "state",
        serde_json::json!({"kind":"state","limit":1}),
    )
    .await?;
    match state {
        State::Report(report) => from_report(report, peer_pid).map(Some),
        // The producer text is not kept: it can hold subscriber identifiers.
        State::Unavailable(_) => Ok(None),
    }
}

fn from_report(report: Report, peer_pid: u32) -> anyhow::Result<Dataplane> {
    ensure!(
        report.report_schema == 1 && peer_pid > 0,
        "unsupported applied report"
    );
    ensure!(
        !report.generation.is_empty()
            && report.generation.len() <= 128
            && !report.generation.chars().any(char::is_control),
        "invalid applied identity"
    );
    ensure!(
        !report.transaction.is_empty() && report.transaction.len() <= MAX_SNAPSHOT,
        "invalid applied transaction size"
    );
    let mut bytes = report.transaction.as_slice();
    let tx: Value =
        ciborium::from_reader(&mut bytes).context("invalid applied transaction CBOR")?;
    ensure!(
        bytes.is_empty() && tx.is_object(),
        "invalid applied transaction envelope"
    );
    ensure!(
        tx["schema_version"]
            .as_u64()
            .is_some_and(|v| v > 0 && u32::try_from(v).is_ok()),
        "invalid transaction schema identifier"
    );
    ensure!(
        tx["generation"].as_str() == Some(report.generation.as_str()),
        "applied transaction identity mismatch"
    );
    Ok(Dataplane {
        generation: report.generation,
        circuits: leaf_circuits(&tx)?,
        capacity: report.applied_circuit_capacity,
    })
}

/// The circuit IDs of the `leaf_ops` upserts. A duplicate ID is an error.
fn leaf_circuits(tx: &Value) -> anyhow::Result<BTreeSet<String>> {
    let list = tx["leaf_ops"]
        .as_array()
        .context("leaf_ops is not an array")?;
    let mut out = BTreeSet::new();
    for op in list {
        ensure!(
            op["op"] == "upsert",
            "leaf_ops holds an op that is not upsert"
        );
        let id = op["circuit_id"].as_str().context("op without circuit_id")?;
        ensure!(out.insert(id.to_owned()), "duplicate leaf_ops identity");
    }
    Ok(out)
}

// ---- Bridge IPC: CBOR request, one SCM_RIGHTS descriptor, CBOR snapshot in that file ----

const MAX_SNAPSHOT: usize = 2 * 1024 * 1024;

/// Read up to 4 header bytes and the descriptors that come with them.
fn receive(stream: &UnixStream, header: &mut [u8; 4]) -> std::io::Result<(usize, Vec<OwnedFd>)> {
    // Linux permits at most 253 SCM_RIGHTS descriptors in one message.
    const FD_BYTES: u32 = 253 * std::mem::size_of::<libc::c_int>() as u32;
    // SAFETY: the iovec and the aligned control buffer live for the call, and the kernel
    // writes only inside them. CMSG_FIRSTHDR/NXTHDR stay inside msg_controllen. The data
    // length is cmsg_len minus the header (saturating), so reads stay inside that cmsg.
    // Each SCM_RIGHTS descriptor is new and owned only by us, so from_raw_fd takes it once.
    unsafe {
        let space = libc::CMSG_SPACE(FD_BYTES) as usize;
        let mut control = vec![0u64; space.div_ceil(8)];
        let mut iov = libc::iovec {
            iov_base: header.as_mut_ptr().cast(),
            iov_len: header.len(),
        };
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = control.as_mut_ptr().cast();
        msg.msg_controllen = space as _;
        let flags = libc::MSG_DONTWAIT | libc::MSG_CMSG_CLOEXEC;
        let n = libc::recvmsg(stream.as_raw_fd(), &mut msg, flags);
        if n < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut fds = Vec::new();
        let mut c = libc::CMSG_FIRSTHDR(&msg);
        while !c.is_null() {
            if (*c).cmsg_level == libc::SOL_SOCKET && (*c).cmsg_type == libc::SCM_RIGHTS {
                let data = libc::CMSG_DATA(c).cast::<libc::c_int>();
                let len = ((*c).cmsg_len as usize).saturating_sub(libc::CMSG_LEN(0) as usize);
                for i in 0..len / std::mem::size_of::<libc::c_int>() {
                    fds.push(OwnedFd::from_raw_fd(data.add(i).read_unaligned()));
                }
            }
            c = libc::CMSG_NXTHDR(&msg, c);
        }
        Ok((n as usize, fds))
    }
}

fn decode<T: serde::de::DeserializeOwned>(mut bytes: &[u8]) -> anyhow::Result<T> {
    let value = ciborium::from_reader(&mut bytes).context("invalid analytics CBOR")?;
    ensure!(bytes.is_empty(), "trailing analytics data");
    Ok(value)
}

async fn request_with_peer<T: serde::de::DeserializeOwned>(
    path: &Path,
    kind: &str,
    fields: Value,
) -> anyhow::Result<(T, u32)> {
    tokio::time::timeout(Duration::from_secs(2), async {
        let mut stream = UnixStream::connect(path)
            .await
            .context("analytics socket unavailable")?;
        let peer_pid = stream
            .peer_cred()?
            .pid()
            .and_then(|p| u32::try_from(p).ok())
            .context("analytics peer PID unavailable")?;
        let mut request = Vec::new();
        ciborium::into_writer(&fields, &mut request)?;
        stream
            .write_all(&(request.len() as u32).to_be_bytes())
            .await?;
        stream.write_all(&request).await?;
        let mut header = [0; 4];
        let (received, mut fds) = loop {
            stream.readable().await?;
            match stream.try_io(Interest::READABLE, || receive(&stream, &mut header)) {
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
                result => break result?,
            }
        };
        ensure!(
            received > 0 && fds.len() == 1,
            "analytics reply needs one descriptor"
        );
        let file = std::fs::File::from(fds.pop().unwrap());
        stream.read_exact(&mut header[received..]).await?;
        let length = u32::from_be_bytes(header) as usize;
        ensure!(
            (1..=1024).contains(&length),
            "analytics reply header too large"
        );
        let mut reply = vec![0; length];
        stream.read_exact(&mut reply).await?;
        #[derive(Deserialize)]
        struct Reply {
            kind: Option<String>,
            snapshot_len: usize,
        }
        let reply: Reply = decode(&reply)?;
        ensure!(
            reply.kind.as_deref() == Some(kind),
            "unexpected analytics reply kind"
        );
        ensure!(
            (1..=MAX_SNAPSHOT).contains(&reply.snapshot_len),
            "analytics snapshot too large"
        );
        let meta = file.metadata()?;
        ensure!(
            meta.is_file() && meta.len() >= reply.snapshot_len as u64,
            "invalid analytics descriptor length"
        );
        // Read at offset zero without mmap: a truncated producer file gives an error.
        let mut bytes = vec![0; reply.snapshot_len];
        file.read_exact_at(&mut bytes, 0)?;
        Ok((decode(&bytes)?, peer_pid))
    })
    .await
    .context("analytics request timed out")?
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::io::{Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixListener;
    use std::time::Duration;

    const NET: &str = r#"{"P":{"downloadBandwidthMbps":20}}"#;

    fn row(circuit: &str) -> Row {
        Row {
            circuit_id: circuit.into(),
            circuit_name: "Client".into(),
            device_id: "D".into(),
            device_name: "Device".into(),
            parent_node: "P".into(),
            parent_node_id: "node-id".into(),
            anchor_node_id: String::new(),
            mac: "AA-BB-CC-DD-EE-FF".into(),
            ipv4: "100.64.0.2, 100.64.0.1/24".into(),
            ipv6: "2001:db8::1".into(),
            down_min: "1".into(),
            up_min: "2".into(),
            down_max: "20".into(),
            up_max: "10".into(),
            comment: String::new(),
            kind: None,
        }
    }

    fn state_dir() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("topology")).unwrap();
        std::fs::copy(
            "tests/fixtures/topology_import.json",
            d.path().join("topology/topology_import.json"),
        )
        .unwrap();
        d
    }

    #[test]
    fn import_matches_written_pair() {
        let d = state_dir();
        assert!(control_plane_ok(d.path(), NET, &[row("C")]));
        let empty = tempfile::tempdir().unwrap();
        assert!(!control_plane_ok(empty.path(), NET, &[row("C")]));
    }

    #[test]
    fn import_with_other_rate_does_not_match() {
        let d = state_dir();
        for set in [
            |r: &mut Row| r.down_min = "3".into(),
            |r: &mut Row| r.up_min = "3".into(),
            |r: &mut Row| r.down_max = "25".into(),
            |r: &mut Row| r.up_max = "25".into(),
            |r: &mut Row| r.ipv4 = "100.64.0.3".into(),
        ] {
            let mut r = row("C");
            set(&mut r);
            assert!(!control_plane_ok(d.path(), NET, &[r]));
        }
        let node = r#"{"P":{"downloadBandwidthMbps":21}}"#;
        assert!(!control_plane_ok(d.path(), node, &[row("C")]));
    }

    /// The import form of LibreQoS 3.0.11 for the source `libreqos_network` (probe of 2026-12-06):
    /// `compatibility_network_json` is empty and each device `comment` is empty.
    fn lqnet_state_dir() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("topology")).unwrap();
        std::fs::copy(
            "tests/fixtures/lqnet/topology_import.json",
            d.path().join("topology/topology_import.json"),
        )
        .unwrap();
        d
    }

    fn commented(circuit: &str) -> Row {
        let mut r = row(circuit);
        r.comment = "PPP".into();
        r
    }

    #[test]
    fn libreqos_network_import_proves_devices() {
        let d = lqnet_state_dir();
        assert!(control_plane_ok(d.path(), NET, &[commented("C")]));
    }

    #[test]
    fn libreqos_network_import_with_other_rate_fails() {
        let d = lqnet_state_dir();
        let mut r = commented("C");
        r.down_max = "25".into();
        assert!(!control_plane_ok(d.path(), NET, &[r]));
    }

    #[test]
    fn libreqos_network_import_with_missing_circuit_fails() {
        let d = lqnet_state_dir();
        assert!(!control_plane_ok(
            d.path(),
            NET,
            &[commented("C"), commented("X")]
        ));
    }

    #[test]
    fn legacy_import_still_compares_the_comment() {
        let d = state_dir();
        assert!(!control_plane_ok(d.path(), NET, &[commented("C")]));
    }

    fn applied(generation: &str, circuits: &[&str]) -> Dataplane {
        Dataplane {
            generation: generation.into(),
            circuits: circuits.iter().map(|c| c.to_string()).collect(),
            capacity: None,
        }
    }

    const G2: &str = "2222222222222222222222222222222222222222222222222222222222222222";

    fn ready(generation: &str) -> Runtime {
        Runtime {
            ready: true,
            shaping_generation: generation.into(),
        }
    }

    #[test]
    fn dataplane_needs_the_runtime_generation() {
        let d = applied(G2, &["C1", "C2"]);
        let rows = [row("C1"), row("C2")];
        // The same generation as before the write passes: generations are content hashes.
        assert!(dataplane_ok(&d, &ready(G2), &rows));
        assert!(!dataplane_ok(&d, &ready(&"1".repeat(64)), &rows));
        let not_ready = Runtime {
            ready: false,
            ..ready(G2)
        };
        assert!(!dataplane_ok(&d, &not_ready, &rows));
    }

    #[test]
    fn dataplane_needs_every_written_circuit() {
        let d = applied(G2, &["C1", "C2"]);
        let rt = ready(G2);
        // The bridge can have more circuits: dynamic circuits of unknown IPs.
        assert!(dataplane_ok(&d, &rt, &[row("C1")]));
        assert!(!dataplane_ok(&d, &rt, &[row("C1"), row("C2"), row("C3")]));
        // Two devices of one circuit give one circuit ID.
        assert!(dataplane_ok(&d, &rt, &[row("C1"), row("C1"), row("C2")]));
    }

    #[test]
    fn runtime_is_ready_only_with_schema_1_ready_and_64_hex() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(read_runtime(d.path()), None);
        std::fs::create_dir(d.path().join("topology")).unwrap();
        let write = |v: Value| {
            std::fs::write(
                d.path().join("topology/topology_runtime_status.json"),
                v.to_string(),
            )
            .unwrap()
        };
        write(json!({"schema_version":1,"ready":true,"shaping_generation":G2}));
        assert_eq!(read_runtime(d.path()), Some(ready(G2)));
        for bad in [
            json!({"schema_version":2,"ready":true,"shaping_generation":G2}),
            json!({"schema_version":1,"ready":false,"shaping_generation":G2}),
            json!({"schema_version":1,"ready":true,"shaping_generation":"g2"}),
            json!({"schema_version":1,"ready":true}),
        ] {
            write(bad.clone());
            assert!(!read_runtime(d.path()).unwrap().ready, "{bad}");
        }
    }

    /// Send bytes with these descriptors, as the bridge sends the first header byte.
    fn send_with_fds(socket: i32, bytes: &[u8], fds: &[i32]) {
        let size = std::mem::size_of_val(fds) as u32;
        // SAFETY: the control buffer is aligned and large enough for all descriptors.
        unsafe {
            let mut iov = libc::iovec {
                iov_base: bytes.as_ptr() as *mut _,
                iov_len: bytes.len(),
            };
            let space = libc::CMSG_SPACE(size) as usize;
            let mut control = vec![0u64; space.div_ceil(8)];
            let mut msg: libc::msghdr = std::mem::zeroed();
            msg.msg_iov = &mut iov;
            msg.msg_iovlen = 1;
            if !fds.is_empty() {
                msg.msg_control = control.as_mut_ptr().cast();
                msg.msg_controllen = space as _;
                let c = libc::CMSG_FIRSTHDR(&msg);
                (*c).cmsg_level = libc::SOL_SOCKET;
                (*c).cmsg_type = libc::SCM_RIGHTS;
                (*c).cmsg_len = libc::CMSG_LEN(size) as _;
                let data = libc::CMSG_DATA(c).cast::<libc::c_int>();
                for (i, fd) in fds.iter().enumerate() {
                    data.add(i).write_unaligned(*fd);
                }
            }
            assert!(libc::sendmsg(socket, &msg, 0) > 0);
        }
    }

    type Served = (tempfile::TempDir, std::thread::JoinHandle<()>);

    /// A fake bridge: it answers one `state` request with these snapshot bytes.
    fn serve(payload: Vec<u8>) -> Served {
        serve_with(payload, "state", None, 1)
    }

    /// A fake bridge with a reply kind, a snapshot_len (None: the real length) and a descriptor count.
    fn serve_with(payload: Vec<u8>, kind: &str, length: Option<usize>, count: usize) -> Served {
        let kind = kind.to_owned();
        let dir = tempfile::tempdir().unwrap();
        let listener = UnixListener::bind(dir.path().join("analytics.sock")).unwrap();
        let file_path = dir.path().join("snapshot.cbor");
        let thread = std::thread::spawn(move || {
            answer(&listener, &file_path, &payload, &kind, length, count)
        });
        (dir, thread)
    }

    /// A fake bridge for other modules: it answers one `state` request for each payload it receives.
    pub(crate) fn serve_each(payloads: std::sync::mpsc::Receiver<Vec<u8>>) -> Served {
        let dir = tempfile::tempdir().unwrap();
        let listener = UnixListener::bind(dir.path().join("analytics.sock")).unwrap();
        let file_path = dir.path().join("snapshot.cbor");
        let thread = std::thread::spawn(move || {
            for payload in payloads {
                answer(&listener, &file_path, &payload, "state", None, 1);
            }
        });
        (dir, thread)
    }

    fn answer(
        listener: &UnixListener,
        file_path: &Path,
        payload: &[u8],
        kind: &str,
        length: Option<usize>,
        count: usize,
    ) {
        let (mut socket, _) = listener.accept().unwrap();
        let mut head = [0; 4];
        socket.read_exact(&mut head).unwrap();
        let mut request = vec![0; u32::from_be_bytes(head) as usize];
        socket.read_exact(&mut request).unwrap();
        let request: Value = ciborium::from_reader(request.as_slice()).unwrap();
        assert_eq!(request, json!({"kind":"state","limit":1}));
        std::fs::write(file_path, payload).unwrap();
        let file = std::fs::File::open(file_path).unwrap();
        let mut reply = Vec::new();
        ciborium::into_writer(
            &json!({"kind":kind,"snapshot_len":length.unwrap_or(payload.len())}),
            &mut reply,
        )
        .unwrap();
        let header = (reply.len() as u32).to_be_bytes();
        let fds = vec![file.as_raw_fd(); count];
        send_with_fds(socket.as_raw_fd(), &header[..1], &fds);
        let _ = socket.write_all(&header[1..]);
        let _ = socket.write_all(&reply);
    }

    pub(crate) fn cbor(v: &Value) -> Vec<u8> {
        let mut out = Vec::new();
        ciborium::into_writer(v, &mut out).unwrap();
        out
    }

    async fn read_served(payload: Vec<u8>) -> anyhow::Result<Option<Dataplane>> {
        let (dir, server) = serve(payload);
        let result = read_dataplane(&dir.path().join("analytics.sock")).await;
        server.join().unwrap();
        result
    }

    #[tokio::test]
    async fn read_dataplane_reads_the_applied_report() {
        let report = std::fs::read("tests/fixtures/state_report.cbor").unwrap();
        let d = read_served(report).await.unwrap().unwrap();
        assert_eq!(d.generation, "g1");
        assert_eq!(d.circuits, BTreeSet::from(["C1".into(), "C2".into()]));
        assert_eq!(d.capacity, Some(1000));
    }

    fn report(schema: u32, tx: Value) -> Vec<u8> {
        cbor(&json!({"Report":{"generation":"g1","report_schema":schema,"transaction":cbor(&tx)}}))
    }

    #[tokio::test]
    async fn bad_report_schema_is_an_error() {
        let tx = json!({"schema_version":6,"generation":"g1","leaf_ops":[]});
        assert!(read_served(report(1, tx.clone())).await.unwrap().is_some());
        let e = read_served(report(2, tx)).await.unwrap_err();
        assert_eq!(e.to_string(), "unsupported applied report");
    }

    #[tokio::test]
    async fn bad_bridge_replies_are_errors() {
        let leaf = json!({"op":"upsert","circuit_id":"C1"});
        for (tx, want) in [
            (
                json!({"schema_version":6,"generation":"g2","leaf_ops":[]}),
                "applied transaction identity mismatch",
            ),
            (
                json!({"schema_version":0,"generation":"g1","leaf_ops":[]}),
                "invalid transaction schema identifier",
            ),
            (
                json!({"schema_version":6,"generation":"g1"}),
                "leaf_ops is not an array",
            ),
            (
                json!({"schema_version":6,"generation":"g1","leaf_ops":[leaf, leaf]}),
                "duplicate leaf_ops identity",
            ),
        ] {
            let e = read_served(report(1, tx)).await.unwrap_err();
            assert_eq!(e.to_string(), want);
        }
        let e = read_served(vec![0xff, 0xff]).await.unwrap_err();
        assert_eq!(e.to_string(), "invalid analytics CBOR");
    }

    #[tokio::test]
    async fn unavailable_is_no_report_yet() {
        let state = cbor(&json!({"Unavailable":"private-subscriber-reference"}));
        assert!(read_served(state).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn ipc_rejects_bad_descriptors_sizes_and_kinds() {
        let report = std::fs::read("tests/fixtures/state_report.cbor").unwrap();
        let n = report.len();
        for (kind, length, count, want) in [
            ("state", None, 0, "analytics reply needs one descriptor"),
            ("state", None, 2, "analytics reply needs one descriptor"),
            ("state", Some(0), 1, "analytics snapshot too large"),
            (
                "state",
                Some(MAX_SNAPSHOT + 1),
                1,
                "analytics snapshot too large",
            ),
            (
                "state",
                Some(n + 1),
                1,
                "invalid analytics descriptor length",
            ),
            ("health", None, 1, "unexpected analytics reply kind"),
        ] {
            let (dir, server) = serve_with(report.clone(), kind, length, count);
            let e = read_dataplane(&dir.path().join("analytics.sock"))
                .await
                .unwrap_err();
            server.join().unwrap();
            assert_eq!(e.to_string(), want, "{kind}/{length:?}/{count}");
            // Both sides must close every received descriptor after a failure.
            let file = dir.path().join("snapshot.cbor");
            let open = std::fs::read_dir("/proc/self/fd")
                .unwrap()
                .filter_map(Result::ok)
                .filter(|fd| std::fs::read_link(fd.path()).is_ok_and(|p| p == file))
                .count();
            assert_eq!(open, 0, "descriptor leak for {kind}/{length:?}/{count}");
        }
    }

    #[tokio::test]
    async fn read_dataplane_errors_without_socket_or_answer() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            read_dataplane(&dir.path().join("missing.sock"))
                .await
                .is_err()
        );
        let listener = UnixListener::bind(dir.path().join("socket")).unwrap();
        let server = std::thread::spawn(move || {
            let (_socket, _) = listener.accept().unwrap();
            std::thread::sleep(Duration::from_millis(2300));
        });
        let e = read_dataplane(&dir.path().join("socket"))
            .await
            .unwrap_err();
        assert!(e.to_string().contains("timed out"), "{e:#}");
        server.join().unwrap();
    }

    #[test]
    fn pending_roundtrips_as_json() {
        let p = Pending {
            since: 1,
            cycles: 2,
            notified: false,
            nonce: "n".into(),
        };
        let text = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<Pending>(&text).unwrap(), p);
        // A file from the older version with the fence fields still parses.
        let old =
            r#"{"since":1,"cycles":2,"generation_before":"g1","before_known":false,"nonce":"n"}"#;
        assert_eq!(serde_json::from_str::<Pending>(old).unwrap(), p);
    }

    /// Live check against the pair the old service wrote on this host.
    #[test]
    #[ignore]
    fn live_import_matches_live_pair() {
        let (net, csv) = (
            "/opt/libreqos/src/network.json",
            "/opt/libreqos/src/ShapedDevices.csv",
        );
        if !Path::new(net).exists() || !Path::new(csv).exists() {
            return;
        }
        let network = std::fs::read_to_string(net).unwrap();
        let mut rows: Vec<Row> = csv::Reader::from_path(csv)
            .unwrap()
            .deserialize()
            .collect::<Result<_, _>>()
            .unwrap();
        let state = Path::new("/opt/libreqos/state");
        assert!(control_plane_ok(state, &network, &rows));
        // The check is not empty: one changed rate must fail.
        rows[0].down_max.push('1');
        assert!(!control_plane_ok(state, &network, &rows));
    }
}
