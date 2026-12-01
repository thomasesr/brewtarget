// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-auth/src/schema.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! The auth store's own tables, and its own migration chain.
//!
//! Nothing here is generated from `src/`, because none of it is a port: the desktop application
//! had no accounts.  It is hand-written for the three backends, and it is deliberately *not* in
//! `bt-schema` -- that crate renders the frozen Brewtarget schema, and the guarantee that a
//! brewing database contains exactly the 39 ported tables is one these five would break.
//!
//! There is no namespace parameter.  The auth store is reached by its own URL (`BT_AUTH_DB_URL`),
//! so on PostgreSQL the `search_path` and on MariaDB the default database are settled at connect
//! time, which is the same rule Appendix B states for tenants: a namespace is chosen when a
//! connection is opened and never with a `SET` afterwards.

use bt_schema::Dialect;

/// The column types one dialect spells differently from the others.
struct Types {
    /// A surrogate primary key that numbers itself.
    id: &'static str,
    /// A reference to one of those.
    id_ref: &'static str,
    /// Short text that is indexed or unique.  MariaDB cannot put a `UNIQUE` on `TEXT` without a
    /// prefix length, so everything we look up by is a bounded `VARCHAR`.
    key_text: &'static str,
    /// Text nothing is looked up by.
    text: &'static str,
    /// An image.
    bytes: &'static str,
    /// A moment, as milliseconds since the epoch, UTC.  SQLite has no timestamp type and the
    /// other two disagree about time zones, so the integer is the portable answer and the only
    /// one that compares correctly on all three.
    epoch: &'static str,
    int: &'static str,
}

fn types(dialect: Dialect) -> Types {
    match dialect {
        Dialect::Sqlite => Types {
            id: "INTEGER PRIMARY KEY AUTOINCREMENT",
            id_ref: "INTEGER",
            key_text: "TEXT",
            text: "TEXT",
            bytes: "BLOB",
            epoch: "INTEGER",
            int: "INTEGER",
        },
        Dialect::Postgresql => Types {
            id: "BIGSERIAL PRIMARY KEY",
            id_ref: "BIGINT",
            key_text: "VARCHAR(255)",
            text: "TEXT",
            bytes: "BYTEA",
            epoch: "BIGINT",
            int: "INTEGER",
        },
        Dialect::Mariadb => Types {
            id: "BIGINT AUTO_INCREMENT PRIMARY KEY",
            id_ref: "BIGINT",
            key_text: "VARCHAR(255)",
            text: "TEXT",
            bytes: "LONGBLOB",
            epoch: "BIGINT",
            int: "INT",
        },
    }
}

/// The version this crate's tables are at.
pub const LATEST_VERSION: u32 = 1;

/// Every statement that brings an empty database up to `version`, in order.
pub fn migration(dialect: Dialect, version: u32) -> Vec<String> {
    match version {
        1 => version_1(dialect),
        _ => Vec::new(),
    }
}

fn version_1(dialect: Dialect) -> Vec<String> {
    let t = types(dialect);
    let (id, r, k, text, bytes, at, int) = (t.id, t.id_ref, t.key_text, t.text, t.bytes, t.epoch, t.int);
    vec![
        format!(
            "CREATE TABLE auth_schema_version (
   version {int} NOT NULL
)"
        ),
        format!("INSERT INTO auth_schema_version (version) VALUES (0)"),
        // `username` and `email` are kept as the brewer typed them, for display.  What a login
        // matches, and what uniqueness is enforced on, is the folded key beside each.
        format!(
            "CREATE TABLE account (
   id                  {id},
   username            {k} NOT NULL,
   username_key        {k} NOT NULL UNIQUE,
   email               {k},
   email_key           {k} UNIQUE,
   display_name        {k} NOT NULL,
   password_hash       {text} NOT NULL,
   role                {k} NOT NULL CHECK (role IN ('admin', 'user', 'viewer')),
   status              {k} NOT NULL CHECK (status IN ('active', 'disabled')),
   created_at          {at} NOT NULL,
   updated_at          {at} NOT NULL,
   password_changed_at {at} NOT NULL,
   last_login_at       {at}
)"
        ),
        // Its own table because `account` is read on every authenticated request, and an image in
        // that row would be dragged through every session lookup.
        format!(
            "CREATE TABLE account_avatar (
   account_id   {r} PRIMARY KEY REFERENCES account (id) ON DELETE CASCADE,
   bytes        {bytes} NOT NULL,
   content_type {k} NOT NULL,
   sha256       {k} NOT NULL,
   width        {int} NOT NULL,
   height       {int} NOT NULL,
   byte_len     {int} NOT NULL,
   updated_at   {at} NOT NULL
)"
        ),
        // The cookie carries the token; this holds only its SHA-256, so what is stored cannot be
        // replayed and revocation is a delete.
        format!(
            "CREATE TABLE session (
   id           {id},
   token_sha256 {k} NOT NULL UNIQUE,
   account_id   {r} NOT NULL REFERENCES account (id) ON DELETE CASCADE,
   created_at   {at} NOT NULL,
   last_seen_at {at} NOT NULL,
   expires_at   {at} NOT NULL,
   ip           {k},
   user_agent   {k}
)"
        ),
        format!("CREATE INDEX session_account ON session (account_id)"),
        format!("CREATE INDEX session_expiry ON session (expires_at)"),
        // Rate limiting and lockout only.  Hot, tiny, and pruned in minutes -- which is why it is
        // not merged into `audit_event`, where a row is kept for a year.  `username_key` is
        // nullable because a login attempt need not name an account that exists.
        format!(
            "CREATE TABLE login_attempt (
   id           {id},
   at           {at} NOT NULL,
   username_key {k},
   ip           {k},
   successful   {int} NOT NULL
)"
        ),
        format!("CREATE INDEX login_attempt_account ON login_attempt (username_key, at)"),
        format!("CREATE INDEX login_attempt_source ON login_attempt (ip, at)"),
        // Append-only, and append-only by grant rather than by good intentions: the runtime role
        // gets INSERT and SELECT here and nothing else, and the pruner runs as the provisioning
        // role.  `actor_id` is nullable so that deleting an account leaves the record of what was
        // done -- `actor_label` keeps it readable afterwards.
        format!(
            "CREATE TABLE audit_event (
   id          {id},
   at          {at} NOT NULL,
   actor_id    {r} REFERENCES account (id) ON DELETE SET NULL,
   actor_label {k},
   action      {k} NOT NULL,
   outcome     {k} NOT NULL CHECK (outcome IN ('ok', 'denied', 'error')),
   ip          {k},
   user_agent  {k},
   session_ref {k},
   target_type {k},
   target_id   {k},
   detail      {text}
)"
        ),
        format!("CREATE INDEX audit_event_time ON audit_event (at)"),
        format!("CREATE INDEX audit_event_actor ON audit_event (actor_id, at)"),
        format!("CREATE INDEX audit_event_action ON audit_event (action, at)"),
    ]
}
