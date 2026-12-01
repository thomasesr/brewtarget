// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-auth/src/sessions.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Logging in, and the server-side sessions that follow.
//!
//! The cookie carries an opaque random token and nothing else -- no account, no role, no expiry.
//! What is stored is the token's SHA-256, so the session table cannot be replayed by whoever
//! reads it, and revoking a session is a delete rather than a wait.

use bt_store::dispatch;
use sha2::{Digest, Sha256};

use crate::accounts::{Account, Status};
use crate::audit::{self, Origin, Outcome, action};
use crate::password::Secret;
use crate::{AuthError, AuthStore, accounts, identity, now_ms, password, rate_limit};

/// How long a session survives without being used.
pub const IDLE_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// How long it survives at all, however much it is used.
pub const LIFETIME_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// A session token, which is a bearer credential and therefore never printed.
#[derive(Clone)]
pub struct SessionToken(String);

impl SessionToken {
    /// The token itself, for putting in a cookie.  Named so that reaching for it is visible.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// What is stored: the token's SHA-256, as lower case hex.
    pub fn fingerprint(&self) -> String {
        fingerprint(&self.0)
    }
}

impl std::fmt::Debug for SessionToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SessionToken(<redacted>)")
    }
}

/// The SHA-256 of a token, as lower case hex.
pub fn fingerprint(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    let mut hex = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// 256 bits from the operating system, as hex.
fn fresh_token() -> Result<SessionToken, AuthError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|error| AuthError::Internal(format!("no randomness: {error}")))?;
    let mut hex = String::with_capacity(64);
    for byte in bytes {
        use std::fmt::Write;
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(SessionToken(hex))
}

/// A live session, as a caller sees one.
#[derive(Debug, Clone)]
pub struct Session {
    pub account: Account,
    /// The stored hash, which is what the audit log records a session by.
    pub reference: String,
    pub expires_at: i64,
}

/// Log in.
///
/// Every way this fails returns [`AuthError::Credentials`]: no such account, the wrong password, a
/// disabled account and a locked-out one are one answer, because telling them apart tells a
/// stranger which usernames are real.
pub async fn login(
    auth: &AuthStore,
    username: &str,
    password_given: &Secret,
    origin: &Origin,
) -> Result<(Session, SessionToken), AuthError> {
    // A username that is not a username at all still costs what a real one costs, so the shape of
    // the name cannot be probed either.
    let key = identity::username_key(username).unwrap_or_default();
    let label = identity::display_form(username);

    if rate_limit::check(auth, &key, origin.ip.as_deref()).await.is_err() {
        audit::record(auth, audit::Event::new(action::LOCKOUT, Outcome::Denied).labelled(label).from(origin)).await?;
        return Err(AuthError::Credentials);
    }

    let found = accounts::row_by_username_key(auth, &key).await?;
    let Some(row) = found else {
        // No account, but the same work as if there were one: without this, the reply comes back
        // sooner for a name nobody has, which is a way to enumerate the names somebody does.
        password::verify_absent(password_given);
        return refuse(auth, &key, &label, None, origin).await;
    };

    if !password::verify(password_given, &row.password_hash) {
        return refuse(auth, &key, &label, Some(row.id), origin).await;
    }
    if Status::parse(&row.status)? != Status::Active {
        return refuse(auth, &key, &label, Some(row.id), origin).await;
    }

    // Right password, weak hash: replace it while we have the password in hand.  Nobody is asked
    // to do anything, and the stock of old hashes empties itself.
    if password::needs_rehash(&row.password_hash)
        && let Ok(stronger) = password::hash(password_given)
    {
        set_password_hash(auth, row.id, &stronger).await?;
    }

    rate_limit::clear(auth, &key).await?;
    rate_limit::record(auth, Some(&key), origin.ip.as_deref(), true).await?;
    let _ = rate_limit::prune(auth).await;

    let token = fresh_token()?;
    let session = open(auth, &row.id.clone(), &token, origin).await?;
    touch_last_login(auth, row.id).await?;

    let account = Account::try_from(row)?;
    audit::record(
        auth,
        audit::Event::new(action::LOGIN, Outcome::Ok)
            .by(account.id, &account.username)
            .from(&Origin { session_ref: Some(token.fingerprint()), ..origin.clone() }),
    )
    .await?;

    Ok((Session { account, reference: token.fingerprint(), expires_at: session }, token))
}

/// The one answer a failed login gets, and the two rows it writes.
async fn refuse(
    auth: &AuthStore,
    key: &str,
    label: &str,
    actor: Option<i64>,
    origin: &Origin,
) -> Result<(Session, SessionToken), AuthError> {
    rate_limit::record(auth, Some(key), origin.ip.as_deref(), false).await?;
    let mut event = audit::Event::new(action::LOGIN_FAILED, Outcome::Denied).labelled(label).from(origin);
    event.actor_id = actor;
    audit::record(auth, event).await?;
    Err(AuthError::Credentials)
}

/// Write a new session, and say when it expires.
async fn open(auth: &AuthStore, account_id: &i64, token: &SessionToken, origin: &Origin) -> Result<i64, AuthError> {
    let at = now_ms();
    let expires_at = at + LIFETIME_MS;
    let store = auth.store();
    let sql = store.placeholders(
        "INSERT INTO session (token_sha256, account_id, created_at, last_seen_at, expires_at, ip, user_agent)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    );
    dispatch!(store, |pool| {
        sqlx::query(&sql)
            .bind(token.fingerprint())
            .bind(account_id)
            .bind(at)
            .bind(at)
            .bind(expires_at)
            .bind(&origin.ip)
            .bind(&origin.user_agent)
            .execute(pool)
            .await
            .map(|_| ())
    })?;
    Ok(expires_at)
}

/// Who, if anyone, this token is.
///
/// Three ways to be nobody: no such session, one past its absolute lifetime, and one that has not
/// been used inside the idle window.  All three delete the row on the way out, so an abandoned
/// session does not sit in the table waiting for a pruner.
pub async fn authenticate(auth: &AuthStore, token: &str) -> Result<Option<Session>, AuthError> {
    let reference = fingerprint(token);
    let store = auth.store();
    let sql = store.placeholders("SELECT account_id, last_seen_at, expires_at FROM session WHERE token_sha256 = ?");
    let found: Option<(i64, i64, i64)> =
        dispatch!(store, |pool| { sqlx::query_as(&sql).bind(&reference).fetch_optional(pool).await })?;
    let Some((account_id, last_seen_at, expires_at)) = found else {
        return Ok(None);
    };

    let now = now_ms();
    if now >= expires_at || now - last_seen_at >= IDLE_MS {
        revoke_by_reference(auth, &reference).await?;
        return Ok(None);
    }

    let Some(account) = accounts::by_id(auth, account_id).await? else {
        // The account is gone and the cascade should have taken this with it.  Belt and braces.
        revoke_by_reference(auth, &reference).await?;
        return Ok(None);
    };
    if account.status != Status::Active {
        revoke_by_reference(auth, &reference).await?;
        return Ok(None);
    }

    // Only when it has moved on by a minute, so a busy session is not a write per request.
    if now - last_seen_at > 60_000 {
        let sql = store.placeholders("UPDATE session SET last_seen_at = ? WHERE token_sha256 = ?");
        dispatch!(store, |pool| { sqlx::query(&sql).bind(now).bind(&reference).execute(pool).await.map(|_| ()) })?;
    }

    Ok(Some(Session { account, reference, expires_at }))
}

/// End one session.
pub async fn logout(auth: &AuthStore, token: &str, origin: &Origin) -> Result<(), AuthError> {
    let reference = fingerprint(token);
    if let Some(session) = authenticate(auth, token).await? {
        audit::record(
            auth,
            audit::Event::new(action::LOGOUT, Outcome::Ok)
                .by(session.account.id, &session.account.username)
                .from(&Origin { session_ref: Some(reference.clone()), ..origin.clone() }),
        )
        .await?;
    }
    revoke_by_reference(auth, &reference).await
}

async fn revoke_by_reference(auth: &AuthStore, reference: &str) -> Result<(), AuthError> {
    let store = auth.store();
    let sql = store.placeholders("DELETE FROM session WHERE token_sha256 = ?");
    dispatch!(store, |pool| { sqlx::query(&sql).bind(reference).execute(pool).await.map(|_| ()) })?;
    Ok(())
}

/// End every session an account has, except optionally the one asking.
///
/// What a password change does: a session issued under the old password does not outlive it.
pub async fn revoke_all(auth: &AuthStore, account_id: i64, except: Option<&str>) -> Result<(), AuthError> {
    let store = auth.store();
    let sql = match except {
        Some(_) => store.placeholders("DELETE FROM session WHERE account_id = ? AND token_sha256 <> ?"),
        None => store.placeholders("DELETE FROM session WHERE account_id = ?"),
    };
    dispatch!(store, |pool| {
        let query = sqlx::query(&sql).bind(account_id);
        let query = match except {
            Some(reference) => query.bind(reference),
            None => query,
        };
        query.execute(pool).await.map(|_| ())
    })?;
    Ok(())
}

async fn set_password_hash(auth: &AuthStore, account_id: i64, hash: &str) -> Result<(), AuthError> {
    let store = auth.store();
    let sql = store.placeholders("UPDATE account SET password_hash = ?, updated_at = ? WHERE id = ?");
    dispatch!(store, |pool| {
        sqlx::query(&sql).bind(hash).bind(now_ms()).bind(account_id).execute(pool).await.map(|_| ())
    })?;
    Ok(())
}

async fn touch_last_login(auth: &AuthStore, account_id: i64) -> Result<(), AuthError> {
    let store = auth.store();
    let sql = store.placeholders("UPDATE account SET last_login_at = ? WHERE id = ?");
    dispatch!(store, |pool| { sqlx::query(&sql).bind(now_ms()).bind(account_id).execute(pool).await.map(|_| ()) })?;
    Ok(())
}

/// How many sessions an account has open.
pub async fn count_for(auth: &AuthStore, account_id: i64) -> Result<i64, AuthError> {
    let store = auth.store();
    let sql = store.placeholders("SELECT COUNT(*) FROM session WHERE account_id = ?");
    let (count,): (i64,) = dispatch!(store, |pool| { sqlx::query_as(&sql).bind(account_id).fetch_one(pool).await })?;
    Ok(count)
}
