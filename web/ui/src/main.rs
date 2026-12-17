//! The Live page. It shows the state and changes nothing.
mod feed;

use leptos::prelude::*;
use live::chart::{Chart, chart, readout};
use live::journal::{Client, Line, parse};
use live::text::{clock, count, headline, hm, steps};
use live::{Bridge, Icon, Kind, LATE_LIMIT, PROOF_LIMIT, Row, Snap, Writer};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

const OK: &str = "M3 8.5l3.4 3.4L13 4.6";
const BAD: &str = "M8 2v7.5M8 13.2v.3";
const RUN: &str = "M8 2.5A5.5 5.5 0 1 1 2.5 8";
const DOT: &str = "M8 8h.01";
/// The rows that show first. A phone gets a page that ends.
const ROWS: usize = 25;

fn icon(i: Icon) -> &'static str {
    match i {
        Icon::Ok => OK,
        Icon::Bad => BAD,
        Icon::In => "M8 2.5v11M2.5 8h11",
        Icon::Out => "M2.5 8h11",
        Icon::Move => "M2 5h11M10 2l3 3-3 3M14 11H3M6 8l-3 3 3 3",
        Icon::Power => "M8 2v5.5M4.4 4.2a5.4 5.4 0 1 0 7.2 0",
        Icon::Quiet => "M2 8h3l1.5-3 2 6L10 8h4",
        Icon::Note => "M8 7v6M8 3.4v.3",
    }
}

#[component]
fn Ico(#[prop(into)] d: Signal<&'static str>) -> impl IntoView {
    view! { <svg class="ico" viewBox="0 0 16 16" aria-hidden="true"><path d=d/></svg> }
}

#[derive(Clone, Copy, PartialEq)]
enum Show {
    All,
    Only(Kind),
    Bad,
}

/// What the viewer looks at. Nothing here leaves the browser.
#[derive(Clone, Copy)]
struct Look {
    range: RwSignal<u64>,
    /// A chosen moment: its time, from, to.
    moment: RwSignal<Option<(u64, u64, u64)>>,
    show: RwSignal<Show>,
    open: RwSignal<Option<String>>,
    /// Rows above this one are new and wait behind one button.
    hold: RwSignal<Option<String>>,
}

impl Look {
    fn live(self) {
        self.moment.set(None);
        self.open.set(None);
        self.hold.set(None);
    }
}

#[component]
fn App() -> impl IntoView {
    let f = feed::start();
    let ready = Memo::new(move |_| f.snap.with(Option::is_some));
    let late = RwSignal::new(false);
    set_timeout(move || late.set(true), Duration::from_secs(6));
    view! {
        {move || if ready.get() {
            view! { <Page f/> }.into_any()
        } else {
            view! {
                <div class="lv"><p class="load" role="status">
                    {move || if late.get() {
                        "No connection to the box. This page tries again by itself. If your login ended, reload the page."
                    } else { "Connecting to lqosync" }}
                </p></div>
            }.into_any()
        }}
    }
}

/// The added and removed clients of one history row.
#[component]
fn Who(who: Vec<Client>) -> impl IntoView {
    let rows = who
        .into_iter()
        .map(|c| {
            let (class, what) = if c.added {
                ("in", "Added")
            } else {
                ("out", "Removed")
            };
            view! {
                <tr class=class>
                    <td>{what}</td><td>{c.name}</td><td>{c.ip}</td><td class="mac">{c.mac}</td><td>{c.wan}</td>
                </tr>
            }
        })
        .collect::<Vec<_>>();
    view! {
        <div class="who">
            <table>
                <thead><tr>
                    <th scope="col">Change</th><th scope="col">Name</th><th scope="col">IP</th>
                    <th scope="col">MAC</th><th scope="col">WAN</th>
                </tr></thead>
                <tbody>{rows}</tbody>
            </table>
        </div>
    }
}

#[component]
fn Page(f: feed::Feed) -> impl IntoView {
    let snap = Memo::new(move |_| f.snap.get().unwrap_or_default());
    let now = f.now;
    let look = Look {
        range: RwSignal::new(86_400),
        moment: RwSignal::new(None),
        show: RwSignal::new(Show::All),
        open: RwSignal::new(None),
        hold: RwSignal::new(None),
    };
    let head = Memo::new(move |_| snap.with(|s| headline(s, now.get(), f.linked.get())));
    Effect::new(move |_| {
        let h = head.get();
        let mark = if h.bad { "! " } else { "" };
        document().set_title(&format!("{mark}{} | lqosync", h.title));
    });
    let root = move || {
        if head.with(|h| h.bad) {
            "lv alarm"
        } else {
            "lv"
        }
    };
    view! {
        <div class=root>
            <header class="wrap top">
                <span class="brand">"lqosync"</span>
                <span style="color:var(--dim)">"View only"</span>
                <time style="margin-left:auto">{move || clock(now.get(), snap.with(|s| s.tz))}</time>
            </header>
            <main>
                <section class="wrap say" aria-label="State now">
                    <div role="status">
                        <h1>{move || head.with(|h| h.title.clone())}</h1>
                        <p>{move || head.with(|h| h.text.clone())}</p>
                    </div>
                    <Countdown snap now linked=f.linked/>
                </section>
                <Loop snap now linked=f.linked/>
                <DayChart snap now look/>
                <div class="wrap body">
                    <Activity snap look/>
                    <Now snap now linked=f.linked/>
                </div>
            </main>
            <footer class="wrap foot">
                "This page only shows. It has counts, and no names or addresses of subscribers."
            </footer>
        </div>
    }
}

#[component]
fn Countdown(snap: Memo<Arc<Snap>>, now: RwSignal<u64>, linked: RwSignal<bool>) -> impl IntoView {
    // (seconds left, length of the wait)
    let left = move || {
        snap.with(|s| {
            let late = |n| now.get() > n + LATE_LIMIT;
            let s = s
                .status
                .as_ref()
                .filter(|s| linked.get() && !late(s.next_cycle))?;
            Some((
                s.next_cycle.saturating_sub(now.get()),
                s.next_cycle.saturating_sub(s.last_cycle).max(1),
            ))
        })
    };
    let big = move || match left() {
        None => "–:–".to_string(),
        Some((0, _)) => "Now".into(),
        Some((l, _)) => format!("{}:{:02}", l / 60, l % 60),
    };
    let small = move || match left() {
        None => "no check now",
        Some((0, _)) => "checking the routers",
        _ => "to the next check",
    };
    let bar = move || match left() {
        None => "width:0".to_string(),
        Some((0, _)) => "width:100%".into(),
        Some((l, w)) => format!("width:{:.1}%", (l as f64 / w as f64 * 100.0).min(100.0)),
    };
    view! {
        <div class="cd"><b>{big}</b><span>{small}</span>
            <div class="drain" aria-hidden="true"><i style=bar></i></div>
        </div>
    }
}

/// The five steps. A check sends its results at its end, so the steps show them one after the other.
#[component]
fn Loop(snap: Memo<Arc<Snap>>, now: RwSignal<u64>, linked: RwSignal<bool>) -> impl IntoView {
    let shown = RwSignal::new(5usize);
    Effect::new(move |before: Option<u64>| {
        let cycle = snap.with(|s| s.status.as_ref().map_or(0, |s| s.last_cycle));
        if before.is_some_and(|b| b != 0 && b != cycle) {
            shown.set(0);
            for i in 1..=5u32 {
                set_timeout(
                    move || shown.set(i as usize),
                    Duration::from_millis(260) * i,
                );
            }
        }
        cycle
    });
    let list = move || {
        snap.with(|s| {
            let Some(st) = &s.status else { return vec![] };
            let due = st.next_cycle..=st.next_cycle + LATE_LIMIT;
            let checking = linked.get() && due.contains(&now.get());
            let at = if checking { 0 } else { shown.get() };
            steps(st, now.get())
                .into_iter()
                .enumerate()
                .map(|(i, s)| {
                    let (class, d, text) = if i > at {
                        ("wait", DOT, "Next".to_string())
                    } else if i == at {
                        ("run", RUN, "Working".into())
                    } else if s.bad {
                        ("bad", BAD, s.text)
                    } else {
                        ("", if s.open { RUN } else { OK }, s.text)
                    };
                    view! { <li class=class><b><Ico d/>{s.name}</b><span>{text}</span></li> }
                })
                .collect::<Vec<_>>()
        })
    };
    view! { <ol class="loop" aria-label="The last check, step by step">{list}</ol> }
}

#[component]
fn DayChart(snap: Memo<Arc<Snap>>, now: RwSignal<u64>, look: Look) -> impl IntoView {
    // The live chart moves each 5 s. One pixel is more than that, except in the shortest range.
    let tick = Memo::new(move |_| now.get() / 5 * 5);
    let view_of = Memo::new(move |_| match look.moment.get() {
        Some((_, a, b)) => (a, b, false),
        None => {
            let b = tick.get();
            (live::chart::from(b, look.range.get()), b, true)
        }
    });
    let c: Memo<Chart> = Memo::new(move |_| {
        let (a, b, l) = view_of.get();
        snap.with(|s| chart(s, a, b, l))
    });
    let hover = RwSignal::new(None::<f64>);
    let title = move || {
        let (a, b, l) = view_of.get();
        let tz = snap.with(|s| s.tz);
        match look.range.get() {
            _ if !l => format!("{} to {}", hm(a, tz), hm(b, tz)),
            3600 => "Last hour".into(),
            21_600 => "Last 6 hours".into(),
            _ => "Last 24 hours".into(),
        }
    };
    let words = move || {
        let (a, b, l) = view_of.get();
        snap.with(|s| {
            if let Some(x) = hover.get() {
                return readout(s, a + (x * (b - a) as f64) as u64);
            }
            if !l {
                return "Zoomed in. Choose a time range to go back.".into();
            }
            if look.range.get() == 86_400 {
                let n = s.day.checks;
                return format!(
                    "{} in 24 hours. {} of them had nothing to change.",
                    count(n, "check"),
                    s.day.quiet
                );
            }
            "Point at the chart to read one moment.".into()
        })
    };
    let point = move |e: web_sys::MouseEvent| {
        use wasm_bindgen::JsCast;
        let Some(el) = e
            .current_target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        else {
            return;
        };
        let r = el.get_bounding_client_rect();
        let x = (f64::from(e.client_x()) - r.left()) / r.width().max(1.0);
        hover.set(Some(x.clamp(0.0, 1.0)));
    };
    let ranges = [("1 h", 3600), ("6 h", 21_600), ("24 h", 86_400)].map(|(k, r)| {
        let on = move || look.moment.get().is_none() && look.range.get() == r;
        let go = move |_| {
            look.range.set(r);
            look.live();
        };
        view! { <button type="button" on:click=go aria-pressed=move || on().to_string()>{k}</button> }
    });
    let band = |l: f64, w: f64| format!("left:{l:.3}%;width:{w:.3}%");
    let moments = move || {
        snap.with(|s| {
            let tz = s.tz;
            let from = s.day.moments.len().saturating_sub(8);
            s.day.moments[from..]
                .iter()
                .rev()
                .cloned()
                .map(|m| {
                    let me = (m.t, m.from, m.to);
                    let on = move || {
                        look.moment
                            .get()
                            .is_some_and(|x| x.0 == me.0 && x.1 == me.1)
                    };
                    let go = move |_| {
                        if on() {
                            look.live();
                        } else {
                            look.live();
                            look.show.set(Show::All);
                            look.moment.set(Some(me));
                        }
                    };
                    view! {
                        <button type="button" on:click=go aria-pressed=move || on().to_string()>
                            <b>{hm(m.t, tz)}</b>" "{m.label}
                        </button>
                    }
                })
                .collect::<Vec<_>>()
        })
    };
    let wan = move |i: usize| {
        snap.with(|s| {
            s.status
                .as_ref()
                .and_then(|s| s.wans.get(i).map(|w| w.name.clone()))
        })
        .unwrap_or_default()
    };
    let devices = move || snap.with(|s| s.status.as_ref().map_or(0, |s| s.devices));
    view! {
        <section class="wrap" aria-label="Chart">
            <div class="chead">
                <h2>{title}</h2>
                <p class="read">{words}</p>
                <div class="seg" role="group" aria-label="Time shown">{ranges}</div>
            </div>
            <div class="chart">
                <div class="lab" aria-hidden="true">
                    <div style="top:10px">"Devices"<small>{devices}" now"</small></div>
                    <div style="top:146px">"Files written"<small>
                        <span style="color:var(--ok)">"joined"</span>" and "
                        <span style="color:var(--bad)">"left"</span></small></div>
                    <div style="top:206px">"WAN lists"<small>
                        <span style="color:var(--w1)">{move || wan(0)}</span>" "
                        <span style="color:var(--w2)">{move || wan(1)}</span></small></div>
                    <div style="top:258px">"Bridge"<small>"stripes: waiting"</small></div>
                </div>
                <div class="plot" role="img" on:mousemove=point on:mouseleave=move |_| hover.set(None)
                    aria-label="Devices online, files written, WAN list changes and bridge state over time. The list of activity tells the same in words.">
                    <svg viewBox="0 0 1000 300" preserveAspectRatio="none" aria-hidden="true">
                        <path d=move || c.with(|c| c.grid.clone()) stroke="var(--grid)" stroke-width="1"/>
                        <path d=move || c.with(|c| c.devices.clone()) stroke="var(--ink)" stroke-width="2.5" stroke-linejoin="round"/>
                        <path d=move || c.with(|c| c.joined.clone()) stroke="var(--ok)" stroke-width="3"/>
                        <path d=move || c.with(|c| c.left.clone()) stroke="var(--bad)" stroke-width="3"/>
                        <path d=move || c.with(|c| c.wan1.clone()) stroke="var(--w1)" stroke-width="3"/>
                        <path d=move || c.with(|c| c.wan2.clone()) stroke="var(--w2)" stroke-width="3"/>
                        <path d=move || c.with(|c| c.other.clone()) stroke="var(--dim)" stroke-width="2"/>
                    </svg>
                    {move || c.with(|c| c.confirmed.iter().map(|b| view! { <span class="yes" style=band(b.0, b.1)></span> }).collect::<Vec<_>>())}
                    {move || c.with(|c| c.waits.iter().map(|b| view! { <span class="not" style=band(b.0, b.1)></span> }).collect::<Vec<_>>())}
                    {move || c.with(|c| c.off.iter().map(|b| view! { <span class="gap" style=band(b.0, b.1)>{b.2.clone()}</span> }).collect::<Vec<_>>())}
                    {move || hover.get().map(|x| view! { <span class="hair" style=format!("left:{:.2}%", x * 100.0)></span> })}
                </div>
            </div>
            <div class="axis" aria-hidden="true">
                {move || c.with(|c| c.axis.iter().map(|(l, t)| view! { <span style=format!("left:{l:.2}%")>{t.clone()}</span> }).collect::<Vec<_>>())}
            </div>
            <p class="key">"The bottom band is the bridge. Striped means it did not confirm the files."</p>
            <div class="moms" role="group" aria-label="Moments to look at">{moments}</div>
        </section>
    }
}

#[component]
fn Activity(snap: Memo<Arc<Snap>>, look: Look) -> impl IntoView {
    let held = Memo::new(move |_| {
        let id = look.hold.get()?;
        snap.with(|s| s.day.rows.iter().position(|r| r.id == id))
    });
    let all = Memo::new(move |_| {
        let show = look.show.get();
        let at = look.moment.get();
        let skip = held.get().unwrap_or(0);
        snap.with(|s| {
            s.day
                .rows
                .iter()
                .skip(skip)
                .filter(|r| match show {
                    Show::All => true,
                    Show::Only(k) => r.kind == k,
                    Show::Bad => r.bad,
                })
                .filter(|r| at.is_none_or(|(_, a, b)| r.end >= a && r.t <= b))
                .cloned()
                .collect::<Vec<Row>>()
        })
    });
    let limit = RwSignal::new(ROWS);
    let rows = move || all.with(|a| a[..a.len().min(limit.get())].to_vec());
    let older = move || {
        let n = all.with(Vec::len).saturating_sub(limit.get());
        (n > 0).then(|| {
            let go = move |_| limit.update(|l| *l += 100);
            view! { <button type="button" class="older" on:click=go>{format!("Show {}", count(n as u32, "older row"))}</button> }
        })
    };
    // Mark the rows that came in with the last message.
    let fresh = RwSignal::new(HashSet::<String>::new());
    Effect::new(move |before: Option<HashSet<String>>| {
        let ids: HashSet<String> = snap.with(|s| s.day.rows.iter().map(|r| r.id.clone()).collect());
        if let Some(b) = before {
            let new: HashSet<String> = ids.difference(&b).cloned().collect();
            if !new.is_empty() {
                fresh.set(new);
                set_timeout(
                    move || fresh.set(HashSet::new()),
                    Duration::from_millis(900),
                );
            }
        }
        ids
    });
    let filters = [
        ("Everything", Show::All),
        ("Devices", Show::Only(Kind::Device)),
        ("WAN", Show::Only(Kind::Wan)),
        ("Bridge", Show::Only(Kind::Bridge)),
        ("Problems", Show::Bad),
    ]
    .map(|(k, v)| {
        let on = move || (look.show.get() == v).to_string();
        view! { <button type="button" on:click=move |_| look.show.set(v) aria-pressed=on>{k}</button> }
    });
    let back = move || {
        let n = held.get().unwrap_or(0);
        (n > 0 || look.moment.get().is_some()).then(|| {
            let text = if n > 0 {
                format!("{n} new, back to live")
            } else {
                "Back to live".into()
            };
            view! { <button type="button" class="back" on:click=move |_| look.live()>{text}</button> }
        })
    };
    let top = move || snap.with(|s| s.day.rows.first().map(|r| r.id.clone()));
    let row = move |r: Row| {
        let tz = snap.with_untracked(|s| s.tz);
        let id = r.id.clone();
        let has = !r.raw.is_empty();
        let is_open = Memo::new({
            let id = id.clone();
            move |_| has && look.open.with(|o| o.as_ref() == Some(&id))
        });
        let go = {
            let id = id.clone();
            move |_| {
                if !has {
                    return;
                }
                if is_open.get_untracked() {
                    look.open.set(None);
                    // Nothing new came in: the list is live again.
                    if held.get_untracked().unwrap_or(0) == 0 {
                        look.hold.set(None);
                    }
                } else {
                    look.open.set(Some(id.clone()));
                    if look.hold.get_untracked().is_none() {
                        look.hold.set(untrack(top));
                    }
                }
            }
        };
        let class = move || {
            let new = fresh.with(|f| f.contains(&id));
            format!(
                "row{}{}{}{}",
                if r.kind == Kind::Quiet { " quiet" } else { "" },
                if r.bad { " bad" } else { "" },
                if matches!(r.icon, Icon::Ok | Icon::In) {
                    " ok"
                } else {
                    ""
                },
                if new { " fresh" } else { "" }
            )
        };
        // Added and removed clients go in a table, the other lines stay text.
        let (who, raw): (Vec<_>, Vec<_>) = r.raw.iter().partition(|l| l.starts_with("client "));
        let who: Vec<Client> = who
            .iter()
            .filter_map(|l| match parse(l) {
                Some(Line::Client(c)) => Some(c),
                _ => None,
            })
            .collect();
        let raw: Vec<String> = raw.into_iter().cloned().collect();
        let quiet = (r.kind == Kind::Quiet).then(|| {
            view! { <div class="ticks" style=format!("width:{}px", r.n * 5)></div> }
        });
        let text = (!r.text.is_empty()).then(|| view! { <span>{r.text.clone()}</span> });
        view! {
            <li>
                <button type="button" class=class on:click=go disabled=!has
                    aria-expanded=move || has.then(|| is_open.get().to_string())>
                    <time>{hm(r.end, tz)}</time>
                    <Ico d=icon(r.icon)/>
                    <div><b>{r.title.clone()}</b>{text}{quiet}</div>
                </button>
                {move || is_open.get().then(|| view! {
                    <div class="raw">
                        {(!who.is_empty()).then(|| view! { <Who who=who.clone()/> })}
                        {raw.iter().map(|l| view! { <p>{l.clone()}</p> }).collect::<Vec<_>>()}
                    </div>
                })}
            </li>
        }
    };
    // The key has all that can change in a row, so a new text makes a new row.
    let key = |r: &Row| (r.id.clone(), r.title.clone(), r.text.clone(), r.raw.len());
    view! {
        <section aria-label="Activity">
            <div class="shead">
                <h2>"Activity"</h2>
                <div class="seg" role="group" aria-label="Show">{filters}</div>
            </div>
            {back}
            <ol><For each=rows key=key children=row/></ol>
            {older}
            {move || all.with(Vec::is_empty).then(|| view! {
                <p style="padding:24px 0;font-size:17px;color:var(--dim)">"Nothing of this kind in this time."</p>
            })}
        </section>
    }
}

#[component]
fn Now(snap: Memo<Arc<Snap>>, now: RwSignal<u64>, linked: RwSignal<bool>) -> impl IntoView {
    let item = |k: String, ok: bool, state: &str, text: String, more: Option<AnyView>| {
        let (class, d) = if ok { ("st", OK) } else { ("st no", BAD) };
        view! {
            <div class="it">
                <dt>{k}<span class=class><Ico d/>{state.to_string()}</span></dt>
                <dd>{text}</dd>{more}
            </div>
        }
        .into_any()
    };
    // Only the bridge item depends on the clock: a wait becomes a problem after a time.
    let late = Memo::new(move |_| {
        snap.with(|s| match s.status.as_ref().map(|s| s.bridge) {
            Some(Bridge::Waiting(t)) => now.get() > t + PROOF_LIMIT,
            _ => false,
        })
    });
    let list = move || {
        snap.with(|s| {
            let Some(st) = &s.status else { return vec![] };
            let at = |t| hm(t, s.tz);
            let mut v = Vec::new();
            for r in &st.routers {
                let text = if r.core {
                    "Only its WAN lists are read and kept in step.".into()
                } else {
                    format!("{} PPP, {} DHCP, {} hotspot", r.ppp, r.dhcp, r.hotspot)
                };
                let state = if r.online { "Answers" } else { "Silent" };
                v.push(item(r.name.clone(), r.online, state, text, None));
            }
            if !st.wans.is_empty() {
                let names: Vec<String> = st.wans.iter().map(|w| w.name.clone()).collect();
                let down: Vec<String> = st
                    .wans
                    .iter()
                    .filter(|w| !w.up)
                    .map(|w| w.name.clone())
                    .collect();
                let unknown = st.wans.iter().any(|w| w.unknown);
                let state = if !down.is_empty() {
                    format!("{} down", live::text::and(&down))
                } else if unknown {
                    "Not known".into()
                } else {
                    "Up".into()
                };
                let mut text = st
                    .wans
                    .iter()
                    .map(|w| format!("{} on {}", count(w.clients, "client"), w.name))
                    .collect::<Vec<_>>()
                    .join(", ");
                if st.writer == Writer::Held {
                    text += ". Some removals wait one check";
                }
                let bars = st
                    .wans
                    .iter()
                    .enumerate()
                    .map(|(i, w)| {
                        let c = if i % 2 == 0 { "--w1" } else { "--w2" };
                        let small = w.actual < 18.0;
                        let pad = if small { ";padding:0" } else { "" };
                        let side = if i > 0 { ";text-align:right" } else { "" };
                        let t = if small { String::new() } else { format!("{} {:.0}%", w.name, w.actual) };
                        view! { <i style=format!("background:var({c});width:{:.1}%{side}{pad}", w.actual)>{t}</i> }
                    })
                    .collect::<Vec<_>>();
                let mark = format!("left:{:.1}%", st.wans[0].target);
                let two = st.wans.len() == 2;
                let more = view! {
                    <dd>
                        <div class="bal" aria-hidden="true">{bars}{two.then(|| view! { <u style=mark></u> })}</div>
                        "Share of plan speed. The line is the target."
                    </dd>
                };
                v.push(item(
                    live::text::and(&names),
                    down.is_empty() && !unknown,
                    &state,
                    text,
                    Some(more.into_any()),
                ));
            }
            let wrote = s
                .day
                .last_write
                .map_or("No write in 24 hours.".into(), |t| {
                    format!("The last files are from {}.", at(t))
                });
            let (ok, state, text) = match st.bridge {
                Bridge::Confirmed => (true, "Confirmed", wrote),
                Bridge::Failed => (false, "No answer", wrote),
                Bridge::Waiting(t) if late.get() => {
                    (false, "Not confirmed", format!("It waits since {}.", at(t)))
                }
                Bridge::Waiting(_) => (true, "Checking", wrote),
            };
            v.push(item("LibreQoS bridge".into(), ok, state, text, None));
            if let Some(t) = s.day.telegram_fail {
                let text = format!("The last failed message was at {}.", at(t));
                v.push(item("Telegram".into(), true, "On", text, None));
            }
            v
        })
    };
    let class = move || if linked.get() { "now" } else { "now gone" };
    view! {
        <section class=class aria-label="Right now">
            <h2 style="height:44px;line-height:44px;border-bottom:2px solid var(--ink);box-sizing:content-box">"Right now"</h2>
            <dl>{list}</dl>
        </section>
    }
}

fn main() {
    mount_to_body(App);
}
