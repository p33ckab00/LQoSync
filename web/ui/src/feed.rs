//! The live stream from the server. It opens again after each loss.
use leptos::prelude::*;
use live::Snap;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{EventSource, MessageEvent};

/// The server sends a ping each 15 s.
const LOST_MS: f64 = 45_000.0;
/// A short break of the stream is not news.
const BREAK_MS: f64 = 8_000.0;

#[derive(Clone, Copy)]
pub struct Feed {
    pub snap: RwSignal<Option<Arc<Snap>>>,
    pub linked: RwSignal<bool>,
    /// The time on the box, in seconds.
    pub now: RwSignal<u64>,
}

type Handler = Closure<dyn FnMut(MessageEvent)>;

struct Link {
    source: RefCell<Option<(EventSource, Handler, Handler)>>,
    heard: Cell<f64>,
    tried: Cell<f64>,
    /// The last time that the stream was open.
    open: Cell<f64>,
    /// Box time minus browser time, in ms.
    skew: Cell<f64>,
}

fn open(link: &Rc<Link>, f: Feed) {
    link.tried.set(js_sys::Date::now());
    if let Some((s, ..)) = link.source.take() {
        s.close();
    }
    let Ok(s) = EventSource::new("/live") else {
        return;
    };
    let l = link.clone();
    let state = Handler::new(move |e: MessageEvent| {
        let Some(snap) = e
            .data()
            .as_string()
            .and_then(|t| serde_json::from_str::<Snap>(&t).ok())
        else {
            return;
        };
        let ms = js_sys::Date::now();
        // The first message after a connect can be old. Its time is a lower limit of the box time.
        let skew = snap.now as f64 * 1000.0 - ms;
        if l.skew.get().is_nan() || skew > l.skew.get() {
            l.skew.set(skew);
        }
        l.heard.set(ms);
        f.linked.set(true);
        f.snap.set(Some(Arc::new(snap)));
    });
    let l = link.clone();
    let ping = Handler::new(move |e: MessageEvent| {
        let ms = js_sys::Date::now();
        l.heard.set(ms);
        if let Some(t) = e.data().as_string().and_then(|t| t.parse::<f64>().ok()) {
            l.skew.set(t * 1000.0 - ms);
        }
        f.linked.set(true);
    });
    s.set_onmessage(Some(state.as_ref().unchecked_ref()));
    let _ = s.add_event_listener_with_callback("ping", ping.as_ref().unchecked_ref());
    link.source.replace(Some((s, state, ping)));
}

pub fn start() -> Feed {
    let f = Feed {
        snap: RwSignal::new(None),
        linked: RwSignal::new(false),
        now: RwSignal::new(0),
    };
    let link = Rc::new(Link {
        source: RefCell::new(None),
        heard: Cell::new(0.0),
        tried: Cell::new(0.0),
        open: Cell::new(0.0),
        skew: Cell::new(f64::NAN),
    });
    open(&link, f);
    let tick = move || {
        let ms = js_sys::Date::now();
        let skew = link.skew.get();
        let now = ((ms + if skew.is_nan() { 0.0 } else { skew }) / 1000.0) as u64;
        if f.now.get_untracked() != now {
            f.now.set(now);
        }
        // A closed source does not try again by itself, and a phone that slept keeps a dead one.
        let state = link
            .source
            .borrow()
            .as_ref()
            .map_or(EventSource::CLOSED, |s| s.0.ready_state());
        if state == EventSource::OPEN {
            link.open.set(ms);
        }
        let closed = state == EventSource::CLOSED;
        let lost = ms - link.heard.get() > LOST_MS;
        if (lost || ms - link.open.get() > BREAK_MS) && f.linked.get_untracked() {
            f.linked.set(false);
        }
        if (closed && ms - link.tried.get() > 5_000.0) || (lost && ms - link.tried.get() > LOST_MS)
        {
            open(&link, f);
        }
    };
    let _ = set_interval_with_handle(tick, Duration::from_millis(250));
    f
}
