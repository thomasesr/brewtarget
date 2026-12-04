// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-auth/src/accounts.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Accounts: who may log in, and as what.

use bt_store::dispatch;
use serde::{Deserialize, Serialize};

use crate::password::Secret;
use crate::{AuthError, AuthStore, identity, now_ms, password};

/// What an account may do.
///
/// A column rather than an `is_admin` flag, because there are three of these and a flag only
/// holds two.  Enforced on the server on every route: a hidden button is an affordance, never an
/// access control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Manages accounts and server settings.  Not, by itself, able to read another brewer's
    /// library -- that takes an audited export (`PLAN.md` Appendix A).
    Admin,
    /// Full control of their own library.
    User,
    /// Reads their own library and is refused by every write route.
    Viewer,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Admin => "admin",
            Role::User => "user",
            Role::Viewer => "viewer",
        }
    }

    pub fn parse(value: &str) -> Result<Self, AuthError> {
        match value {
            "admin" => Ok(Role::Admin),
            "user" => Ok(Role::User),
            "viewer" => Ok(Role::Viewer),
            other => Err(AuthError::Invalid(format!("{other:?} is not a role"))),
        }
    }

    /// Whether this role may change anything at all.
    pub fn may_write(self) -> bool {
        matches!(self, Role::Admin | Role::User)
    }
}

/// Whether an account may be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Active,
    /// Kept, but refused at the door.  The first step of deleting an account, and what a lockout
    /// an admin applies by hand looks like.
    Disabled,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Active => "active",
            Status::Disabled => "disabled",
        }
    }

    pub fn parse(value: &str) -> Result<Self, AuthError> {
        match value {
            "active" => Ok(Status::Active),
            "disabled" => Ok(Status::Disabled),
            other => Err(AuthError::Invalid(format!("{other:?} is not an account status"))),
        }
    }
}

/// A row of `account`, hash and all.
///
/// Crate-private: the hash leaves this module only to be verified against, never to be returned.
#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct AccountRow {
    pub id: i64,
    pub username: String,
    pub email: Option<String>,
    pub display_name: String,
    pub password_hash: String,
    pub role: String,
    pub status: String,
    pub created_at: i64,
    pub last_login_at: Option<i64>,
    /// Which brewery this account belongs to.
    pub brewery_id: Option<i64>,
    /// An integer because the three backends disagree about booleans, and this column is
    /// written as one on all of them.  `i32`, because the column is `INTEGER` on PostgreSQL and
    /// `INT` on MariaDB; decoding it as `i64` is a mismatch the SQLite driver never showed.
    pub superuser: i32,
    /// Per-user database role name (`db_role`); nullable, no secret. See PLAN Appendix B.
    pub db_role: Option<String>,
}

/// An account, as everything outside this crate sees one.
#[derive(Debug, Clone, Serialize)]
pub struct Account {
    pub id: i64,
    pub username: String,
    pub email: Option<String>,
    pub display_name: String,
    /// What this account may do **in its brewery**.
    pub role: Role,
    pub status: Status,
    pub created_at: i64,
    pub last_login_at: Option<i64>,
    pub brewery_id: Option<i64>,
    /// Whether this account may administer **the server**: make and destroy breweries, and
    /// manage every account.
    ///
    /// A separate question from `role`, and therefore a separate field.  One column answering
    /// both would leave whoever runs the server with no role in their own brewery -- or would
    /// make them stop administering to become a brewer in it.
    pub superuser: bool,
    /// Per-user database role on PostgreSQL/MariaDB (`Owner`/`Brewer`/`Viewer` tier); `None`
    /// on SQLite / no-auth. Database identity, distinct from `role`. Not a secret.
    pub db_role: Option<String>,
}

impl TryFrom<AccountRow> for Account {
    type Error = AuthError;

    fn try_from(row: AccountRow) -> Result<Self, AuthError> {
        Ok(Account {
            id: row.id,
            username: row.username,
            email: row.email,
            display_name: row.display_name,
            role: Role::parse(&row.role)?,
            status: Status::parse(&row.status)?,
            created_at: row.created_at,
            last_login_at: row.last_login_at,
            brewery_id: row.brewery_id,
            superuser: row.superuser != 0,
            db_role: row.db_role,
        })
    }
}

/// What is needed to make one.
#[derive(Debug)]
pub struct NewAccount {
    pub username: String,
    pub email: Option<String>,
    pub display_name: Option<String>,
    pub password: Secret,
    pub role: Role,
}

const COLUMNS: &str = "id, username, email, display_name, password_hash, role, status, \
                       created_at, last_login_at, brewery_id, superuser, db_role";

/// Create an account.
///
/// The password is validated and hashed before anything is written, so a rejected password never
/// leaves a half-made row behind.
pub async fn create(auth: &AuthStore, new: NewAccount) -> Result<Account, AuthError> {
    let username_key = identity::username_key(&new.username)?;
    let email_key = match &new.email {
        Some(email) => identity::email_key(email)?,
        None => None,
    };
    let password_hash = password::hash(&new.password.validated()?)?;
    let username = identity::display_form(&new.username);
    let display_name = match new.display_name {
        Some(name) if !name.trim().is_empty() => identity::display_form(&name),
        _ => username.clone(),
    };
    let email = email_key.as_ref().map(|_| identity::display_form(new.email.as_deref().unwrap_or_default()));
    let at = now_ms();

    let store = auth.store();
    let sql = store.placeholders(
        "INSERT INTO account
            (username, username_key, email, email_key, display_name, password_hash,
             role, status, created_at, updated_at, password_changed_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    );
    let written = dispatch!(store, |pool| {
        sqlx::query(&sql)
            .bind(&username)
            .bind(&username_key)
            .bind(&email)
            .bind(&email_key)
            .bind(&display_name)
            .bind(&password_hash)
            .bind(new.role.as_str())
            .bind(Status::Active.as_str())
            .bind(at)
            .bind(at)
            .bind(at)
            .execute(pool)
            .await
            .map(|_| ())
    });
    if let Err(error) = written {
        // A clash on either unique index is the one thing a caller is told apart, because an
        // admin creating an account has to know which field to change.  Which of the two it was
        // is not worth a second round trip: the message names both.
        if is_unique_violation(&error) {
            return Err(AuthError::Taken(format!("{username:?} or that email address")));
        }
        return Err(error.into());
    }
    by_username_key(auth, &username_key)
        .await?
        .ok_or_else(|| AuthError::Internal("the account vanished as it was made".to_owned()))
}

/// Whether a database error is a broken `UNIQUE`, on any of the three backends.
fn is_unique_violation(error: &sqlx::Error) -> bool {
    match error {
        sqlx::Error::Database(database) => {
            // SQLite says 2067/1555, PostgreSQL says 23505, MariaDB says 1062.  `is_unique_violation`
            // covers the ones sqlx classifies; the codes catch the rest.
            database.is_unique_violation()
                || matches!(database.code().as_deref(), Some("2067" | "1555" | "23505" | "1062"))
        }
        _ => false,
    }
}

pub(crate) async fn row_by_username_key(auth: &AuthStore, key: &str) -> Result<Option<AccountRow>, AuthError> {
    let store = auth.store();
    let sql = store.placeholders(&format!("SELECT {COLUMNS} FROM account WHERE username_key = ?"));
    Ok(dispatch!(store, |pool| { sqlx::query_as::<_, AccountRow>(&sql).bind(key).fetch_optional(pool).await })?)
}

/// Find an account by the key its username folds to.
pub async fn by_username_key(auth: &AuthStore, key: &str) -> Result<Option<Account>, AuthError> {
    row_by_username_key(auth, key).await?.map(Account::try_from).transpose()
}

/// Find an account by its key.
pub async fn by_id(auth: &AuthStore, id: i64) -> Result<Option<Account>, AuthError> {
    let store = auth.store();
    let sql = store.placeholders(&format!("SELECT {COLUMNS} FROM account WHERE id = ?"));
    let row = dispatch!(store, |pool| { sqlx::query_as::<_, AccountRow>(&sql).bind(id).fetch_optional(pool).await })?;
    row.map(Account::try_from).transpose()
}

/// Every account, oldest first.
pub async fn list(auth: &AuthStore) -> Result<Vec<Account>, AuthError> {
    let store = auth.store();
    let sql = format!("SELECT {COLUMNS} FROM account ORDER BY id");
    let rows = dispatch!(store, |pool| { sqlx::query_as::<_, AccountRow>(&sql).fetch_all(pool).await })?;
    rows.into_iter().map(Account::try_from).collect()
}

/// How many accounts exist.
///
/// What first-run setup asks: a server with none of them serves only the page that makes one.
pub async fn count(auth: &AuthStore) -> Result<i64, AuthError> {
    let store = auth.store();
    let (count,): (i64,) =
        dispatch!(store, |pool| { sqlx::query_as("SELECT COUNT(*) FROM account").fetch_one(pool).await })?;
    Ok(count)
}

/// Change what an account may do.
///
/// App `role` is unchanged (`admin|user|viewer`, not renamed); DB tier `Owner/Brewer/Viewer` is
/// derived. **Exactly one `admin` (Owner) per brewery**: cannot promote a second admin, and the
/// sole admin cannot be demoted. (DB-role grants are re-applied by the tenancy layer.)
pub async fn set_role(auth: &AuthStore, id: i64, role: Role) -> Result<(), AuthError> {
    let store = auth.store();
    let cur_sql = store.placeholders("SELECT brewery_id, role FROM account WHERE id = ?");
    let (brewery_id, current) = dispatch!(store, |pool| {
        sqlx::query_as::<_, (Option<i64>, String)>(&cur_sql).bind(id).fetch_optional(pool).await
    })?
    .ok_or(AuthError::NoSuchAccount)?;
    if let Some(brewery_id) = brewery_id {
        let count_sql =
            store.placeholders("SELECT COUNT(*) FROM account WHERE brewery_id = ? AND role = 'admin' AND id <> ?");
        let (others,): (i64,) =
            dispatch!(store, |pool| { sqlx::query_as(&count_sql).bind(brewery_id).bind(id).fetch_one(pool).await })?;
        match (role, current.as_str(), others) {
            // promoting a second admin in a brewery that already has one
            (Role::Admin, _, n) if n >= 1 => {
                return Err(AuthError::Invalid("that brewery already has an admin".to_owned()));
            }
            // demoting the sole admin
            (_, "admin", 0) if role != Role::Admin => {
                return Err(AuthError::Invalid("a brewery needs an admin; promote another first".to_owned()));
            }
            _ => {}
        }
    }
    amend(auth, id, "role = ?", role.as_str()).await
}

/// Record (or clear) the per-user database role name. Database identity, not app `role`.
pub async fn set_db_role(auth: &AuthStore, id: i64, db_role: Option<&str>) -> Result<(), AuthError> {
    let store = auth.store();
    let sql = store.placeholders("UPDATE account SET db_role = ?, updated_at = ? WHERE id = ?");
    let changed = dispatch!(store, |pool| {
        sqlx::query(&sql).bind(db_role).bind(now_ms()).bind(id).execute(pool).await.map(|done| done.rows_affected())
    })?;
    if changed == 0 { Err(AuthError::NoSuchAccount) } else { Ok(()) }
}

/// Let an account in, or stop letting it in.
///
/// Disabling is the first step of deleting one, and is also what a lockout applied by hand looks
/// like.  Sessions are not revoked here -- the caller does that, because whether the account
/// being shut out should be logged out of its other windows is the caller's question.
pub async fn set_status(auth: &AuthStore, id: i64, status: Status) -> Result<(), AuthError> {
    amend(auth, id, "status = ?", status.as_str()).await
}

async fn amend(auth: &AuthStore, id: i64, assignment: &str, value: &str) -> Result<(), AuthError> {
    // `assignment` is one of the literals above, never anything a caller supplies.
    let store = auth.store();
    let sql = store.placeholders(&format!("UPDATE account SET {assignment}, updated_at = ? WHERE id = ?"));
    let changed = dispatch!(store, |pool| {
        sqlx::query(&sql).bind(value).bind(now_ms()).bind(id).execute(pool).await.map(|done| done.rows_affected())
    })?;
    if changed == 0 { Err(AuthError::NoSuchAccount) } else { Ok(()) }
}

/// Give an account a new password.
///
/// Every session it has is the caller's to revoke afterwards: a session issued under the old
/// password should not outlive it, and `password_changed_at` is what that is enforced against.
pub async fn set_password(auth: &AuthStore, id: i64, new: &Secret) -> Result<(), AuthError> {
    let hash = password::hash(&new.clone().validated()?)?;
    let at = now_ms();
    let store = auth.store();
    let sql = store
        .placeholders("UPDATE account SET password_hash = ?, password_changed_at = ?, updated_at = ? WHERE id = ?");
    let changed = dispatch!(store, |pool| {
        sqlx::query(&sql).bind(&hash).bind(at).bind(at).bind(id).execute(pool).await.map(|done| done.rows_affected())
    })?;
    if changed == 0 { Err(AuthError::NoSuchAccount) } else { Ok(()) }
}

/// Remove an account outright.
///
/// Its sessions and its picture go with it; what it did does not -- `audit_event.actor_id` is
/// nulled and `actor_label` keeps the row readable.
pub async fn delete(auth: &AuthStore, id: i64) -> Result<(), AuthError> {
    let store = auth.store();
    let sql = store.placeholders("DELETE FROM account WHERE id = ?");
    let changed =
        dispatch!(store, |pool| { sqlx::query(&sql).bind(id).execute(pool).await.map(|done| done.rows_affected()) })?;
    if changed == 0 { Err(AuthError::NoSuchAccount) } else { Ok(()) }
}

/// Whether `given` is this account's password.
///
/// For the places that re-ask before something irreversible -- changing a password, and later
/// deleting an account.  An account that does not exist still costs a verification, so this
/// cannot be used to find out which ids are real.
pub async fn verify_password(auth: &AuthStore, id: i64, given: &Secret) -> Result<bool, AuthError> {
    let store = auth.store();
    let sql = store.placeholders("SELECT password_hash FROM account WHERE id = ?");
    let found: Option<(String,)> =
        dispatch!(store, |pool| { sqlx::query_as(&sql).bind(id).fetch_optional(pool).await })?;
    match found {
        Some((hash,)) => Ok(password::verify(given, &hash)),
        None => {
            password::verify_absent(given);
            Ok(false)
        }
    }
}

/// How many admins can still log in.
///
/// Asked before anything that could reduce it. A server whose last admin has been demoted,
/// disabled or deleted cannot make another one: first-run setup is gone the moment an account
/// exists, so the way back in would be editing the database by hand.
pub async fn active_admins(auth: &AuthStore) -> Result<i64, AuthError> {
    let store = auth.store();
    let sql = store.placeholders("SELECT COUNT(*) FROM account WHERE role = ? AND status = ?");
    let (count,): (i64,) = dispatch!(store, |pool| {
        sqlx::query_as(&sql).bind(Role::Admin.as_str()).bind(Status::Active.as_str()).fetch_one(pool).await
    })?;
    Ok(count)
}

/// Change the name an account is shown under, and the address it records.
///
/// `None` leaves a field alone; `Some("")` for the email clears it. The username itself is not
/// changeable here: it is what the audit log's older rows name, and renaming it would quietly
/// rewrite who did what.
pub async fn set_details(
    auth: &AuthStore,
    id: i64,
    display_name: Option<&str>,
    email: Option<&str>,
) -> Result<(), AuthError> {
    let mut assignments: Vec<&str> = Vec::new();
    let display_name = match display_name {
        Some(name) if name.trim().is_empty() => {
            return Err(AuthError::Invalid("a display name cannot be blank".to_owned()));
        }
        Some(name) => {
            assignments.push("display_name = ?");
            Some(identity::display_form(name))
        }
        None => None,
    };
    let email_pair = match email {
        Some(address) => {
            let key = identity::email_key(address)?;
            assignments.push("email = ?, email_key = ?");
            Some((key.as_ref().map(|_| identity::display_form(address)), key))
        }
        None => None,
    };
    if assignments.is_empty() {
        return Ok(());
    }

    let store = auth.store();
    let sql =
        store.placeholders(&format!("UPDATE account SET {}, updated_at = ? WHERE id = ?", assignments.join(", ")));
    // Built inside the dispatch rather than outside it: a `sqlx::query` is typed to one backend
    // the moment it exists, and the point of the macro is that each arm gets its own.
    let changed = dispatch!(store, |pool| {
        let mut query = sqlx::query(&sql);
        if let Some(name) = &display_name {
            query = query.bind(name);
        }
        if let Some((shown, key)) = &email_pair {
            query = query.bind(shown).bind(key);
        }
        query.bind(now_ms()).bind(id).execute(pool).await.map(|done| done.rows_affected())
    });
    match changed {
        Ok(0) => Err(AuthError::NoSuchAccount),
        Ok(_) => Ok(()),
        Err(error) if is_unique_violation(&error) => Err(AuthError::Taken("that email address".to_owned())),
        Err(error) => Err(error.into()),
    }
}

/// A picture, already decoded, checked and re-encoded by whoever is storing it.
///
/// This module does not look at the bytes.  Deciding that they are an image, and making them one
/// we produced rather than one we were handed, happens at the edge that accepts the upload --
/// see `bt_api::avatar`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Avatar {
    pub bytes: Vec<u8>,
    pub content_type: String,
    /// The strong `ETag` the picture is served under, so a browser fetches it once per change.
    pub sha256: String,
    pub width: i32,
    pub height: i32,
}

/// Store an account's picture, replacing whatever was there.
pub async fn set_avatar(auth: &AuthStore, id: i64, avatar: &Avatar) -> Result<(), AuthError> {
    // Replaced rather than updated, because there is at most one and an account that has never
    // had one has no row to update.  Two statements rather than a dialect-specific upsert.
    let store = auth.store();
    let remove = store.placeholders("DELETE FROM account_avatar WHERE account_id = ?");
    let insert = store.placeholders(
        "INSERT INTO account_avatar
            (account_id, bytes, content_type, sha256, width, height, byte_len, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    );
    let byte_len = i32::try_from(avatar.bytes.len()).unwrap_or(i32::MAX);
    dispatch!(store, |pool| {
        sqlx::query(&remove).bind(id).execute(pool).await?;
        sqlx::query(&insert)
            .bind(id)
            .bind(&avatar.bytes)
            .bind(&avatar.content_type)
            .bind(&avatar.sha256)
            .bind(avatar.width)
            .bind(avatar.height)
            .bind(byte_len)
            .bind(now_ms())
            .execute(pool)
            .await
            .map(|_| ())
    })?;
    Ok(())
}

/// An account's picture, if it has one.
pub async fn avatar(auth: &AuthStore, id: i64) -> Result<Option<Avatar>, AuthError> {
    let store = auth.store();
    let sql = store
        .placeholders("SELECT bytes, content_type, sha256, width, height FROM account_avatar WHERE account_id = ?");
    let found: Option<(Vec<u8>, String, String, i32, i32)> =
        dispatch!(store, |pool| { sqlx::query_as(&sql).bind(id).fetch_optional(pool).await })?;
    Ok(found.map(|(bytes, content_type, sha256, width, height)| Avatar { bytes, content_type, sha256, width, height }))
}

/// Whether an account has a picture, without reading it.
///
/// What a listing asks: a page showing twenty accounts should not carry twenty images it is not
/// going to draw.
pub async fn has_avatar(auth: &AuthStore, id: i64) -> Result<bool, AuthError> {
    let store = auth.store();
    let sql = store.placeholders("SELECT COUNT(*) FROM account_avatar WHERE account_id = ?");
    let (count,): (i64,) = dispatch!(store, |pool| { sqlx::query_as(&sql).bind(id).fetch_one(pool).await })?;
    Ok(count > 0)
}

/// Take an account's picture away.
pub async fn clear_avatar(auth: &AuthStore, id: i64) -> Result<(), AuthError> {
    let store = auth.store();
    let sql = store.placeholders("DELETE FROM account_avatar WHERE account_id = ?");
    dispatch!(store, |pool| { sqlx::query(&sql).bind(id).execute(pool).await.map(|_| ()) })?;
    Ok(())
}

/// Take every account out of a brewery, and disable it.
///
/// Used when a brewery is destroyed: the namespace is gone, so an account left in it would sign
/// in to a library that is not there.
pub async fn detach_from_brewery(auth: &AuthStore, brewery_id: i64) -> Result<Vec<Account>, AuthError> {
    let everyone = list(auth).await?;
    let mut removed = Vec::new();
    for account in everyone.into_iter().filter(|account| account.brewery_id == Some(brewery_id)) {
        set_status(auth, account.id, Status::Disabled).await?;
        let store = auth.store();
        let sql = store.placeholders("UPDATE account SET brewery_id = NULL, updated_at = ? WHERE id = ?");
        dispatch!(store, |pool| { sqlx::query(&sql).bind(now_ms()).bind(account.id).execute(pool).await.map(|_| ()) })?;
        removed.push(account);
    }
    Ok(removed)
}
