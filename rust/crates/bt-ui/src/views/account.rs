// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/account.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! The account screen: who you are signed in as, and the two things you may change about it.
//!
//! The username is shown and not editable. It is what the audit log's older rows name, and
//! renaming it would quietly rewrite who did what -- so the server does not offer it either, and
//! this screen says so rather than presenting a box that would be refused.

use dioxus::prelude::*;

use super::session::{Session, SessionState, sign_out};
use crate::client::Client;
use crate::t;

#[component]
pub fn Account() -> Element {
    let session = Session(use_context::<Signal<SessionState>>());
    let state = session.get();

    let Some(me) = state.me.clone() else {
        // A server without accounts has no account screen to show.  Reached only by typing the
        // address, so it is a sentence rather than an error.
        return rsx! {
            section { class: "bt-screen",
                h2 { {t!("account-title")} }
                p { {t!("account-none")} }
            }
        };
    };

    rsx! {
        section { class: "bt-screen bt-account",
            h2 { {t!("account-title")} }

            dl { class: "bt-account-facts",
                dt { {t!("account-username")} }
                dd { "{me.username}" }
                dt { {t!("account-role")} }
                dd { {role_name(&me.role)} }
            }
            p { class: "bt-account-note", {t!("account-username-fixed")} }

            Picture { me: me.clone() }
            Details { me: me.clone() }
            Password {}

            div { class: "bt-account-leave",
                SignOutButton { class: "bt-secondary".to_owned() }
            }
        }
    }
}

/// The word for a role, in the brewer's language.
fn role_name(role: &str) -> String {
    match role {
        "admin" => t!("account-role-admin"),
        "viewer" => t!("account-role-viewer"),
        _ => t!("account-role-user"),
    }
}

/// A button that signs out, for the account screen and for either theme's menu.
#[component]
pub fn SignOutButton(class: String) -> Element {
    let client = use_context::<Client>();
    let session = Session(use_context::<Signal<SessionState>>());
    rsx! {
        button {
            r#type: "button",
            class: "{class}",
            onclick: move |_| sign_out(client.clone(), session),
            {t!("account-sign-out")}
        }
    }
}

/// The name shown on screen, and the address kept against the account.
///
/// Takes the account rather than reading it back out of the session: this form cannot be drawn
/// without one, and a component that takes what it needs has no case left to panic in.
#[component]
fn Details(me: crate::client::Me) -> Element {
    let client = use_context::<Client>();
    let session = Session(use_context::<Signal<SessionState>>());

    let mut display_name = use_signal(|| me.display_name.clone());
    let mut email = use_signal(|| me.email.clone().unwrap_or_default());
    let mut said = use_signal(|| Option::<Result<String, String>>::None);

    let save = move |event: FormEvent| {
        event.prevent_default();
        let client = client.clone();
        let (name, address) = (display_name(), email());
        spawn(async move {
            match client.amend_me(&name, &address).await {
                Ok(me) => {
                    session.arrived(me);
                    said.set(Some(Ok(t!("account-saved"))));
                }
                Err(error) => said.set(Some(Err(error.to_string()))),
            }
        });
    };

    rsx! {
        form { class: "bt-account-form", onsubmit: save,
            h3 { {t!("account-details")} }
            label { r#for: "bt-display-name", {t!("account-display-name")} }
            input {
                id: "bt-display-name",
                r#type: "text",
                value: "{display_name}",
                oninput: move |event| display_name.set(event.value()),
            }
            label { r#for: "bt-email", {t!("account-email")} }
            input {
                id: "bt-email",
                r#type: "email",
                autocomplete: "email",
                value: "{email}",
                oninput: move |event| email.set(event.value()),
            }
            p { class: "bt-account-note", {t!("account-email-optional")} }
            Said { said: said() }
            button { r#type: "submit", class: "bt-primary", {t!("common-save")} }
        }
    }
}

/// Changing one's own password, which ends every other session this account has.
#[component]
fn Password() -> Element {
    let client = use_context::<Client>();
    let session = Session(use_context::<Signal<SessionState>>());

    let mut current = use_signal(String::new);
    let mut fresh = use_signal(String::new);
    let mut again = use_signal(String::new);
    let mut said = use_signal(|| Option::<Result<String, String>>::None);

    let save = move |event: FormEvent| {
        event.prevent_default();
        let client = client.clone();
        let (old, new, repeated) = (current(), fresh(), again());
        if new != repeated {
            said.set(Some(Err(t!("account-passwords-differ"))));
            return;
        }
        spawn(async move {
            let outcome = client.change_password(&old, &new).await;
            // Whatever happened, the three boxes are emptied: a password left in a field is a
            // password on the screen of whoever sits down next.
            current.set(String::new());
            fresh.set(String::new());
            again.set(String::new());
            match outcome {
                Ok(()) => {
                    said.set(Some(Ok(t!("account-password-changed"))));
                    // The session that asked carries on, but who we are is worth re-reading: the
                    // server may have changed more than the password.
                    let _ = session;
                }
                Err(error) => said.set(Some(Err(error.to_string()))),
            }
        });
    };

    rsx! {
        form { class: "bt-account-form", onsubmit: save,
            h3 { {t!("account-password")} }
            label { r#for: "bt-current-password", {t!("account-current-password")} }
            input {
                id: "bt-current-password",
                r#type: "password",
                autocomplete: "current-password",
                value: "{current}",
                oninput: move |event| current.set(event.value()),
            }
            label { r#for: "bt-new-password", {t!("account-new-password")} }
            input {
                id: "bt-new-password",
                r#type: "password",
                autocomplete: "new-password",
                value: "{fresh}",
                oninput: move |event| fresh.set(event.value()),
            }
            label { r#for: "bt-new-password-again", {t!("account-new-password-again")} }
            input {
                id: "bt-new-password-again",
                r#type: "password",
                autocomplete: "new-password",
                value: "{again}",
                oninput: move |event| again.set(event.value()),
            }
            p { class: "bt-account-note", {t!("account-password-ends-others")} }
            Said { said: said() }
            button { r#type: "submit", class: "bt-primary", {t!("account-change-password")} }
        }
    }
}

/// What came of the last attempt, said once and in the right colour.
///
/// Shared with the admin screen, which has the same two outcomes to report.
#[component]
pub fn Said(said: Option<Result<String, String>>) -> Element {
    rsx! {
        match said {
            Some(Ok(word)) => rsx! { p { class: "bt-account-said", role: "status", "{word}" } },
            Some(Err(why)) => rsx! { p { class: "bt-account-trouble", role: "alert", "{why}" } },
            None => rsx! {},
        }
    }
}

/// The picture, and the two things that can be done to it.
///
/// What is shown is fetched by the browser from its own address rather than carried in the
/// account's JSON: it is a picture, and a browser is better at fetching those than we are. The
/// counter on the end of the address is what makes a new one appear at once -- the server says
/// `no-cache`, so the browser does ask, but asking the same address twice in a second is a
/// revalidation the counter saves.
#[component]
fn Picture(me: crate::client::Me) -> Element {
    let client = use_context::<Client>();
    let session = Session(use_context::<Signal<SessionState>>());
    let mut version = use_signal(|| 0u32);
    let mut said = use_signal(|| Option::<Result<String, String>>::None);
    let mut busy = use_signal(|| false);

    let has = session.get().me.map(|me| me.has_avatar).unwrap_or(me.has_avatar);
    let source = format!("{}?v={}", client.avatar_url(me.id), version());

    let chosen = {
        let client = client.clone();
        move |event: Event<FormData>| {
            let client = client.clone();
            let Some(file) = event.files().first().cloned() else { return };

            // Checked here rather than left to the server, because of how the server's refusal
            // arrives: it answers on the `Content-Length` and closes, and a browser still
            // uploading reports that as the connection going away rather than as a refusal.
            // "could not reach the server" is a poor way to say "that picture is too big".
            if file.size() > LARGEST_UPLOAD {
                said.set(Some(Err(t!("account-picture-too-big", most = megabytes(LARGEST_UPLOAD)))));
                return;
            }

            busy.set(true);
            said.set(None);
            spawn(async move {
                // The browser's idea of the type is passed on as a hint; the server reads the
                // bytes themselves to find out what they are, so being wrong here costs nothing
                // but a clearer refusal.
                let kind = file.content_type().unwrap_or_else(|| kind_of(&file.name()).to_owned());
                let outcome = match file.read_bytes().await {
                    Ok(bytes) => client.set_avatar(bytes.to_vec(), &kind).await.map(|_| ()),
                    Err(_) => Err(crate::ApiError::Unreadable(t!("account-picture-unreadable"))),
                };
                busy.set(false);
                match outcome {
                    Ok(()) => {
                        said.set(Some(Ok(t!("account-picture-changed"))));
                        version += 1;
                        // So the header and every other screen see it too.
                        if let Ok(me) = client.me().await {
                            session.arrived(me);
                        }
                    }
                    Err(error) => said.set(Some(Err(error.to_string()))),
                }
            });
        }
    };

    rsx! {
        div { class: "bt-account-picture",
            if has {
                img { class: "bt-avatar bt-avatar-large", src: "{source}", alt: t!("account-picture") }
            } else {
                span { class: "bt-avatar bt-avatar-large bt-avatar-initial", aria_hidden: "true",
                    {initial(&me.display_name)}
                }
            }
            div { class: "bt-account-picture-doing",
                h3 { {t!("account-picture")} }
                p { class: "bt-account-note", {t!("account-picture-note")} }
                input {
                    r#type: "file",
                    accept: "image/png,image/jpeg,image/webp",
                    disabled: busy(),
                    onchange: chosen,
                }
                if has {
                    button {
                        r#type: "button",
                        class: "bt-secondary",
                        disabled: busy(),
                        onclick: {
                            let client = client.clone();
                            move |_| {
                                let client = client.clone();
                                spawn(async move {
                                    match client.clear_avatar().await {
                                        Ok(()) => {
                                            said.set(Some(Ok(t!("account-picture-removed"))));
                                            version += 1;
                                            if let Ok(me) = client.me().await {
                                                session.arrived(me);
                                            }
                                        }
                                        Err(error) => said.set(Some(Err(error.to_string()))),
                                    }
                                });
                            }
                        },
                        {t!("account-picture-remove")}
                    }
                }
                Said { said: said() }
            }
        }
    }
}

/// The largest picture the server will take.  Kept in step with `bt_api::avatar::LARGEST_UPLOAD`
/// by hand, because `bt-ui` builds for a browser and cannot depend on `bt-api` to be told.
const LARGEST_UPLOAD: u64 = 10 * 1024 * 1024;

/// A size in whole megabytes, for saying how big is too big.
fn megabytes(bytes: u64) -> String {
    (bytes / (1024 * 1024)).to_string()
}

/// A guess at the kind of file from its name, as a hint for the server.
///
/// The server reads the bytes to find out what they really are, so being wrong here costs
/// nothing but a clearer refusal.
fn kind_of(name: &str) -> &'static str {
    let lower = name.to_lowercase();
    if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else {
        "image/jpeg"
    }
}

/// The letter to show when there is no picture.
pub fn initial(name: &str) -> String {
    name.chars().next().map(|first| first.to_uppercase().to_string()).unwrap_or_else(|| "?".to_owned())
}
