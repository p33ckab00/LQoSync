//! Discovery tray. WAN decisions use the current revision and preserve unknown requests.
use crate::{
    topology_studio_model::StudioDraft,
    topology_studio_preview::{EvidencePane, Preview},
};
use leptos::prelude::*;
use web_contract::{
    Principal,
    source_studio::*,
    topology::{BuilderEdit, EditRequest, TopologySummary},
};

#[component]
pub(crate) fn DiscoveryTray(
    session: RwSignal<Option<Principal>>,
    config: RwSignal<Option<RouterSourceConfig>>,
    caps: RwSignal<Option<StudioCapabilities>>,
    draft: RwSignal<Option<StudioDraft>>,
    data: RwSignal<Option<TopologySummary>>,
    state: Preview,
    visible: Signal<bool>,
    locked: Signal<bool>,
    busy: RwSignal<bool>,
    reload: Callback<()>,
) -> impl IntoView {
    let memory = expect_context::<crate::topology_studio::StudioMemory>().0;
    let message = RwSignal::new(String::new());
    // The interface whose unpin waits for a confirmation, and its card count below the WAN.
    let confirm = RwSignal::new(None::<(String, usize)>);
    let alive = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let end = alive.clone();
    on_cleanup(move || {
        end.store(false, std::sync::atomic::Ordering::Relaxed);
        busy.try_set(false);
    });
    let router =
        move || config.with(|c| c.as_ref().map(|c| c.router_id.clone()).unwrap_or_default());
    let pending = move || memory.with(|m| m.wan_edits.get(&router()).cloned());
    let supported = move || {
        caps.with(|c| {
            c.as_ref().is_some_and(|c| {
                [StudioFeature::WanEvidence, StudioFeature::PolicySave]
                    .iter()
                    .all(|f| c.features.contains(f))
            })
        })
    };
    let ready = move || {
        !busy.get()
            && !locked.get()
            && !state.busy.get()
            && supported()
            && config.with(|c| {
                c.as_ref().is_some_and(|c| {
                    !c.config_digest.is_empty()
                        && c.config_digest == c.loaded_config_digest
                        && c.policy_revision
                            == data.with(|s| s.as_ref().and_then(|s| s.registry_revision.clone()))
                        && c.policy_revision.is_some()
                })
            })
    };
    let execute = Callback::new(move |(request, resume): (EditRequest, bool)| {
        if busy.get_untracked() || locked.get_untracked() || state.busy.get_untracked() {
            return;
        }
        busy.set(true);
        message.set("Saving WAN classification…".into());
        let actor = session.get_untracked().map(|p| p.username);
        let alive = alive.clone();
        leptos::task::spawn_local(async move {
            let id = match &request.edit {
                BuilderEdit::WanCandidateSet { router_id, .. } => router_id.clone(),
                _ => return,
            };
            let answer = crate::topology_studio_api::edit(session, &request, resume, || {
                config.try_get_untracked().flatten().is_some_and(|c| {
                    c.router_id == id
                        && matches!(&request.edit,BuilderEdit::WanCandidateSet{expected_config_digest,..} if c.config_digest==*expected_config_digest && c.loaded_config_digest==*expected_config_digest)
                        && c.policy_revision
                            .as_deref()
                            .and_then(|r| r.parse::<u64>().ok())
                            == Some(request.expected_revision)
                })
            })
            .await;
            if !alive.load(std::sync::atomic::Ordering::Relaxed)
                || actor != session.get_untracked().map(|p| p.username)
            {
                return;
            }
            match answer {
                Ok(op) if op.state == "saved" => {
                    if let Some(revision) =
                        crate::topology_studio_model::saved_revision(&op, &request)
                    {
                        memory.update(|m| {
                            m.wan_edits.remove(&id);
                        });
                        draft.update(|d| {
                            if let Some(d) = d
                                && d.router_id == id
                            {
                                d.policy_revision = Some(revision);
                            }
                        });
                        message.set("WAN classification saved.".into());
                        state.refresh_config();
                        reload.run(());
                    } else {
                        message.set("The saved revision is missing. Recover the WAN decision before another change.".into());
                    }
                }
                Ok(op) if op.state == "outcome_unknown" => {
                    message.set(
                        "The WAN decision outcome is unknown. Recover it before another change."
                            .into(),
                    );
                }
                Ok(op) => {
                    memory.update(|m| {
                        m.wan_edits.remove(&id);
                    });
                    message.set(format!(
                        "WAN decision not saved: {}",
                        op.error
                            .or_else(|| op.receipt.and_then(|r| r.error))
                            .unwrap_or(op.state)
                    ));
                }
                Err(e) => {
                    if !e.uncertain && e.status.is_some() {
                        memory.update(|m| {
                            m.wan_edits.remove(&id);
                        });
                    }
                    message.set(e.message);
                }
            }
            busy.set(false);
        });
    });
    let decide = Callback::new(
        move |(interface, decision): (String, WanCandidateDecision)| {
            if !ready() || pending().is_some() {
                return;
            }
            let Some(c) = config.get_untracked() else {
                return;
            };
            let Some(revision) = c.policy_revision.as_deref().and_then(|r| r.parse().ok()) else {
                return;
            };
            let request = EditRequest {
                key: crate::topology_forms::new_key(),
                expected_revision: revision,
                edit: BuilderEdit::WanCandidateSet {
                    router_id: c.router_id.clone(),
                    expected_config_digest: c.config_digest,
                    interface,
                    decision,
                },
            };
            memory.update(|m| {
                m.wan_edits.insert(c.router_id, request.clone());
            });
            execute.run((request, false));
        },
    );
    view! {<Show when=move||visible.get()><section class="studio-resource-tray" aria-label="Discovered resources">
      <EvidencePane state inline=true blocked=Signal::derive(move||locked.get()||busy.get())/>
      <section class="studio-wan-tray" aria-label="Discovered WAN interfaces"><h4>"WAN interfaces"</h4>
        <p class="field-help">"Pin classifies an interface. Configure its WAN card to set capacity. Discovery changes no router settings."</p>
        <Show when=move||!supported()><p role="status">"WAN classification is unavailable on this backend."</p></Show>
        {move||config.get().map(|c|{let id=StoredValue::new(c.router_id);c.wan_candidates.into_iter().filter(|w|w.decision!=Some(WanCandidateDecision::Ignore)).map(move|w|{
          let w=StoredValue::new(w);let pinned=w.with_value(|w|w.decision==Some(WanCandidateDecision::Pin));
          let used=move||data.with(|d|d.as_ref().is_some_and(|d|d.sources.iter().any(|s|s.kind=="wan"&&s.router_id.as_deref()==Some(&id.get_value())&&s.endpoint.as_deref()==Some(&w.get_value().interface)&&d.nodes.iter().any(|n|n.kind=="wan"&&n.source_id.as_deref()==Some(&s.id)))));
          view!{<div class="studio-wan-row" data-interface=w.with_value(|w|w.interface.clone()) data-pinned=pinned.to_string()>
            <div><strong>{w.with_value(|w|w.interface.clone())}</strong><span class="canvas-chip">{if pinned{"Pinned"}else{"Unpinned"}}</span>
            <p class="field-help">{w.with_value(|w|format!("{} · {}",crate::topology_studio_model::key(&w.interface_state),crate::topology_studio_model::key(&w.read_state)))}</p>
            {w.with_value(|w|w.routes.iter().map(|r|view!{<p class="field-help">{format!("{} · {} · {}",r.routing_table,if r.active{"active"}else{"inactive"},r.gateway.as_deref().unwrap_or("Gateway unavailable"))}</p>}).collect_view())}</div>
            <Show when=supported><button type="button" class="canvas-tool" aria-label=w.with_value(|w|format!("{} {}",if pinned{"Unpin"}else{"Pin"},w.interface)) title=if pinned{"Unpin WAN interface"}else{"Pin WAN interface"} aria-pressed=pinned.to_string() disabled=move||!ready()||pending().is_some() on:click=move|_|{
              let interface=w.with_value(|w|w.interface.clone());
              if !pinned {return decide.run((interface,WanCandidateDecision::Pin));}
              match data.with(|d|d.as_ref().and_then(|s|crate::topology_discovery_model::wan_children(s,&id.get_value(),&interface))){
                Some(n) if n>0=>confirm.set(Some((interface,n))),
                _=>decide.run((interface,WanCandidateDecision::Clear)),
              }
            }>
              <svg viewBox="0 0 24 24" fill=if pinned{"currentColor"}else{"none"} stroke="currentColor" stroke-width="1.8" aria-hidden="true"><path d="m16 3 5 5-4 2-3 6-3-3-7 7 7-7-3-3 6-3z"/></svg>
            </button>
            <button type="button" class="canvas-tool" aria-label=w.with_value(|w|format!("Ignore {}",w.interface)) title="Ignore WAN interface" disabled=move||!ready()||pending().is_some()||used() on:click=move|_|decide.run((w.with_value(|w|w.interface.clone()),WanCandidateDecision::Ignore))>{crate::topology_canvas::icon("M3 3l18 18M10 5h2c6 0 10 7 10 7a18 18 0 0 1-5 5M6 6a18 18 0 0 0-4 6s4 7 10 7h2")}</button></Show>
            {move||confirm.get().filter(|(i,_)|w.with_value(|w|w.interface==*i)).map(|(interface,n)|view!{
              <div class="studio-wan-confirm" role="group" aria-label=format!("Confirm unpin of {interface}")>
                <p role="alert">{format!("{interface} has a saved WAN card with {n} card{} below it. Unpin clears only the classification. The WAN card and the cards below it stay.",if n==1{""}else{"s"})}</p>
                <div class="form-actions">
                  <button type="button" class="quiet" on:click=move|_|confirm.set(None)>"Keep pin"</button>
                  <button type="button" class="primary" disabled=move||!ready()||pending().is_some() on:click={let interface=interface.clone();move|_|{confirm.set(None);decide.run((interface.clone(),WanCandidateDecision::Clear));}}>"Unpin"</button>
                </div>
              </div>
            })}
          </div>}
        }).collect_view()})}
        <Show when=move||config.with(|c|c.as_ref().is_some_and(|c|c.wan_candidates.iter().all(|w|w.decision==Some(WanCandidateDecision::Ignore))))><p>"No visible WAN evidence. Discover WAN sources to refresh it."</p></Show>
        <Show when=move||pending().is_some()&&!busy.get()><button type="button" class="quiet" on:click=move|_|if let Some(q)=pending(){execute.run((q,true));}>"Recover WAN decision"</button></Show>
        <button type="button" class="quiet" disabled=move||busy.get()||state.busy.get() on:click=move|_|{state.refresh_config();reload.run(());}>"Reload cached evidence"</button>
        <p role="status">{move||message.get()}</p>
      </section>
    </section></Show>}
}
