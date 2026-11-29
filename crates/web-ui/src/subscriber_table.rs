//! The subscriber table side panel (UX Phase 4A): opens from a Service card or the canvas search.
use crate::subscriber_table_model::{
    TableQuery, card_lines, cells, empty_text, step_line, wan_line,
};
use crate::topology_canvas::icon;
use crate::topology_canvas_model::tier_name;
use crate::topology_model::Change;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_contract::Principal;
use web_contract::topology::{Page, PageQuery, SubscriberRow, TopologySummary};

/// The browser local time of a Unix time: "10:42", or "Nov 27 10:42" when it is older than a day.
pub(crate) fn clock(at: u64) -> String {
    let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(at as f64 * 1000.0));
    let time = format!("{:02}:{:02}", d.get_hours(), d.get_minutes());
    if crate::topology::now().saturating_sub(at) < 86_400 {
        return time;
    }
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{} {} {time}",
        MONTHS[d.get_month() as usize % 12],
        d.get_date()
    )
}

/// The panel title: the service, the search text, or the fallback node.
fn title(q: &TableQuery) -> String {
    match (&q.kind, &q.state) {
        (Some(k), _) => format!(
            "Subscribers · {}",
            tier_name(&format!("tier:{k}")).unwrap_or(k.as_str())
        ),
        (None, Some(s)) if s == "fallback" => "Subscribers · fallback node".into(),
        _ if !q.q.is_empty() => format!("Subscribers · \"{}\"", q.q),
        _ => "Subscribers".into(),
    }
}

#[component]
pub(crate) fn SubscriberTable(
    session: RwSignal<Option<Principal>>,
    query: RwSignal<Option<TableQuery>>,
    picked: RwSignal<Option<SubscriberRow>>,
    node_name: Callback<String, Option<String>>,
    router_name: Callback<String, Option<String>>,
    data: RwSignal<Option<TopologySummary>>,
    /// The canvas hosts the change dialog of this signal.
    action: RwSignal<Option<Change>>,
    /// True while the canvas draws the path of the selected subscriber.
    traced: Signal<bool>,
) -> impl IntoView {
    let rows = RwSignal::new(Vec::<SubscriberRow>::new());
    let total = RwSignal::new(None::<u64>);
    let next = RwSignal::new(None::<String>);
    let error = RwSignal::new(String::new());
    let notice = RwSignal::new(String::new());
    let filter = RwSignal::new(String::new());
    // Only the answer to the last first-page request counts.
    let version = StoredValue::new(0u32);
    let opener = StoredValue::new_local(None::<web_sys::HtmlElement>);
    let field = NodeRef::<leptos::html::Input>::new();
    let restart = RwSignal::new(0u32);
    let typed = StoredValue::new(0u32);
    let fetch = move |cursor: Option<String>| {
        let Some(q) = query.get_untracked() else {
            return;
        };
        if cursor.is_none() {
            version.update_value(|v| *v += 1);
        }
        let mine = version.get_value();
        let text = filter.get_untracked();
        let pq = PageQuery {
            kind: q.kind,
            state: q.state,
            q: (!text.is_empty()).then_some(text),
            cursor: cursor.clone(),
            ..Default::default()
        };
        let url = crate::topology_model::page_url("/api/v1/topology/subscribers", &pq);
        leptos::task::spawn_local(async move {
            let reply = crate::topology::get::<Page<SubscriberRow>>(session, &url).await;
            if version.try_get_value() != Some(mine) {
                return;
            }
            match reply {
                Ok(p) => {
                    error.set(String::new());
                    total.set(Some(p.total));
                    next.set(p.next_cursor);
                    if cursor.is_some() {
                        rows.update(|r| r.extend(p.items));
                    } else {
                        // The selected subscriber shows its new values after a change.
                        if let Some(id) =
                            picked.with_untracked(|p| p.as_ref().map(|p| p.id.clone()))
                            && let Some(r) = p.items.iter().find(|r| r.id == id)
                        {
                            picked.set(Some(r.clone()));
                        }
                        rows.set(p.items);
                    }
                }
                // The snapshot changed under a later page: load the first page again.
                Err(e) if cursor.is_some() && e == crate::topology::VIEW_CHANGED => {
                    notice.set(e.into());
                    restart.update(|n| *n += 1);
                }
                Err(e) => error.set(e.into()),
            }
        });
    };
    // A new query opens the panel and loads its first page.
    Effect::new(move |was_open: Option<bool>| {
        let q = query.get();
        let open = q.is_some();
        if let Some(q) = q {
            if was_open != Some(true) {
                opener.set_value(document().active_element().and_then(|e| e.dyn_into().ok()));
            }
            filter.set(q.q.clone());
            notice.set(String::new());
            // A new list: the selection of the old list does not apply.
            picked.set(None);
            rows.set(Vec::new());
            total.set(None);
            fetch(None);
            request_animation_frame(move || {
                if let Some(f) = field.get_untracked() {
                    let _ = f.focus();
                }
            });
        }
        open
    });
    Effect::new(move |_| {
        if restart.get() > 0 {
            rows.set(Vec::new());
            fetch(None);
        }
    });
    // A closed change dialog: load the first page again.
    Effect::new(move |was: Option<bool>| {
        let open = action.with(Option::is_some);
        if was == Some(true) && !open && query.with_untracked(Option::is_some) {
            fetch(None);
        }
        open
    });
    let locked = move || crate::topology_forms::blocked(data).is_some();
    let plan_name = move |id: &str| {
        data.with(|d| {
            d.as_ref()
                .and_then(|s| s.plans.iter().find(|p| p.id == id))
                .map(|p| p.name.clone())
        })
    };
    let close = move || {
        let kind = query.get_untracked().and_then(|q| q.kind);
        query.set(None);
        picked.set(None);
        // The opener can be gone (the card details) or hidden (the status details): then the
        // Service card of the table, else the canvas search, gets the focus.
        let back = opener
            .get_value()
            .filter(|e| e.is_connected() && e.offset_parent().is_some())
            .or_else(|| {
                let at = kind.map_or(".canvas-find".to_string(), |k| {
                    format!(".sankey-card[data-node-id=\"tier:{k}\"]")
                });
                document()
                    .query_selector(&at)
                    .ok()
                    .flatten()
                    .and_then(|e| e.dyn_into().ok())
            });
        if let Some(e) = back {
            let _ = e.focus();
        }
        opener.set_value(None);
    };
    let names = move |r: &SubscriberRow| {
        cells(r, &|id| node_name.run(id.to_string()), &|id| {
            router_name.run(id.to_string())
        })
    };
    view! {
      <Show when=move||query.with(Option::is_some)>
        <section class="subscriber-side" role="region"
          aria-label=move||query.with(|q|q.as_ref().map(title).unwrap_or_default())
          on:keydown=move|ev:web_sys::KeyboardEvent|if ev.key()=="Escape"{ev.stop_propagation();close();}>
          <header>
            <h2>{move||query.with(|q|q.as_ref().map(title).unwrap_or_default())}</h2>
            <button type="button" class="canvas-tool" aria-label="Close subscribers" title="Close subscribers"
              on:click=move|_|close()>{icon("m6 6 12 12M18 6 6 18")}</button>
          </header>
          <input node_ref=field type="search" aria-label="Filter subscribers" placeholder="Name, IP, or MAC" maxlength="128"
            prop:value=move||filter.get()
            on:input=move|ev|{
              filter.set(event_target_value(&ev));notice.set(String::new());
              // One read after the typing stops (250 ms), not one for each key.
              typed.update_value(|n|*n+=1);
              let mine=typed.get_value();
              set_timeout(move||if typed.try_get_value()==Some(mine){fetch(None);},std::time::Duration::from_millis(250));
            }/>
          <p class="subscriber-count" aria-live="polite">{move||total.get().map(|t|format!("{t} subscriber{}",if t==1{""}else{"s"}))}</p>
          <p class="canvas-notice" hidden=move||notice.with(String::is_empty)>{move||notice.get()}</p>
          <p class="notice" role="alert" hidden=move||error.with(String::is_empty)>{move||error.get()}</p>
          <p class="subscriber-empty" hidden=move||total.get()!=Some(0)>{move||{
            query.with(|q|q.as_ref().map(|q|empty_text(q,&filter.get())).unwrap_or_default())
          }}</p>
          <div class="subscriber-scroll" hidden=move||rows.with(Vec::is_empty)>
            <table class="subscriber-table">
              <thead><tr>
                <th scope="col">"Name"</th><th scope="col">"IP address"</th><th scope="col">"Profile"</th>
                <th scope="col">"Distro"</th><th scope="col">"WAN"</th><th scope="col">"Speed"</th><th scope="col">"Speed source"</th>
                <th scope="col">"Live"</th><th scope="col">"State"</th><th scope="col">"Schedule"</th>
              </tr></thead>
              <tbody>
                <For each=move||rows.get() key=|r|format!("{r:?}") children=move|r|{
                  // The key is the whole row: a reload with new values builds the row again.
                  // The names follow the node and router lists, which can load after the rows.
                  let c=Memo::new({let r=r.clone();move|_|names(&r)});
                  let name=r.name.clone();
                  let id=StoredValue::new(r.id.clone());
                  let current=move||picked.with(|p|p.as_ref().is_some_and(|p|id.with_value(|id|p.id==*id)));
                  let cell=move|f:fn(&crate::subscriber_table_model::Cells)->String|move||c.with(f);
                  view!{<tr class:picked=current>
                    <th scope="row"><button type="button" class="quiet" aria-label=format!("Select {name}")
                      aria-pressed=move||current().to_string() on:click=move|_|picked.set(Some(r.clone()))>{name.clone()}</button></th>
                    <td>{cell(|c|c.ip.clone())}</td><td>{cell(|c|c.profile.clone())}</td><td>{cell(|c|c.distro.clone())}</td>
                    <td>{cell(|c|c.wan.clone())}</td><td>{cell(|c|c.speed.clone())}</td><td>{cell(|c|c.speed_source.clone())}</td><td>{cell(|c|c.live.clone())}</td>
                    <td>{cell(|c|c.state.clone())}</td><td>{cell(|c|c.schedule.clone())}</td>
                  </tr>}
                }/>
              </tbody>
            </table>
          </div>
          <button type="button" class="quiet" hidden=move||next.with(Option::is_none)
            on:click=move|_|{
              // One read for each cursor: a second click waits for the next cursor.
              let cursor=next.get_untracked();
              next.set(None);
              if cursor.is_some(){fetch(cursor);}
            }>"Load more"</button>
          {move||picked.get().map(|r|{
            let lines=card_lines(&r,&|id|node_name.run(id.to_string()),&|id|router_name.run(id.to_string()),&plan_name);
            let (pin,plan)=(Change::SubscriberPin(r.id.clone(),r.pin.clone()),Change::SubscriberPlan(r.id.clone(),r.plan_id.clone()));
            view!{
              <section class="subscriber-card" role="region" aria-label=format!("Subscriber {}",r.name)>
                <h3>{r.name.clone()}</h3>
                {(r.state!="online").then(||view!{<p class="subscriber-empty">"Offline. No path on the canvas."</p>})}
                {let online=r.state=="online";move||(online && !traced.get()).then(||view!{
                  <p class="subscriber-empty">"No path on the canvas: its WAN or profile card is not in the Sankey."</p>})}
                <dl>{lines.into_iter().map(|(k,v)|{
                  // The WAN line adds why the subscriber is on it, and since when.
                  let v=if k=="WAN"{wan_line(&v,r.wan_reason.as_ref(),&|id|node_name.run(id.to_string()).unwrap_or_else(||id.to_string()),&clock)}else{v};
                  // The speed steps sit under the Speed value they explain.
                  let steps=(k=="Speed").then_some(r.speed.as_ref()).flatten().map(|s|view!{
                    <ul class="subscriber-steps" aria-label="Speed steps">
                      {s.steps.iter().map(|st|view!{<li>{step_line(st)}</li>}).collect_view()}
                    </ul>
                  });
                  view!{<div class:subscriber-speed=k=="Speed"><dt>{k}</dt><dd>{v}{steps}</dd></div>}
                }).collect_view()}</dl>
                <div class="form-actions">
                  <button type="button" class="quiet" disabled=locked on:click=move|_|action.set(Some(pin.clone()))>
                    {if r.pin.is_some(){"Change or release pin"}else{"Pin to WAN"}}</button>
                  <button type="button" class="quiet" disabled=locked on:click=move|_|action.set(Some(plan.clone()))>"Change plan"</button>
                </div>
              </section>
            }
          })}
        </section>
      </Show>
    }
}
