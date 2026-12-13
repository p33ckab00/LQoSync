//! Router events: a `listen` session for each router wakes the service loop when a client gets
//! an address. An event is only a signal. The cycle still reads the full tables, so a lost or a
//! repeated event cannot put wrong data in the files.

use crate::journal::with_priority;
use crate::mikrotik::{MikrotikConnector, to_row};
use crate::routeros::{
    CONNECT_TIMEOUT, Connector, PRINT_TIMEOUT, ReadError, RosRow, RouterSession,
};
use crate::settings::{Router, Sources};
use mikrotik_rs::Event;
use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::task::JoinSet;
use tokio::time::{Instant, MissedTickBehavior, interval, sleep, sleep_until, timeout};

/// The wait after the first event, so that clients that connect together use one cycle.
pub const SETTLE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// Time between two checks of an idle session.
    pub ping: Duration,
    /// Limit for the answer to a check.
    pub reply: Duration,
    /// The first and the longest wait before a new session.
    pub retry_min: Duration,
    pub retry_max: Duration,
    /// The wait after a refused login or a refused `listen`: a fast retry gives the same answer.
    pub refused: Duration,
}

pub const TIMING: Timing = Timing {
    ping: Duration::from_secs(30),
    reply: Duration::from_secs(10),
    retry_min: Duration::from_secs(5),
    retry_max: Duration::from_secs(60),
    refused: Duration::from_secs(600),
};

/// Wait for the next cycle: `wait`, or less when a router event comes. Two cycles are never
/// nearer than `gap`: the proof and the WAN balance count cycles.
pub async fn wait_next(wake: &Notify, wait: Duration, gap: Duration, settle: Duration) {
    let earliest = Instant::now() + gap;
    let event = async {
        wake.notified().await;
        sleep(settle).await;
        sleep_until(earliest).await;
    };
    let _ = timeout(wait, event).await;
    // The next cycle reads the full tables, so it answers all the events until now.
    let _ = timeout(Duration::ZERO, wake.notified()).await;
}

/// The tables to watch, with the fields that the cycle reads.
fn tables(src: Sources) -> impl Iterator<Item = (&'static str, &'static str)> {
    [
        (
            src.pppoe,
            "/ppp/active",
            ".id,name,address,caller-id,comment",
        ),
        (
            src.dhcp,
            "/ip/dhcp-server/lease",
            ".id,server,address,active-address,mac-address,host-name,comment,status",
        ),
        (
            src.hotspot,
            "/ip/hotspot/active",
            ".id,user,address,mac-address",
        ),
    ]
    .into_iter()
    .filter_map(|(on, path, fields)| on.then_some((path, fields)))
}

/// True when the row shows a client that is connected. A removed row or a lease that is not
/// bound is a disconnect: the grace time handles it, so it needs no early cycle.
fn connected(r: &RosRow) -> bool {
    let f = |k: &str| r.get(k).map_or("", String::as_str);
    let has_ip = !f("address").is_empty() || !f("active-address").is_empty();
    has_ip && f(".dead").is_empty() && matches!(f("status"), "" | "bound")
}

/// Watch one router for ever. Each new client address gives one signal on `wake`.
pub async fn watch(r: Router, wake: Arc<Notify>, t: Timing) {
    let mut delay = t.retry_min;
    let mut last = None;
    loop {
        let start = Instant::now();
        let Err(e) = session(&r, &wake, &t).await;
        if start.elapsed() > t.retry_max {
            (delay, last) = (t.retry_min, None);
        }
        // One line for each new reason, not for each attempt.
        if last.as_ref() != Some(&e) {
            let line = format!(
                "warning: events of {} stopped ({e}); the timer still reads the router",
                r.name
            );
            println!("{}", with_priority(&line));
        }
        sleep(match e {
            ReadError::Login(_) | ReadError::Trap(_) => t.refused,
            _ => delay,
        })
        .await;
        delay = (delay * 2).min(t.retry_max);
        last = Some(e);
    }
}

/// One `listen` session. It returns only when the session ends.
async fn session(r: &Router, wake: &Arc<Notify>, t: &Timing) -> Result<Infallible, ReadError> {
    let late = |what: &str| ReadError::Timeout(format!("{what} took too long"));
    let mut s = timeout(
        CONNECT_TIMEOUT + PRINT_TIMEOUT,
        MikrotikConnector.connect(r),
    )
    .await
    .map_err(|_| late("connect and login"))??;
    // A dropped set stops the tasks; a dropped receiver stops the `listen` on the router.
    let mut set = JoinSet::new();
    for (path, fields) in tables(r.sources()) {
        let rx = s.listen(path, fields).await?;
        let wake = wake.clone();
        set.spawn(async move { (path, follow(rx, &wake).await) });
    }
    let mut ping = interval(t.ping);
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut ready = false;
    loop {
        tokio::select! {
            Some(end) = set.join_next() => match end {
                Ok((path, ReadError::Trap(m))) if !set.is_empty() => println!(
                    "{}",
                    with_priority(&format!("warning: events of {} {path} refused: {m}", r.name))
                ),
                Ok((_, e)) => return Err(e),
                Err(e) => return Err(ReadError::Protocol(e.to_string())),
            },
            // The router can lose its power without a TCP close: only a missing answer shows it.
            _ = ping.tick() => {
                timeout(t.reply, s.print("/system/identity", "name"))
                    .await
                    .map_err(|_| late("the session check"))??;
                if !ready {
                    ready = true;
                    println!("{}", with_priority(&format!("events of {}: on", r.name)));
                    // Each `listen` is active now. A change before this moment gave no event.
                    wake.notify_one();
                }
            }
        }
    }
}

/// Read the events of one table until the `listen` ends. A row that shows no change (a lease
/// renewal) gives no signal.
async fn follow(mut rx: UnboundedReceiver<Event>, wake: &Notify) -> ReadError {
    let mut seen: HashMap<String, RosRow> = HashMap::new();
    while let Some(event) = rx.recv().await {
        match event {
            Event::Reply { response, .. } => {
                let row = to_row(response);
                let id = row.get(".id").cloned().unwrap_or_default();
                if !connected(&row) {
                    seen.remove(&id);
                } else if seen.get(&id) != Some(&row) {
                    seen.insert(id, row);
                    wake.notify_one();
                }
            }
            Event::Trap { response, .. } => return ReadError::Trap(response.message),
            Event::Fatal { reason } => return ReadError::Protocol(format!("{reason:?}")),
            Event::Done { .. } | Event::Empty { .. } => break,
        }
    }
    ReadError::Protocol("the router closed the session".into())
}

#[cfg(test)]
mod tests;
