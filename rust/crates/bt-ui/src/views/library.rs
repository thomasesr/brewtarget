// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/library.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! The brewery's library, and the server administration a superuser may do.
//!
//! A brewer sees where their recipes live and may take a copy or put one back.  A superuser also
//! sees every brewery and the switch that lets a new one register itself, because those are
//! server decisions rather than brewing ones.

use dioxus::prelude::*;

use super::session::{Session, SessionState};
use crate::client::Client;
use crate::t;

#[component]
pub fn Library() -> Element {
    let client = use_context::<Client>();
    let session = Session(use_context::<Signal<SessionState>>());
    let me = session.get().me;
    let refresh = use_signal(|| 0u32);
    let status = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            refresh();
            async move { client.library_status().await }
        }
    });

    let Some(me) = me else {
        return rsx! { section { class: "bt-screen", p { {t!("accounts-admins-only")} } } };
    };
    let superuser = me.superuser;

    rsx! {
        section { class: "bt-screen bt-library",
            h2 { {t!("library-title")} }
            p { class: "bt-account-note", {t!("library-lead")} }

            match &*status.read() {
                None => rsx! { p { class: "bt-loading", {t!("transfer-reading")} } },
                Some(Err(error)) => rsx! { p { class: "bt-error", role: "alert", "{error}" } },
                Some(Ok(status)) => rsx! {
                    match status.status.as_str() {
                        "ready" => rsx! {
                            p { class: "bt-done", {t!("library-status-ready", version = status.schema_version.unwrap_or(0))} }
                        },
                        "provisioning" => rsx! { p { class: "bt-loading", {t!("library-status-provisioning")} } },
                        "failed" => rsx! { p { class: "bt-error", {t!("library-status-failed")} } },
                        "deleting" => rsx! { p { class: "bt-warning", {t!("library-status-deleting")} } },
                        _ => rsx! { p { {t!("library-status-none")} } },
                    }
                    if let Some(namespace) = &status.namespace {
                        p { class: "bt-note", {t!("library-namespace", namespace = namespace.clone())} }
                    }
                    if status.status == "ready" {
                        Copy { }
                        if me.is_admin() {
                            Restore { on_restored: move |_| { let mut refresh = refresh; refresh += 1; } }
                        }
                        if let Some(id) = status.id {
                            if me.is_admin() { Invites { brewery: id } }
                        }
                    }
                },
            }

            if superuser {
                Server { }
                Breweries { }
            }
        }
    }
}

#[component]
fn Copy() -> Element {
    rsx! {
        section { class: "bt-library-part",
            h3 { {t!("library-backup")} }
            p { class: "bt-note", {t!("library-backup-lead")} }
            a { class: "bt-button bt-primary", href: "/api/library/backup", download: "library.brewery.json",
                {t!("library-backup")}
            }
        }
    }
}

#[component]
fn Restore(on_restored: EventHandler<usize>) -> Element {
    let client = use_context::<Client>();
    let mut said = use_signal(|| Option::<Result<usize, String>>::None);
    let choose = move |event: FormEvent| {
        let client = client.clone();
        let Some(file) = event.files().first().cloned() else { return };
        said.set(None);
        spawn(async move {
            let contents = match file.read_string().await {
                Ok(contents) => contents,
                Err(error) => {
                    said.set(Some(Err(format!("{} could not be read: {error}", file.name()))));
                    return;
                }
            };
            match client.restore(&contents).await {
                Ok(restored) => {
                    said.set(Some(Ok(restored.rows)));
                    on_restored.call(restored.rows);
                }
                Err(error) => said.set(Some(Err(error.to_string()))),
            }
        });
    };

    rsx! {
        section { class: "bt-library-part",
            h3 { {t!("library-restore")} }
            p { class: "bt-warning", {t!("library-restore-warning")} }
            input { r#type: "file", accept: ".json,.brewery.json", onchange: choose }
            match said() {
                None => rsx! {},
                Some(Ok(rows)) => rsx! { p { class: "bt-done", role: "status", {t!("library-restored", rows = rows)} } },
                Some(Err(message)) => rsx! { p { class: "bt-error", role: "alert", "{message}" } },
            }
        }
    }
}

#[component]
fn Invites(brewery: i64) -> Element {
    let client = use_context::<Client>();
    let refresh = use_signal(|| 0u32);
    let mut role = use_signal(|| "user".to_owned());
    let mut label = use_signal(String::new);
    let mut made = use_signal(|| Option::<String>::None);
    let mut trouble = use_signal(|| Option::<String>::None);

    let listed = use_resource({
        let source = client.clone();
        move || {
            let source = source.clone();
            refresh();
            async move { source.invites(brewery).await }
        }
    });

    let making = client.clone();
    let make = move |event: FormEvent| {
        event.prevent_default();
        let client = making.clone();
        let (wanted, note) = (role(), label());
        trouble.set(None);
        spawn(async move {
            match client.make_invite(brewery, &wanted, &note, None).await {
                Ok(open) => {
                    made.set(Some(open.token));
                    label.set(String::new());
                    let mut refresh = refresh;
                    refresh += 1;
                }
                Err(error) => trouble.set(Some(error.to_string())),
            }
        });
    };

    rsx! {
        section { class: "bt-library-part",
            h3 { {t!("library-invites")} }
            p { class: "bt-note", {t!("library-invite-lead")} }
            form { onsubmit: make,
                label { {t!("library-invite-role")} }
                select { onchange: move |event| role.set(event.value()),
                    option { value: "user", {t!("account-role-user")} }
                    option { value: "viewer", {t!("account-role-viewer")} }
                    option { value: "admin", {t!("account-role-admin")} }
                }
                label { {t!("library-invite-label")} }
                input { r#type: "text", value: "{label}", oninput: move |event| label.set(event.value()) }
                button { r#type: "submit", class: "bt-primary", {t!("library-make-invite")} }
            }
            if let Some(token) = made() {
                p { class: "bt-done", role: "status", {t!("library-invite-token", token = token)} }
            }
            if let Some(why) = trouble() {
                p { class: "bt-error", role: "alert", "{why}" }
            }
            match &*listed.read() {
                None => rsx! {},
                Some(Err(error)) => rsx! { p { class: "bt-error", "{error}" } },
                Some(Ok(invites)) if invites.is_empty() => rsx! { p { class: "bt-note", {t!("library-no-invites")} } },
                Some(Ok(invites)) => rsx! {
                    table { class: "bt-table",
                        thead { tr {
                            th { {t!("account-role")} }
                            th { {t!("library-invite-label")} }
                            th { {t!("library-invite-expires")} }
                            th { {t!("accounts-actions")} }
                        } }
                        tbody {
                            for invite in invites.clone() {
                                tr {
                                    td { {role_label(&invite.role)} }
                                    td { {invite.label.clone().unwrap_or_default()} }
                                    td { {invite.expires_at.to_string()} }
                                    td {
                                        button {
                                            class: "bt-danger",
                                            onclick: {
                                                let client = client.clone();
                                                let id = invite.id;
                                                move |_| {
                                                    let client = client.clone();
                                                    spawn(async move {
                                                        if client.revoke_invite(brewery, id).await.is_ok() {
                                                            let mut refresh = refresh;
                                                            refresh += 1;
                                                        }
                                                    });
                                                }
                                            },
                                            {t!("library-revoke-invite")}
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
            }
        }
    }
}

#[component]
fn Server() -> Element {
    let client = use_context::<Client>();
    let mut said = use_signal(|| Option::<Result<String, String>>::None);
    let settings = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            async move { client.library_settings().await }
        }
    });

    rsx! {
        section { class: "bt-library-part",
            h3 { {t!("library-superuser")} }
            match &*settings.read() {
                None => rsx! { p { class: "bt-loading", {t!("transfer-reading")} } },
                Some(Err(error)) => rsx! { p { class: "bt-error", "{error}" } },
                Some(Ok(current)) => rsx! {
                    label {
                        input {
                            r#type: "checkbox",
                            checked: current.registration_open,
                            onchange: {
                                let client = client.clone();
                                move |event: Event<FormData>| {
                                    let client = client.clone();
                                    let open = event.checked();
                                    spawn(async move {
                                        let outcome = client
                                            .set_library_settings(open)
                                            .await
                                            .map(|_| if open { "Open" } else { "Closed" }.to_owned())
                                            .map_err(|error| error.to_string());
                                        said.set(Some(outcome));
                                    });
                                }
                            },
                        }
                        {t!("library-registration")}
                    }
                },
            }
            match said() {
                None => rsx! {},
                Some(Ok(what)) => rsx! { p { class: "bt-done", role: "status", "{what}" } },
                Some(Err(message)) => rsx! { p { class: "bt-error", role: "alert", "{message}" } },
            }
        }
    }
}

#[component]
fn Breweries() -> Element {
    let client = use_context::<Client>();
    let refresh = use_signal(|| 0u32);
    let mut name = use_signal(String::new);
    let mut admin = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut trouble = use_signal(|| Option::<String>::None);
    let mut confirming = use_signal(|| Option::<i64>::None);

    let listed = use_resource({
        let source = client.clone();
        move || {
            let source = source.clone();
            refresh();
            async move { source.breweries().await }
        }
    });

    let creating = client.clone();
    let create = move |event: FormEvent| {
        event.prevent_default();
        let client = creating.clone();
        let (wanted, first, secret) = (name(), admin(), password());
        trouble.set(None);
        spawn(async move {
            match client.create_brewery(&wanted, &first, &secret).await {
                Ok(_) => {
                    let mut password = password;
                    password.set(String::new());
                    let mut refresh = refresh;
                    refresh += 1;
                }
                Err(error) => trouble.set(Some(error.to_string())),
            }
        });
    };

    rsx! {
        section { class: "bt-library-part",
            h3 { {t!("library-breweries")} }
            match &*listed.read() {
                None => rsx! { p { class: "bt-loading", {t!("transfer-reading")} } },
                Some(Err(error)) => rsx! { p { class: "bt-error", "{error}" } },
                Some(Ok(breweries)) => rsx! {
                    table { class: "bt-table",
                        thead { tr {
                            th { {t!("library-brewery-name")} }
                            th { {t!("library-brewery-members")} }
                            th { {t!("library-namespace")} }
                            th { {t!("accounts-actions")} }
                        } }
                        tbody {
                            for brewery in breweries.clone() {
                                tr {
                                    td { {brewery.name.clone()} }
                                    td { {t!("library-brewery-members", count = brewery.members)} }
                                    td { {brewery.namespace.clone()} }
                                    td {
                                        button {
                                            class: "bt-danger",
                                            onclick: {
                                                let client = client.clone();
                                                let id = brewery.id;
                                                move |_| {
                                                    if confirming() != Some(id) {
                                                        confirming.set(Some(id));
                                                        return;
                                                    }
                                                    confirming.set(None);
                                                    let client = client.clone();
                                                    let mut refresh = refresh;
                                                    spawn(async move {
                                                        if client.delete_brewery(id).await.is_ok() {
                                                            refresh += 1;
                                                        }
                                                    });
                                                }
                                            },
                                            if confirming() == Some(brewery.id) {
                                                {t!("library-delete-confirm")}
                                            } else {
                                                {t!("library-delete-brewery")}
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
            }

            h4 { {t!("library-new-brewery")} }
            form { class: "bt-library-form", onsubmit: create,
                label { {t!("library-brewery-name")} }
                input { r#type: "text", value: "{name}", oninput: move |event| name.set(event.value()) }
                label { {t!("library-brewery-admin")} }
                input { r#type: "text", value: "{admin}", oninput: move |event| admin.set(event.value()) }
                label { {t!("library-brewery-password")} }
                input { r#type: "password", value: "{password}", oninput: move |event| password.set(event.value()) }
                button { r#type: "submit", class: "bt-primary", {t!("library-create-brewery")} }
            }
            if let Some(why) = trouble() {
                p { class: "bt-error", role: "alert", "{why}" }
            }
        }
    }
}

fn role_label(role: &str) -> String {
    match role {
        "admin" => t!("account-role-admin"),
        "viewer" => t!("account-role-viewer"),
        _ => t!("account-role-user"),
    }
}
