// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/audit.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! The record of what was done, for an admin to read.
//!
//! Paged by the id of the last row already shown rather than by how far in it is, because the
//! log is written to while it is being read and counting from the start would show some rows
//! twice and skip others.

use dioxus::prelude::*;

use super::session::{Session, SessionState};
use crate::client::{AuditRecord, Client, Me};
use crate::t;

/// How many rows to ask for at a time.
const PAGE: i64 = 50;

#[component]
pub fn Audit() -> Element {
    let client = use_context::<Client>();
    let session = Session(use_context::<Signal<SessionState>>());
    let rows = use_signal(Vec::<AuditRecord>::new);
    let next = use_signal(|| Option::<i64>::None);
    let more = use_signal(|| true);
    let trouble = use_signal(|| Option::<String>::None);
    let busy = use_signal(|| false);

    let admin = session.get().me.as_ref().map(Me::is_admin).unwrap_or(false);

    // A free function rather than a closure: this is wanted in two places -- once when the
    // screen opens and again on the button -- and a closure that owns the client can only be
    // moved into one of them.  Signals are `Copy`, so they go along.
    async fn load(
        client: Client,
        before: Option<i64>,
        mut rows: Signal<Vec<AuditRecord>>,
        mut next: Signal<Option<i64>>,
        mut more: Signal<bool>,
        mut trouble: Signal<Option<String>>,
        mut busy: Signal<bool>,
    ) {
        busy.set(true);
        let page = client.audit(before, PAGE).await;
        busy.set(false);
        match page {
            Ok(page) => {
                more.set(page.next.is_some());
                next.set(page.next);
                rows.write().extend(page.events);
            }
            Err(error) => trouble.set(Some(error.to_string())),
        }
    }

    use_future({
        let client = client.clone();
        move || {
            let client = client.clone();
            async move {
                if admin {
                    load(client, None, rows, next, more, trouble, busy).await;
                }
            }
        }
    });

    if !admin {
        return rsx! {
            section { class: "bt-screen",
                h2 { {t!("audit-title")} }
                p { {t!("accounts-admins-only")} }
            }
        };
    }

    rsx! {
        section { class: "bt-screen bt-audit",
            h2 { {t!("audit-title")} }
            p { class: "bt-account-note", {t!("audit-lead")} }

            if let Some(why) = trouble() {
                p { class: "bt-account-trouble", role: "alert", "{why}" }
            }

            table { class: "bt-table",
                thead {
                    tr {
                        th { {t!("audit-when")} }
                        th { {t!("audit-who")} }
                        th { {t!("audit-what")} }
                        th { {t!("audit-outcome")} }
                        th { {t!("audit-where-from")} }
                    }
                }
                tbody {
                    for row in rows() {
                        tr { key: "{row.id}",
                            td { {when(row.at)} }
                            td { {row.actor_label.clone().unwrap_or_else(|| t!("audit-nobody"))} }
                            td { {action_name(&row.action)} }
                            td { class: if row.outcome == "ok" { "" } else { "bt-audit-refused" }, {outcome_name(&row.outcome)} }
                            td { {row.ip.clone().unwrap_or_default()} }
                        }
                    }
                }
            }

            if rows().is_empty() && !busy() {
                p { {t!("audit-nothing")} }
            }
            if more() {
                button {
                    r#type: "button",
                    class: "bt-secondary",
                    disabled: busy(),
                    onclick: {
                        let client = client.clone();
                        move |_| {
                            let client = client.clone();
                            let from = next();
                            spawn(load(client, from, rows, next, more, trouble, busy));
                        }
                    },
                    {t!("audit-more")}
                }
            }
        }
    }
}

/// A moment, in whatever the browser thinks local time is.
///
/// The server records UTC milliseconds; what a brewer wants to read is when it was where they
/// are.
fn when(at: i64) -> String {
    super::format::moment(at)
}

/// The words for an action, in the brewer's language.
///
/// Anything this does not know is shown as the server spelled it, which is better than hiding a
/// row because its name is new.
fn action_name(action: &str) -> String {
    match action {
        "login" => t!("audit-action-login"),
        "login_failed" => t!("audit-action-login-failed"),
        "logout" => t!("audit-action-logout"),
        "lockout" => t!("audit-action-lockout"),
        "account_created" => t!("audit-action-account-created"),
        "account_disabled" => t!("audit-action-account-disabled"),
        "account_deleted" => t!("audit-action-account-deleted"),
        "password_changed" => t!("audit-action-password-changed"),
        "password_reset" => t!("audit-action-password-reset"),
        "role_changed" => t!("audit-action-role-changed"),
        other => other.to_owned(),
    }
}

fn outcome_name(outcome: &str) -> String {
    match outcome {
        "denied" => t!("audit-outcome-denied"),
        "error" => t!("audit-outcome-error"),
        _ => t!("audit-outcome-ok"),
    }
}
