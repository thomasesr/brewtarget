// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/accounts_admin.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! The admin's screen: who has an account, and what they may do.
//!
//! Hidden from anyone who is not an admin, and refused to them by the server as well. The first
//! of those is a courtesy; the second is the control.
//!
//! The last admin cannot be demoted, disabled or deleted, and the server is what says so. This
//! screen does not try to work out which one that is and grey it out: the rule depends on every
//! other account's role and status at the moment of asking, so the honest thing is to ask and
//! show the answer.

use dioxus::prelude::*;

use super::session::{Session, SessionState};
use crate::client::{Client, Me};
use crate::t;

/// The roles an account may be given, in the order they are offered.
const ROLES: [&str; 3] = ["admin", "user", "viewer"];

fn role_name(role: &str) -> String {
    match role {
        "admin" => t!("account-role-admin"),
        "viewer" => t!("account-role-viewer"),
        _ => t!("account-role-user"),
    }
}

#[component]
pub fn Accounts() -> Element {
    let client = use_context::<Client>();
    let session = Session(use_context::<Signal<SessionState>>());
    let refresh = use_signal(|| 0u32);
    let said = use_signal(|| Option::<Result<String, String>>::None);

    let everyone = use_resource({
        let client = client.clone();
        move || {
            let client = client.clone();
            refresh();
            async move { client.accounts().await }
        }
    });

    // The server refuses this to anyone else, so this is only about not showing a screen that
    // would be nothing but a refusal.
    if !session.get().me.as_ref().map(Me::is_admin).unwrap_or(false) {
        return rsx! {
            section { class: "bt-screen",
                h2 { {t!("accounts-title")} }
                p { {t!("accounts-admins-only")} }
            }
        };
    }

    rsx! {
        section { class: "bt-screen bt-accounts",
            h2 { {t!("accounts-title")} }
            p { class: "bt-account-note", {t!("accounts-lead")} }

            match &*everyone.read() {
                Some(Ok(accounts)) => rsx! {
                    table { class: "bt-table",
                        thead {
                            tr {
                                th { {t!("account-username")} }
                                th { {t!("account-display-name")} }
                                th { {t!("account-email")} }
                                th { {t!("account-role")} }
                                th { {t!("accounts-may-sign-in")} }
                                th { {t!("accounts-actions")} }
                            }
                        }
                        tbody {
                            for account in accounts.clone() {
                                Row { key: "{account.id}", account, said, refresh }
                            }
                        }
                    }
                },
                Some(Err(error)) => rsx! { p { class: "bt-account-trouble", role: "alert", "{error}" } },
                None => rsx! { p { {t!("common-loading")} } },
            }

            super::account::Said { said: said() }
            NewAccount { said, refresh }
        }
    }
}

/// One account, with the two things an admin changes about it and the two it does to it.
#[component]
fn Row(account: Me, said: Signal<Option<Result<String, String>>>, refresh: Signal<u32>) -> Element {
    let client = use_context::<Client>();
    let session = Session(use_context::<Signal<SessionState>>());
    let is_me = session.get().me.map(|me| me.id) == Some(account.id);

    // Whether this account may sign in is not on the account the server hands back -- `Me` says
    // what somebody is, not whether they are shut out -- so the tick reflects what was asked for
    // and the answer comes from the refresh.
    let amend = move |role: Option<String>, status: Option<String>| {
        let client = client.clone();
        let id = account.id;
        spawn(async move {
            match client.amend_account(id, role.as_deref(), status.as_deref()).await {
                Ok(_) => {
                    said.set(Some(Ok(t!("accounts-changed"))));
                    refresh += 1;
                }
                Err(error) => said.set(Some(Err(error.to_string()))),
            }
        });
    };

    rsx! {
        tr {
            td { "{account.username}" }
            td { "{account.display_name}" }
            td { {account.email.clone().unwrap_or_default()} }
            td {
                select {
                    value: "{account.role}",
                    onchange: {
                        let amend = amend;
                        move |event: Event<FormData>| amend(Some(event.value()), None)
                    },
                    for role in ROLES {
                        option { value: "{role}", selected: account.role == role, {role_name(role)} }
                    }
                }
            }
            td {
                EnabledToggle { account: account.clone(), said, refresh }
            }
            td { class: "bt-accounts-actions",
                ResetPassword { account: account.clone(), said }
                if !is_me {
                    Remove { account: account.clone(), said, refresh }
                }
            }
        }
    }
}

/// Whether this account may sign in.
#[component]
fn EnabledToggle(account: Me, said: Signal<Option<Result<String, String>>>, refresh: Signal<u32>) -> Element {
    let client = use_context::<Client>();
    let mut busy = use_signal(|| false);

    rsx! {
        div { class: "bt-accounts-enable",
            button {
                r#type: "button",
                class: "bt-secondary",
                disabled: busy(),
                onclick: {
                    let client = client.clone();
                    let id = account.id;
                    move |_| {
                        let client = client.clone();
                        busy.set(true);
                        spawn(async move {
                            let outcome = client.amend_account(id, None, Some("disabled")).await;
                            busy.set(false);
                            match outcome {
                                Ok(_) => {
                                    said.set(Some(Ok(t!("accounts-signed-out"))));
                                    refresh += 1;
                                }
                                Err(error) => said.set(Some(Err(error.to_string()))),
                            }
                        });
                    }
                },
                {t!("accounts-disable")}
            }
            button {
                r#type: "button",
                class: "bt-secondary",
                disabled: busy(),
                onclick: {
                    let client = client.clone();
                    let id = account.id;
                    move |_| {
                        let client = client.clone();
                        busy.set(true);
                        spawn(async move {
                            let outcome = client.amend_account(id, None, Some("active")).await;
                            busy.set(false);
                            match outcome {
                                Ok(_) => {
                                    said.set(Some(Ok(t!("accounts-changed"))));
                                    refresh += 1;
                                }
                                Err(error) => said.set(Some(Err(error.to_string()))),
                            }
                        });
                    }
                },
                {t!("accounts-enable")}
            }
        }
    }
}

/// Setting somebody's password for them, which ends every session they had.
#[component]
fn ResetPassword(account: Me, said: Signal<Option<Result<String, String>>>) -> Element {
    let client = use_context::<Client>();
    let mut asking = use_signal(|| false);
    let mut fresh = use_signal(String::new);

    rsx! {
        if asking() {
            form {
                class: "bt-accounts-reset",
                onsubmit: {
                    let client = client.clone();
                    let id = account.id;
                    move |event: FormEvent| {
                        event.prevent_default();
                        let client = client.clone();
                        let new = fresh();
                        spawn(async move {
                            match client.reset_account_password(id, &new).await {
                                Ok(()) => {
                                    said.set(Some(Ok(t!("accounts-password-set"))));
                                    asking.set(false);
                                }
                                Err(error) => said.set(Some(Err(error.to_string()))),
                            }
                            // Emptied either way: a password left in a field is a password on
                            // the screen of whoever sits down next.
                            fresh.set(String::new());
                        });
                    }
                },
                input {
                    r#type: "password",
                    autocomplete: "new-password",
                    placeholder: t!("account-new-password"),
                    value: "{fresh}",
                    oninput: move |event| fresh.set(event.value()),
                }
                button { r#type: "submit", class: "bt-primary", {t!("common-save")} }
                button {
                    r#type: "button",
                    class: "bt-secondary",
                    onclick: move |_| {
                        fresh.set(String::new());
                        asking.set(false);
                    },
                    {t!("common-cancel")}
                }
            }
        } else {
            button {
                r#type: "button",
                class: "bt-secondary",
                onclick: move |_| asking.set(true),
                {t!("accounts-reset-password")}
            }
        }
    }
}

/// Removing an account, with the two-step every irreversible button here has.
#[component]
fn Remove(account: Me, said: Signal<Option<Result<String, String>>>, refresh: Signal<u32>) -> Element {
    let client = use_context::<Client>();
    let mut sure = use_signal(|| false);

    rsx! {
        if sure() {
            span { class: "bt-accounts-confirm",
                {t!("accounts-delete-sure", name = account.username.clone())}
                button {
                    r#type: "button",
                    class: "bt-danger",
                    onclick: {
                        let client = client.clone();
                        let id = account.id;
                        move |_| {
                            let client = client.clone();
                            spawn(async move {
                                match client.delete_account(id).await {
                                    Ok(()) => {
                                        said.set(Some(Ok(t!("accounts-deleted"))));
                                        refresh += 1;
                                    }
                                    Err(error) => said.set(Some(Err(error.to_string()))),
                                }
                                sure.set(false);
                            });
                        }
                    },
                    {t!("common-delete")}
                }
                button { r#type: "button", class: "bt-secondary", onclick: move |_| sure.set(false), {t!("common-cancel")} }
            }
        } else {
            button { r#type: "button", class: "bt-secondary", onclick: move |_| sure.set(true), {t!("common-delete")} }
        }
    }
}

/// Making an account, which is the thing only this screen can do.
#[component]
fn NewAccount(said: Signal<Option<Result<String, String>>>, refresh: Signal<u32>) -> Element {
    let client = use_context::<Client>();
    let mut username = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut email = use_signal(String::new);
    let mut role = use_signal(|| "user".to_owned());

    let make = move |event: FormEvent| {
        event.prevent_default();
        let client = client.clone();
        let (name, secret, address, chosen) = (username(), password(), email(), role());
        if name.trim().is_empty() || secret.is_empty() {
            said.set(Some(Err(t!("session-both-fields"))));
            return;
        }
        spawn(async move {
            let outcome = client.create_account(&name, &secret, &chosen, &address).await;
            password.set(String::new());
            match outcome {
                Ok(made) => {
                    said.set(Some(Ok(t!("accounts-made", name = made.username))));
                    username.set(String::new());
                    email.set(String::new());
                    refresh += 1;
                }
                Err(error) => said.set(Some(Err(error.to_string()))),
            }
        });
    };

    rsx! {
        form { class: "bt-account-form", onsubmit: make,
            h3 { {t!("accounts-new")} }
            label { r#for: "bt-new-username", {t!("account-username")} }
            input {
                id: "bt-new-username",
                r#type: "text",
                autocomplete: "off",
                value: "{username}",
                oninput: move |event| username.set(event.value()),
            }
            label { r#for: "bt-new-account-password", {t!("account-password")} }
            input {
                id: "bt-new-account-password",
                r#type: "password",
                autocomplete: "new-password",
                value: "{password}",
                oninput: move |event| password.set(event.value()),
            }
            label { r#for: "bt-new-email", {t!("account-email")} }
            input {
                id: "bt-new-email",
                r#type: "email",
                autocomplete: "off",
                value: "{email}",
                oninput: move |event| email.set(event.value()),
            }
            label { r#for: "bt-new-role", {t!("account-role")} }
            select {
                id: "bt-new-role",
                value: "{role}",
                onchange: move |event| role.set(event.value()),
                for offered in ROLES {
                    option { value: "{offered}", selected: role() == offered, {role_name(offered)} }
                }
            }
            p { class: "bt-account-note", {t!("session-password-length")} }
            button { r#type: "submit", class: "bt-primary", {t!("accounts-make")} }
        }
    }
}
