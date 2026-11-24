//! Cached router metadata and the shared connection editor for canvas cards.
use crate::router_form::{AdminAction, Ctx, EditableSection, SavedNotice};
use crate::router_form_model::Section;
use leptos::prelude::*;
use web_contract::{Principal, routers::RouterInventory, source_studio::StudioCapabilities};

#[derive(Clone, Copy)]
pub(crate) struct RouterWorkspace {
    pub ctx: Ctx,
    pub caps: RwSignal<Option<StudioCapabilities>>,
    pub error: RwSignal<String>,
}

pub(crate) fn workspace(session: RwSignal<Option<Principal>>) -> RouterWorkspace {
    let ctx = Ctx {
        inventory: RwSignal::new(None),
        refresh: RwSignal::new(0),
        saved: RwSignal::new(None),
        session,
    };
    let caps = RwSignal::new(None);
    let error = RwSignal::new(String::new());
    let generation = StoredValue::new(0_u64);
    let previous_actor = StoredValue::new(None::<(String, String)>);
    let alive = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let end = alive.clone();
    on_cleanup(move || end.store(false, std::sync::atomic::Ordering::Relaxed));
    Effect::new(move |_| {
        let actor = session.get().map(|p| (p.username, p.csrf));
        ctx.refresh.track();
        if previous_actor.get_value() != actor {
            ctx.inventory.set(None);
            ctx.saved.set(None);
            caps.set(None);
            previous_actor.set_value(actor.clone());
        }
        generation.update_value(|n| *n = n.wrapping_add(1));
        let seq = generation.get_value();
        let alive = alive.clone();
        leptos::task::spawn_local(async move {
            let inventory =
                crate::topology_studio_api::get::<RouterInventory>(session, "/api/v1/routers")
                    .await;
            let capabilities = crate::topology_studio_api::get::<StudioCapabilities>(
                session,
                "/api/v1/topology/source-capabilities",
            )
            .await;
            if !alive.load(std::sync::atomic::Ordering::Relaxed)
                || generation.get_value() != seq
                || actor != session.get_untracked().map(|p| (p.username, p.csrf))
            {
                return;
            }
            caps.set(
                capabilities
                    .ok()
                    .filter(|c| c.version == web_contract::source_studio::VERSION),
            );
            match inventory {
                Ok(value) => {
                    ctx.inventory.set(Some(value));
                    error.set(String::new());
                }
                Err(e) => error.set(e.message),
            }
        });
    });
    RouterWorkspace { ctx, caps, error }
}

#[component]
pub(crate) fn ConnectionCard(
    state: RouterWorkspace,
    router_id: String,
    visible: Signal<bool>,
) -> impl IntoView {
    let id = StoredValue::new(router_id);
    view! {
      <Show when=move||visible.get()>
        <SavedNotice router_id=id.get_value() icons=true/>
        {move||state.ctx.inventory.with(|i|i.as_ref().and_then(|i|i.routers.iter().find(|r|r.id==id.get_value()).cloned())).map(|r|view!{
          <p class="field-help">{if r.roles.is_empty(){"No sources".to_string()}else{format!("Configured sources: {}",r.roles.join(", "))}}</p>
          <h3>"Connection"</h3>
          <AdminAction router=r.clone()/>
          <EditableSection router=r section=Section::Connection icons=true/>
        })}
        <Show when=move||state.ctx.inventory.with(|i|i.as_ref().is_none_or(|i|!i.routers.iter().any(|r|r.id==id.get_value())))>
          <p role="status">"Router saved. Waiting for the loaded router configuration."</p>
        </Show>
        <Show when=move||!state.error.get().is_empty()>
          <p role="alert">{move||state.error.get()}</p>
          <button type="button" class="quiet" on:click=move|_|state.ctx.refresh.update(|n|*n=n.wrapping_add(1))>"Reload routers"</button>
        </Show>
      </Show>
    }
}
