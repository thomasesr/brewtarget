// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/session.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Who is using this interface, and what to show when that is nobody.
//!
//! Asked of the server rather than compiled in.  The same build of this interface is served by a
//! server with accounts and by one without, so it asks `/api/auth/status` once and then either
//! offers a sign-in or does not mention accounts at all.

use dioxus::prelude::*;

use crate::client::{Client, Me};
use crate::t;

/// What is known about who is using this interface.
#[derive(Clone, PartialEq, Default)]
pub struct SessionState {
    /// Whether this server has accounts.  `false` is the standalone build, where there is one
    /// brewer and nothing to sign in to.
    pub authentication: bool,
    /// Who is signed in, if anyone.
    pub me: Option<Me>,
    /// Whether this server has no accounts yet and wants its first.
    pub setup_needed: bool,
    /// Whether a superuser has opened registration from the sign-in page.
    pub registration_open: bool,
    /// Whether the questions above have been answered yet.  Until they have, the interface shows
    /// nothing rather than flashing a sign-in at somebody who is already signed in.
    pub settled: bool,
}

impl SessionState {
    /// Whether the brewing screens may be shown.
    ///
    /// A server without accounts is always ready; one with them wants somebody signed in first.
    pub fn open(&self) -> bool {
        self.settled && (!self.authentication || self.me.is_some())
    }

    /// Whether this account may change anything.  True where there are no accounts.
    pub fn may_write(&self) -> bool {
        self.me.as_ref().map(|me| me.may_write).unwrap_or(true)
    }
}

/// The session, reachable from any component that asks for it.
#[derive(Clone, Copy)]
pub struct Session(pub Signal<SessionState>);

impl Session {
    pub fn get(&self) -> SessionState {
        (self.0)()
    }

    /// Ask the server who we are.
    ///
    /// One request when accounts are off, two when they are on and nobody is signed in.  A 401
    /// from `/auth/me` is an answer, not a failure: it means nobody.
    pub async fn refresh(mut self, client: Client) {
        let status = client.auth_status().await.ok();
        let authentication = status.map(|status| status.authentication).unwrap_or(false);
        let registration_open = status.map(|status| status.registration_open).unwrap_or(false);
        if !authentication {
            self.0.set(SessionState { authentication: false, settled: true, ..Default::default() });
            return;
        }
        let me = client.me().await.ok();
        let setup_needed = match &me {
            Some(_) => false,
            None => client.setup_needed().await.map(|state| state.needed).unwrap_or(false),
        };
        self.0.set(SessionState { authentication: true, me, setup_needed, registration_open, settled: true });
    }

    /// Record that we are somebody.
    pub fn arrived(mut self, me: Me) {
        self.0.set(SessionState {
            authentication: true,
            me: Some(me),
            setup_needed: false,
            registration_open: false,
            settled: true,
        });
    }

    /// Record that we are nobody.
    pub fn left(mut self) {
        self.0.set(SessionState {
            authentication: true,
            me: None,
            setup_needed: false,
            registration_open: false,
            settled: true,
        });
    }
}

/// Ask the server who is asking, and hand the answer to everything below.
///
/// Sits above the theme rather than inside it, because the preferences the theme reads are a
/// brewer's own and there is no brewer until this has answered.  A server with accounts would
/// otherwise be asked for them by somebody who has not signed in, and refuse -- which is correct
/// of it and a waste of two requests and a flash of error on the way to a sign-in form.
#[component]
pub fn SessionProvider(children: Element) -> Element {
    let client = use_context::<Client>();
    let session = Session(use_context_provider(|| Signal::new(SessionState::default())));

    use_future(move || {
        let client = client.clone();
        async move { session.refresh(client).await }
    });

    rsx! { {children} }
}

/// Keep the brewing screens behind the sign-in.
#[component]
pub fn SessionGate(children: Element) -> Element {
    let session = Session(use_context::<Signal<SessionState>>());
    let state = session.get();
    rsx! {
        if !state.settled {
            // Nothing, deliberately: a sign-in that appears for half a second and then vanishes
            // is worse than a moment of blank.
            div { class: "bt-settling" }
        } else if state.open() {
            {children}
        } else {
            SignIn {}
        }
    }
}

/// The sign-in screen, which is also the first-run screen.
///
/// Two forms in one, because they take the same two fields and differ only in what they mean:
/// on a server with no accounts the pair *makes* the admin, and after that it proves who you are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Mode {
    #[default]
    SignIn,
    Invite,
    Register,
}

#[component]
pub fn SignIn() -> Element {
    let client = use_context::<Client>();
    let session = Session(use_context::<Signal<SessionState>>());
    let first_run = session.get().setup_needed;
    let registration_open = session.get().registration_open;

    let mut username = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut mode = use_signal(Mode::default);
    let mut token = use_signal(String::new);
    let mut brewery = use_signal(String::new);
    let mut with_content = use_signal(|| true);
    let mut trouble = use_signal(|| Option::<String>::None);
    let mut working = use_signal(|| false);

    let submit = move |event: FormEvent| {
        // Without this the browser submits the form itself: a GET to this address with the
        // fields as query parameters, which reloads the page, cancels the request in flight --
        // and puts the password in the address bar, the history and every log along the way.
        event.prevent_default();
        if working() {
            return;
        }
        let client = client.clone();
        let (name, secret) = (username(), password());
        if name.trim().is_empty() || secret.is_empty() {
            trouble.set(Some(t!("session-both-fields")));
            return;
        }
        let wanted = mode();
        if wanted == Mode::Invite && token().trim().is_empty() {
            trouble.set(Some(t!("session-invitation-needed")));
            return;
        }
        if wanted == Mode::Register && brewery().trim().is_empty() {
            trouble.set(Some(t!("session-brewery-needed")));
            return;
        }
        working.set(true);
        trouble.set(None);
        spawn(async move {
            let outcome = match wanted {
                Mode::SignIn if first_run => client.setup(&name, &secret).await,
                Mode::SignIn => client.login(&name, &secret).await,
                Mode::Invite => client.accept_invite(&token(), &name, &secret).await,
                Mode::Register => client.register(&brewery(), &name, &secret, with_content()).await,
            };
            working.set(false);
            match outcome {
                Ok(me) => {
                    // The password is dropped the moment it has been used, so it is not sitting
                    // in a signal for the rest of the session.
                    password.set(String::new());
                    session.arrived(me);
                }
                // Whatever the server's reason, it tells everyone the same one.
                Err(error) => {
                    password.set(String::new());
                    trouble.set(Some(error.to_string()));
                }
            }
        });
    };

    rsx! {
        div { class: "bt-signin",
            form { class: "bt-signin-card", onsubmit: submit,
                img { class: "bt-signin-logo", src: "{super::icon::logo()}", alt: "" }
                h1 { {t!("nav-brewtarget")} }
                p { class: "bt-signin-lead",
                    if first_run {
                        {t!("session-first-run")}
                    } else if mode() == Mode::Register {
                        {t!("session-register-brewery")}
                    } else if mode() == Mode::Invite {
                        {t!("session-invitation-lead")}
                    } else {
                        {t!("session-welcome")}
                    }
                }
                if mode() == Mode::Register {
                    label { r#for: "bt-brewery", {t!("session-brewery-name")} }
                    input {
                        id: "bt-brewery",
                        r#type: "text",
                        value: "{brewery}",
                        oninput: move |event| brewery.set(event.value()),
                    }
                    label { r#for: "bt-brewery-content", {t!("session-brewery-content")} }
                    select {
                        id: "bt-brewery-content",
                        value: if with_content() { "shipped" } else { "blank" },
                        onchange: move |event| with_content.set(event.value() == "shipped"),
                        option { value: "shipped", {t!("session-brewery-shipped")} }
                        option { value: "blank", {t!("session-brewery-blank")} }
                    }
                }
                if mode() == Mode::Invite {
                    label { r#for: "bt-invitation", {t!("session-invitation-token")} }
                    input {
                        id: "bt-invitation",
                        r#type: "text",
                        autocomplete: "off",
                        value: "{token}",
                        oninput: move |event| token.set(event.value()),
                    }
                }
                label { r#for: "bt-username", {t!("session-username")} }
                input {
                    id: "bt-username",
                    r#type: "text",
                    autocomplete: "username",
                    autofocus: true,
                    value: "{username}",
                    oninput: move |event| username.set(event.value()),
                }
                label { r#for: "bt-password", {t!("session-password")} }
                input {
                    id: "bt-password",
                    r#type: "password",
                    autocomplete: if first_run { "new-password" } else { "current-password" },
                    value: "{password}",
                    oninput: move |event| password.set(event.value()),
                }
                if first_run || mode() != Mode::SignIn {
                    p { class: "bt-signin-note", {t!("session-password-length")} }
                }
                if let Some(why) = trouble() {
                    p { class: "bt-signin-trouble", role: "alert", "{why}" }
                }
                button { r#type: "submit", class: "bt-primary", disabled: working(),
                    if first_run {
                        {t!("session-create-admin")}
                    } else if mode() == Mode::Register {
                        {t!("session-create-brewery")}
                    } else if mode() == Mode::Invite {
                        {t!("session-accept-invitation")}
                    } else {
                        {t!("session-sign-in")}
                    }
                }
                if !first_run {
                    div { class: "bt-signin-other",
                        if mode() != Mode::SignIn {
                            button { r#type: "button", class: "bt-link",
                                onclick: move |_| { trouble.set(None); mode.set(Mode::SignIn); },
                                {t!("session-back-to-sign-in")}
                            }
                        } else {
                            button { r#type: "button", class: "bt-link",
                                onclick: move |_| { trouble.set(None); mode.set(Mode::Invite); },
                                {t!("session-have-invitation")}
                            }
                            if registration_open {
                                button { r#type: "button", class: "bt-link",
                                    onclick: move |_| { trouble.set(None); mode.set(Mode::Register); },
                                    {t!("session-register-brewery-link")}
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Sign out, and show the sign-in again.
///
/// Used by both themes' menus.  The server is told first: a cookie forgotten only by the browser
/// is a session still open on the server.
pub fn sign_out(client: Client, session: Session) {
    spawn(async move {
        // Whether or not the server answered, this browser is done with the session: a failed
        // logout is a network that is down, and staying signed in because of it would be the
        // wrong way round.
        let _ = client.logout().await;
        session.left();
    });
}
