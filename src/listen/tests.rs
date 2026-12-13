use super::*;
use crate::cycle::{Paths, run_cycle};
use crate::mikrotik::MikrotikConnector;
use crate::routeros::RosRow;
use crate::settings::Settings;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use std::time::Instant;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::time::{sleep, timeout};

const PPP: &str = "/ppp/active";
const LEASE: &str = "/ip/dhcp-server/lease";
const MS: Duration = Duration::from_millis(1);

const FAST: Timing = Timing {
    ping: Duration::from_millis(100),
    reply: Duration::from_millis(200),
    retry_min: Duration::from_millis(50),
    retry_max: Duration::from_millis(200),
    refused: Duration::from_millis(800),
};

fn row(kv: &[(&str, &str)]) -> RosRow {
    kv.iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn ppp(id: &str, name: &str, ip: &str) -> RosRow {
    row(&[(".id", id), ("name", name), ("address", ip)])
}

// ---- a small RouterOS API server on a real TCP socket ----

#[derive(Default)]
struct State {
    tables: BTreeMap<String, Vec<RosRow>>,
    listeners: Vec<(String, String, UnboundedSender<Vec<u8>>)>,
    /// `listen` on these paths gets a `!trap`.
    trap: BTreeSet<String>,
    /// The login gets a `!trap`.
    refuse: bool,
    /// The connection stays open and no answer comes (a router that lost its power).
    silent: bool,
    logins: usize,
    conns: Vec<tokio::task::AbortHandle>,
}

#[derive(Clone)]
struct Mock {
    port: u16,
    st: Arc<Mutex<State>>,
}

fn sentence(words: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    for w in words {
        let n = w.len();
        match n {
            0..0x80 => out.push(n as u8),
            _ => out.extend([(n >> 8) as u8 | 0x80, n as u8]),
        }
        out.extend(w.as_bytes());
    }
    out.push(0);
    out
}

fn re(tag: &str, r: &RosRow) -> Vec<u8> {
    let mut w = vec!["!re".to_string(), format!(".tag={tag}")];
    w.extend(r.iter().map(|(k, v)| format!("={k}={v}")));
    sentence(&w)
}

async fn read_sentence(rd: &mut (impl AsyncReadExt + Unpin)) -> Option<Vec<String>> {
    let mut words = Vec::new();
    loop {
        let a = rd.read_u8().await.ok()? as usize;
        let n = match a {
            0 => return Some(words),
            1..0x80 => a,
            _ => ((a & 0x3f) << 8) | rd.read_u8().await.ok()? as usize,
        };
        let mut b = vec![0; n];
        rd.read_exact(&mut b).await.ok()?;
        words.push(String::from_utf8(b).unwrap());
    }
}

impl Mock {
    async fn start() -> Mock {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let m = Mock {
            port: l.local_addr().unwrap().port(),
            st: Default::default(),
        };
        let me = m.clone();
        tokio::spawn(async move {
            while let Ok((sock, _)) = l.accept().await {
                let h = tokio::spawn(me.clone().serve(sock)).abort_handle();
                me.st.lock().unwrap().conns.push(h);
            }
        });
        m
    }

    async fn serve(self, sock: tokio::net::TcpStream) {
        let (mut rd, mut wr) = sock.into_split();
        let (tx, mut rx) = unbounded_channel::<Vec<u8>>();
        let write = async move {
            while let Some(b) = rx.recv().await {
                if wr.write_all(&b).await.is_err() {
                    return;
                }
            }
        };
        let read = async move {
            while let Some(words) = read_sentence(&mut rd).await {
                let tag = words
                    .iter()
                    .find_map(|w| w.strip_prefix(".tag="))
                    .unwrap_or_default()
                    .to_string();
                let t = format!(".tag={tag}");
                let trap = |m: &str| {
                    let mut b = sentence(&["!trap".into(), t.clone(), format!("=message={m}")]);
                    b.extend(sentence(&["!done".into(), t.clone()]));
                    b
                };
                let mut st = self.st.lock().unwrap();
                if st.silent {
                    continue;
                }
                let cmd = words[0].as_str();
                if cmd == "/login" {
                    st.logins += 1;
                    let ok = !st.refuse;
                    let done = sentence(&["!done".into(), t.clone()]);
                    let _ = tx.send(if ok { done } else { trap("invalid user") });
                } else if let Some(path) = cmd.strip_suffix("/listen") {
                    if st.trap.contains(path) {
                        let _ = tx.send(trap("no such command"));
                    } else {
                        st.listeners.push((path.into(), tag, tx.clone()));
                    }
                } else if let Some(path) = cmd.strip_suffix("/print") {
                    let mut b: Vec<u8> = (st.tables.get(path).into_iter().flatten())
                        .flat_map(|r| re(&tag, r))
                        .collect();
                    b.extend(sentence(&["!done".into(), t]));
                    let _ = tx.send(b);
                }
            }
        };
        tokio::select! { _ = write => {}, _ = read => {} }
    }

    /// Send one event to each `listen` of `path`.
    fn push(&self, path: &str, r: &RosRow) {
        for (p, tag, tx) in &self.st.lock().unwrap().listeners {
            if p == path {
                let _ = tx.send(re(tag, r));
            }
        }
    }

    fn cut(&self) {
        let mut st = self.st.lock().unwrap();
        st.listeners.clear();
        st.conns.drain(..).for_each(|h| h.abort());
    }

    fn logins(&self) -> usize {
        self.st.lock().unwrap().logins
    }

    fn settings(&self) -> Settings {
        let text = format!(
            "[speed]\npppoe_default = \"50M/50M\"\n[[router]]\nname = \"R1\"\nrole = \"distribution\"\n\
             address = \"127.0.0.1\"\nport = {}\nusername = \"u\"\npassword = \"p\"\n",
            self.port
        );
        toml::from_str(&text).unwrap()
    }

    /// Start `watch` and take the signal of the new session.
    async fn watched(&self) -> Arc<Notify> {
        let wake = Arc::new(Notify::new());
        let r = self.settings().router.remove(0);
        tokio::spawn(watch(r, wake.clone(), FAST));
        assert!(woke(&wake).await, "a new session gives one signal");
        wake
    }
}

async fn woke(n: &Notify) -> bool {
    timeout(2000 * MS, n.notified()).await.is_ok()
}

async fn quiet(n: &Notify) -> bool {
    timeout(300 * MS, n.notified()).await.is_err()
}

// ---- which events give a signal ----

#[tokio::test]
async fn new_address_gives_a_signal() {
    let m = Mock::start().await;
    let wake = m.watched().await;
    assert!(quiet(&wake).await, "an idle router gives no signal");
    m.push(PPP, &ppp("*1", "ana", "10.0.0.5"));
    assert!(woke(&wake).await);
    // The same client comes back with another address.
    m.push(PPP, &ppp("*2", "ana", "10.0.0.6"));
    assert!(woke(&wake).await);
}

#[tokio::test]
async fn repeated_row_gives_no_signal() {
    let m = Mock::start().await;
    let wake = m.watched().await;
    let lease = row(&[
        (".id", "*A"),
        ("address", "10.5.0.2"),
        ("mac-address", "AA:BB:CC:00:00:01"),
        ("status", "bound"),
    ]);
    m.push(LEASE, &lease);
    assert!(woke(&wake).await);
    m.push(LEASE, &lease);
    assert!(quiet(&wake).await, "a lease renewal changes nothing");
}

#[tokio::test]
async fn disconnect_gives_no_signal() {
    let m = Mock::start().await;
    let wake = m.watched().await;
    let wait = [
        (".id", "*A"),
        ("address", "10.5.0.2"),
        ("status", "waiting"),
    ];
    m.push(PPP, &row(&[(".id", "*1"), (".dead", "yes")]));
    m.push(LEASE, &row(&wait));
    assert!(quiet(&wake).await, "the grace time handles a disconnect");
}

#[tokio::test]
async fn same_address_after_a_disconnect_gives_a_signal() {
    let m = Mock::start().await;
    let wake = m.watched().await;
    let a = ppp("*1", "ana", "10.0.0.5");
    m.push(PPP, &a);
    assert!(woke(&wake).await);
    m.push(PPP, &row(&[(".id", "*1"), (".dead", "yes")]));
    m.push(PPP, &a);
    assert!(woke(&wake).await);
}

// ---- reliability ----

#[tokio::test]
async fn lost_connection_comes_back_with_a_signal() {
    let m = Mock::start().await;
    let wake = m.watched().await;
    for _ in 0..3 {
        m.cut();
        assert!(woke(&wake).await, "events can be lost during the break");
        m.push(PPP, &ppp("*1", "ana", "10.0.0.5"));
        assert!(woke(&wake).await);
    }
}

#[tokio::test]
async fn silent_router_is_found_and_connected_again() {
    let m = Mock::start().await;
    let wake = m.watched().await;
    m.st.lock().unwrap().silent = true;
    sleep(500 * MS).await;
    m.st.lock().unwrap().silent = false;
    m.cut();
    assert!(woke(&wake).await);
    assert!(m.logins() >= 2);
}

#[tokio::test]
async fn half_open_session_is_dropped() {
    let m = Mock::start().await;
    let wake = m.watched().await;
    // The old connection stays open but never answers; only new connections work.
    m.st.lock().unwrap().silent = true;
    sleep(150 * MS).await;
    m.st.lock().unwrap().silent = false;
    assert!(woke(&wake).await, "no answer in time: a new session");
    assert_eq!(m.logins(), 2);
}

#[tokio::test]
async fn refused_table_does_not_stop_the_others() {
    let m = Mock::start().await;
    m.st.lock().unwrap().trap = BTreeSet::from(["/ip/hotspot/active".into()]);
    let wake = m.watched().await;
    sleep(400 * MS).await;
    m.push(PPP, &ppp("*1", "ana", "10.0.0.5"));
    assert!(woke(&wake).await);
    assert_eq!(m.logins(), 1, "the session stays");
}

#[tokio::test]
async fn refused_login_is_not_repeated_fast() {
    let m = Mock::start().await;
    m.st.lock().unwrap().refuse = true;
    let wake = Arc::new(Notify::new());
    let r = m.settings().router.remove(0);
    tokio::spawn(watch(r, wake.clone(), FAST));
    sleep(600 * MS).await;
    assert_eq!(m.logins(), 1);
    m.st.lock().unwrap().refuse = false;
    assert!(
        woke(&wake).await,
        "a corrected login works without a restart"
    );
}

// ---- the wait between two cycles ----

const SEC: Duration = Duration::from_secs(1);

async fn waited(wake: &Notify) -> u64 {
    let t = tokio::time::Instant::now();
    wait_next(wake, 120 * SEC, 20 * SEC, 2 * SEC).await;
    t.elapsed().as_secs()
}

#[tokio::test(start_paused = true)]
async fn no_event_waits_the_full_interval() {
    assert_eq!(waited(&Notify::new()).await, 120);
}

#[tokio::test(start_paused = true)]
async fn event_after_the_gap_waits_only_the_settle_time() {
    let wake = Arc::new(Notify::new());
    let w = wake.clone();
    tokio::spawn(async move {
        sleep(50 * SEC).await;
        w.notify_one();
    });
    assert_eq!(waited(&wake).await, 52);
}

#[tokio::test(start_paused = true)]
async fn event_storm_keeps_the_gap_and_joins_the_events() {
    let wake = Arc::new(Notify::new());
    let w = wake.clone();
    tokio::spawn(async move {
        for _ in 0..190 {
            w.notify_one();
            sleep(100 * MS).await;
        }
    });
    assert_eq!(waited(&wake).await, 20);
    assert_eq!(waited(&wake).await, 120, "one cycle took all the events");
}

#[tokio::test(start_paused = true)]
async fn event_during_the_cycle_is_kept() {
    let wake = Notify::new();
    wake.notify_one();
    assert_eq!(waited(&wake).await, 20);
}

// ---- integrity: real session, real cycle, real files ----

fn paths(d: &std::path::Path) -> Paths {
    std::fs::create_dir_all(d.join("lq")).unwrap();
    std::fs::create_dir_all(d.join("lqstate/topology")).unwrap();
    std::fs::write(
        d.join("lqos.conf"),
        "[topology]\nsource = \"shaped_devices\"\n",
    )
    .unwrap();
    Paths {
        state: d.join("state"),
        lqos_dir: d.join("lq"),
        lqos_state: d.join("lqstate"),
        socket: d.join("missing.sock"),
        lqos_conf: d.join("lqos.conf"),
    }
}

/// Circuit name to (circuit ID, IPv4) of the written CSV.
fn written(p: &Paths) -> BTreeMap<String, (String, String)> {
    let mut r = csv::Reader::from_path(p.lqos_dir.join("ShapedDevices.csv")).unwrap();
    let h = r.headers().unwrap().clone();
    let col = |n: &str| h.iter().position(|x| x == n).unwrap();
    let (id, name, ip) = (col("Circuit ID"), col("Circuit Name"), col("IPv4"));
    r.records()
        .map(|x| x.unwrap())
        .map(|x| (x[name].to_string(), (x[id].to_string(), x[ip].to_string())))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn flap_storm_ends_with_the_true_addresses() {
    const N: usize = 300;
    const EVENTS: usize = 3000;
    let m = Mock::start().await;
    fn ip(i: usize) -> String {
        format!("10.1.{}.{}", i / 250, i % 250 + 1)
    }
    let mut pool: Vec<usize> = (0..N).collect();
    fn table(pool: &[usize]) -> Vec<RosRow> {
        (pool.iter().enumerate())
            .map(|(c, &i)| ppp(&format!("*{c:X}"), &format!("client{c:03}"), &ip(i)))
            .collect()
    }
    m.st.lock().unwrap().tables.insert(PPP.into(), table(&pool));
    let dir = tempfile::tempdir().unwrap();
    let (s, p) = (m.settings(), paths(dir.path()));
    let wake = m.watched().await;
    let mut sessions = BTreeMap::new();
    let mut now = 1_000;
    run_cycle(&s, &MikrotikConnector, &mut sessions, &p, now, true).await;
    let first = written(&p);
    assert_eq!(first.len(), N);

    // Two clients exchange their addresses, 3000 times; the connection breaks five times.
    let (m2, mut pool2) = (m.clone(), pool.clone());
    let storm = tokio::spawn(async move {
        let mut x = 7usize;
        for n in 0..EVENTS {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345) & 0x7fff_ffff;
            let (a, b) = ((x >> 8) % N, (x >> 17) % N);
            pool2.swap(a, b);
            let t = table(&pool2);
            let (ra, rb) = (t[a].clone(), t[b].clone());
            m2.st.lock().unwrap().tables.insert(PPP.into(), t);
            m2.push(PPP, &ra);
            m2.push(PPP, &rb);
            if n % 600 == 599 {
                m2.cut();
            }
            if n % 10 == 0 {
                sleep(5 * MS).await;
            }
        }
        pool2
    });
    let mut cycles = 0;
    // Only an event can end the wait early: the timer here is 60 s.
    while timeout(1500 * MS, wait_next(&wake, 60 * SEC, 200 * MS, 50 * MS))
        .await
        .is_ok()
    {
        now += 1;
        cycles += 1;
        let rep = run_cycle(&s, &MikrotikConnector, &mut sessions, &p, now, true).await;
        assert_eq!(rep.error, None);
    }
    pool = storm.await.unwrap();

    let last = written(&p);
    let ips: BTreeSet<_> = last.values().map(|v| &v.1).collect();
    assert_eq!(
        (last.len(), ips.len()),
        (N, N),
        "no lost client, no double IP"
    );
    for (c, &i) in pool.iter().enumerate() {
        let name = format!("client{c:03}");
        assert_eq!(last[&name].1, ip(i), "{name} has its last address");
        assert_eq!(last[&name].0, first[&name].0, "{name} keeps its circuit ID");
    }
    assert!(
        (1..=60).contains(&cycles),
        "{cycles} cycles for {EVENTS} changes"
    );
}

/// Run with `cargo test --release -- --ignored --nocapture listen_load`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, not a check"]
async fn listen_load() {
    let m = Mock::start().await;
    let wake = m.watched().await;
    let mut lat = Vec::new();
    for i in 0..500 {
        let t = Instant::now();
        m.push(
            PPP,
            &ppp("*1", "ana", &format!("10.0.{}.{}", i / 250, i % 250)),
        );
        assert!(woke(&wake).await);
        lat.push(t.elapsed());
    }
    lat.sort();
    println!("signal latency: p50 {:?}, p99 {:?}", lat[250], lat[495]);
    let t = Instant::now();
    for i in 0..100_000 {
        let id = format!("*{:X}", i % 5000);
        m.push(
            PPP,
            &ppp(&id, "c", &format!("10.{}.{}.1", i % 250, i / 250)),
        );
    }
    m.push(PPP, &ppp("*FFFFF", "last", "10.255.255.1"));
    while timeout(500 * MS, wake.notified()).await.is_ok() {}
    println!(
        "100000 events from 5000 clients: {:?} (with the 500 ms quiet time)",
        t.elapsed()
    );
}
