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
pub const LATEST_VERSION: u32 = 4;

/// Every statement that brings an empty database up to `version`, in order.
pub fn migration(dialect: Dialect, version: u32) -> Vec<String> {
    match version {
        1 => version_1(dialect),
        2 => version_2(dialect),
        3 => version_3(dialect),
        4 => version_4(dialect),
        _ => Vec::new(),
    }
}

/// Per-user preferences as one JSON document (`bt_auth`; not `preferences.json`; not brewing).
fn version_4(dialect: Dialect) -> Vec<String> {
    let t = types(dialect);
    let (r, text, at) = (t.id_ref, t.text, t.epoch);
    vec![format!(
        "CREATE TABLE preference (
   user_id    {r} NOT NULL PRIMARY KEY REFERENCES account (id) ON DELETE CASCADE,
   settings   {text} NOT NULL,
   updated_at {at} NOT NULL
)"
    )]
}

/// Per-user database role name (PLAN.md Appendix B *Per-user database roles*).
///
/// Server-generated, safe-validated, **never derived from username**, and **not secret** — no
/// database password is stored; the role connects without a password under `pg_hba` trust.  The
/// name is interpolated into DDL (`CREATE ROLE`, `GRANT`, `OWNER TO`, connection `user=`) and so
/// is constrained. Nullable because SQLite has no database roles and no-auth builds have none.
fn version_3(dialect: Dialect) -> Vec<String> {
    let k = types(dialect).key_text;
    vec![format!("ALTER TABLE account ADD COLUMN db_role {k}")]
}

/// Breweries, and the two things an account gains by belonging to one.
///
/// `superuser` is a column of its own rather than a fourth value in `role`, and that is worth
/// saying why. They are two different questions: `role` is what somebody may do *in their
/// brewery*, and `superuser` is whether they may administer *the server*. A single column would
/// have to answer both at once, and then the person who runs the server would have no role in
/// their own brewery -- or would stop being able to administer it to become a brewer in it.
/// They are orthogonal, so they are two columns.
///
/// It also happens to avoid rebuilding `account` on SQLite to widen a `CHECK`, with three
/// foreign keys pointing at it. That is a convenience rather than the reason.
fn version_2(dialect: Dialect) -> Vec<String> {
    let t = types(dialect);
    let (id, r, k, at, int) = (t.id, t.id_ref, t.key_text, t.epoch, t.int);
    let mut out = vec![
        format!(
            "CREATE TABLE brewery (
   id             {id},
   name           {k} NOT NULL,
   slug           {k} NOT NULL,
   namespace      {k} NOT NULL UNIQUE,
   backend        {k} NOT NULL CHECK (backend IN ('sqlite', 'postgres', 'mariadb')),
   status         {k} NOT NULL CHECK (status IN ('provisioning', 'ready', 'failed', 'deleting')),
   schema_version {int} NOT NULL,
   created_at     {at} NOT NULL,
   updated_at     {at} NOT NULL
)"
        ),
        // Nullable, because an account is made before its brewery exists in one case that
        // matters: the first one, where the brewery is made for it.
    ];
    // Inline `REFERENCES` is enforced inside CREATE TABLE everywhere, but on MariaDB a
    // `REFERENCES` clause on `ALTER TABLE ... ADD COLUMN` is accepted and silently ignored;
    // so MariaDB adds the foreign key as a named constraint afterwards instead.
    match dialect {
        Dialect::Mariadb => {
            out.push(format!("ALTER TABLE account ADD COLUMN brewery_id {r}"));
            out.push("ALTER TABLE account ADD CONSTRAINT account_brewery_fk FOREIGN KEY (brewery_id) REFERENCES brewery (id)".to_owned());
        }
        _ => out.push(format!("ALTER TABLE account ADD COLUMN brewery_id {r} REFERENCES brewery (id)")),
    }
    out.extend([
        format!("ALTER TABLE account ADD COLUMN superuser {int} NOT NULL DEFAULT 0"),
        "CREATE INDEX account_brewery ON account (brewery_id)".to_owned(),
        // What a brewery is invited into, and what an invitation is.  Here rather than in a
        // later version because the table it points at is made in this one.
        format!(
            "CREATE TABLE invite (
   id           {id},
   token_sha256 {k} NOT NULL UNIQUE,
   brewery_id   {r} NOT NULL REFERENCES brewery (id) ON DELETE CASCADE,
   role         {k} NOT NULL CHECK (role IN ('admin', 'user', 'viewer')),
   created_by   {r} REFERENCES account (id) ON DELETE SET NULL,
   label        {k},
   created_at   {at} NOT NULL,
   expires_at   {at} NOT NULL,
   accepted_at  {at},
   accepted_by  {r} REFERENCES account (id) ON DELETE SET NULL
)"
        ),
        "CREATE INDEX invite_brewery ON invite (brewery_id)".to_owned(),
        // What a superuser may change about the server, as opposed to what a deployment
        // declares.  One row per thing, so adding a second needs no migration.
        format!(
            "CREATE TABLE setting (
   name       {k} NOT NULL PRIMARY KEY,
   value      {k} NOT NULL,
   updated_at {at} NOT NULL
)"
        ),
    ]);
    out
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

#[cfg(test)]
mod tests {
    //! What the database itself enforces, as opposed to what this crate remembers to check.
    //!
    //! These live in here rather than in `tests/` because probing a `UNIQUE` or a `CHECK` means
    //! issuing SQL directly, and the pool that takes it is deliberately not reachable from
    //! outside the crate -- see [`crate::AuthStore::store`].

    use bt_store::{Store, dispatch};

    use super::LATEST_VERSION;
    use crate::AuthStore;

    async fn fresh(label: &str) -> AuthStore {
        let path = std::env::temp_dir().join(format!("bt-auth-ddl-{label}.sqlite"));
        let _ = std::fs::remove_file(&path);
        std::fs::File::create(&path).expect("create database file");
        let auth = AuthStore::connect(&format!("sqlite://{}", path.display())).await.expect("connect");
        assert_eq!(auth.prepare().await.expect("prepare"), LATEST_VERSION);
        auth
    }

    async fn try_execute(auth: &AuthStore, sql: &str) -> Result<(), sqlx::Error> {
        let store = auth.store();
        dispatch!(store, |pool| { sqlx::query(sql).execute(pool).await.map(|_| ()) })
    }

    fn insert_account(username: &str, email: &str) -> String {
        let email = if email.is_empty() { "NULL, NULL".to_owned() } else { format!("'{email}', '{email}'") };
        format!(
            "INSERT INTO account
                (username, username_key, email, email_key, display_name, password_hash,
                 role, status, created_at, updated_at, password_changed_at)
             VALUES ('{username}', '{}', {email}, 'x', 'hash', 'user', 'active', 0, 0, 0)",
            username.to_lowercase()
        )
    }

    #[tokio::test]
    async fn creates_its_tables_once() {
        let auth = fresh("once").await;
        // Running it again must be a no-op rather than a second attempt at `CREATE TABLE`.
        assert_eq!(auth.prepare().await.expect("prepare again"), LATEST_VERSION);
        for table in ["account", "account_avatar", "session", "login_attempt", "audit_event"] {
            try_execute(&auth, &format!("SELECT * FROM {table}"))
                .await
                .unwrap_or_else(|error| panic!("{table}: {error}"));
        }
    }

    #[tokio::test]
    async fn a_username_is_unique_however_it_was_typed() {
        let auth = fresh("unique").await;
        try_execute(&auth, &insert_account("Tom", "")).await.expect("first account");
        // The same name in another case folds to the same key, and the key is what is unique.
        try_execute(&auth, &insert_account("tom", "")).await.expect_err("second account");
    }

    #[tokio::test]
    async fn an_account_need_not_have_an_email() {
        let auth = fresh("email").await;
        try_execute(&auth, &insert_account("ann", "")).await.expect("first");
        // Two accounts with no address do not collide: NULL is not equal to NULL.
        try_execute(&auth, &insert_account("bob", "")).await.expect("second");
        try_execute(&auth, &insert_account("cat", "cat@example.com")).await.expect("third");
        try_execute(&auth, &insert_account("dan", "cat@example.com")).await.expect_err("same address");
    }

    #[tokio::test]
    async fn only_the_three_roles_are_allowed() {
        let auth = fresh("roles").await;
        let invented = insert_account("eve", "").replace("'user', 'active'", "'root', 'active'");
        try_execute(&auth, &invented).await.expect_err("an invented role");
        let invented = insert_account("eve", "").replace("'user', 'active'", "'user', 'asleep'");
        try_execute(&auth, &invented).await.expect_err("an invented status");
    }

    #[tokio::test]
    async fn deleting_an_account_keeps_what_it_did() {
        let auth = fresh("audit").await;
        try_execute(&auth, &insert_account("fay", "")).await.expect("account");
        try_execute(
            &auth,
            "INSERT INTO audit_event (at, actor_id, actor_label, action, outcome)
             VALUES (1, 1, 'fay', 'login', 'ok')",
        )
        .await
        .expect("audit row");
        try_execute(
            &auth,
            "INSERT INTO session (token_sha256, account_id, created_at, last_seen_at, expires_at)
             VALUES ('abc', 1, 0, 0, 1)",
        )
        .await
        .expect("session");

        try_execute(&auth, "DELETE FROM account WHERE id = 1").await.expect("delete the account");

        let store = auth.store();
        let (sessions,): (i64,) =
            dispatch!(store, |pool| { sqlx::query_as("SELECT COUNT(*) FROM session").fetch_one(pool).await })
                .expect("count sessions");
        assert_eq!(sessions, 0, "sessions go with the account");

        let (label, actor): (String, Option<i64>) = dispatch!(store, |pool| {
            sqlx::query_as("SELECT actor_label, actor_id FROM audit_event").fetch_one(pool).await
        })
        .expect("the audit row survives");
        assert_eq!(label, "fay", "and is still readable");
        assert_eq!(actor, None, "with the account it named forgotten");
    }

    #[tokio::test]
    async fn refuses_to_make_itself_at_home_in_a_brewing_database() {
        // One process holds both handles, so the type system is the first line and this is the
        // second: auth tables beside the 39 ported ones would end the guarantee that a brewing
        // database still opens in the C++ desktop application.
        let path = std::env::temp_dir().join("bt-auth-ddl-brewing.sqlite");
        let _ = std::fs::remove_file(&path);
        std::fs::File::create(&path).expect("create database file");
        let url = format!("sqlite://{}", path.display());
        let brewing = Store::connect(&url).await.expect("connect");
        brewing.prepare(&bt_schema::Namespace::Default).await.expect("the brewing schema");

        let auth = AuthStore::connect(&url).await.expect("connect");
        let refused = auth.prepare().await;
        assert!(matches!(refused, Err(crate::AuthError::Invalid(_))), "{refused:?}");

        // And left nothing behind.
        let store = auth.store();
        let made = dispatch!(store, |pool| {
            sqlx::query_as::<_, (i64,)>("SELECT COUNT(*) FROM account").fetch_one(pool).await
        });
        assert!(made.is_err(), "no account table was created");
    }
}
