// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-api/src/principal.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Who is asking -- and the one place in the server that the `auth` feature changes.
//!
//! # The rule
//!
//! **`#[cfg(feature = "auth")]` appears in this file and nowhere else.** The usual way
//! conditionally-compiled authentication goes wrong is that the gate spreads into the handlers,
//! and one build quietly loses a check that the other build's tests still cover. So a handler
//! never asks whether authentication is compiled in. It asks a [`Principal`] what it may do, and
//! gets a truthful answer in both builds.
//!
//! # The two shapes
//!
//! With `auth` (the default), a principal is the account behind the session cookie, with the role
//! that account was given.
//!
//! Without it, there is one brewer -- whoever can reach the port -- and they may do everything,
//! which is exactly what Stage 1 already is and what the desktop build wants: a local application
//! does not show a login page. No accounts, no sessions, and no Argon2 in the binary.
//!
//! The same switch eventually gates tenancy: with no account there is nothing to resolve a tenant
//! from, so a build without `auth` is the pinned single-store mode of `PLAN.md` §5.

/// Whether this build knows what an account is.
///
/// Reported at startup and over the API, because the interface has to know whether to offer a
/// login page before anyone has logged in.
pub const AUTHENTICATION: bool = cfg!(feature = "auth");

/// Who is making a request.
#[derive(Debug, Clone)]
pub struct Principal {
    #[cfg(feature = "auth")]
    session: bt_auth::Session,
}

#[cfg(feature = "auth")]
impl Principal {
    /// The account behind a verified session.
    pub fn of(session: bt_auth::Session) -> Self {
        Principal { session }
    }

    /// Which account, for the audit log and for resolving the tenant in Phase 11.
    pub fn account_id(&self) -> Option<i64> {
        Some(self.session.account.id)
    }

    /// What to call them in a log line.
    pub fn label(&self) -> &str {
        &self.session.account.username
    }

    /// The session this came in on, as the audit log records it.
    pub fn session_ref(&self) -> Option<&str> {
        Some(&self.session.reference)
    }

    /// Whether this principal may change anything at all.  A `viewer` may not.
    pub fn may_write(&self) -> bool {
        self.session.account.role.may_write()
    }

    /// Whether this principal manages accounts and server settings.
    pub fn is_admin(&self) -> bool {
        self.session.account.role == bt_auth::Role::Admin
    }

    /// Whether this principal administers the server, rather than only its own brewery.
    pub fn is_superuser(&self) -> bool {
        self.session.account.superuser
    }
}

#[cfg(not(feature = "auth"))]
impl Principal {
    /// The one brewer this build has.
    ///
    /// There is nothing to verify, because there is nothing an account could be distinguished
    /// from: whoever can reach the port is the owner of the data, exactly as the desktop
    /// application treats whoever can reach the file.
    pub fn local() -> Self {
        Principal {}
    }

    /// No account exists, so nothing names one.  Phase 11 reads this as "the single store".
    pub fn account_id(&self) -> Option<i64> {
        None
    }

    pub fn label(&self) -> &str {
        "the local brewer"
    }

    pub fn session_ref(&self) -> Option<&str> {
        None
    }

    /// Always.  A build with no accounts has no role to refuse with, and pretending otherwise
    /// would be a lock with no key rather than a safety measure.
    pub fn may_write(&self) -> bool {
        true
    }

    /// Always, for the same reason.
    pub fn is_admin(&self) -> bool {
        true
    }

    /// A build with no breweries is its own single-brewery server.
    pub fn is_superuser(&self) -> bool {
        true
    }
}

/// How the auth store is reached, and how its cookie is written.
///
/// Always present, even in a build that has no accounts, so that the server's start-up code is
/// the same in both.  The standalone build reads none of it.
#[derive(Debug, Clone)]
pub struct AuthSettings {
    /// Where accounts, sessions and the audit log live.  Its own `bt_auth` namespace, never the
    /// brewing one; on PostgreSQL/MariaDB inside the same server as brewing (PLAN.md Appendix A).
    pub database_url: String,
    /// DDL credential for creating `bt_auth` (`BT_PROVISION_DB_URL`); falls back to `database_url`.
    pub provision_database_url: Option<String>,
    /// Which backend the *brewing* store is on (not auth); used for brewery `backend` records.
    pub brewing_database_url: Option<String>,
    /// Whether the session cookie may travel over plain HTTP.
    ///
    /// Off, except for local development: a cookie without `Secure` is a cookie anyone on the
    /// path can read and then be.
    pub allow_insecure_cookie: bool,
    /// Whether `X-Forwarded-For` is believed.
    ///
    /// Off by default.  The rate limiter counts failures by address, so believing a header
    /// anyone can set would let anyone have a fresh allowance per request.  Turn it on only
    /// when a proxy you control is the only way in.
    pub trust_proxy: bool,
}

/// The name the session cookie goes by.
pub const COOKIE: &str = "bt_session";

/// What turns a request into a [`Principal`].
///
/// Held by the shared state, so a handler is handed who is asking rather than working it out.
#[derive(Clone)]
pub struct Authority {
    #[cfg(feature = "auth")]
    inner: std::sync::Arc<AuthorityInner>,
    #[cfg(not(feature = "auth"))]
    _private: (),
}

#[cfg(feature = "auth")]
struct AuthorityInner {
    store: bt_auth::AuthStore,
    allow_insecure_cookie: bool,
    trust_proxy: bool,
    /// Set once the first account exists.  Without it every request would count the accounts,
    /// and the answer only ever changes once, in one direction.
    set_up: std::sync::atomic::AtomicBool,
}

/// Open the auth store and make the authority that reads it.
///
/// One signature for both builds, so the server's start-up path has no idea which one it is in.
/// The standalone build opens nothing and returns an authority that answers "the local brewer"
/// to every question.
#[cfg(feature = "auth")]
pub async fn authority(settings: &AuthSettings) -> Result<Authority, crate::ApiError> {
    let store = bt_auth::AuthStore::connect_creating(
        &settings.database_url,
        settings.provision_database_url.as_deref(),
        bt_auth::AUTH_NAMESPACE,
    )
    .await
    .map_err(|error| crate::ApiError::Internal(format!("the auth store would not open: {error}")))?
    .with_brewing_backend(
        settings
            .brewing_database_url
            .as_deref()
            .and_then(|url| bt_auth::brewery::Backend::of_url(url).ok())
            .unwrap_or_else(|| {
                bt_auth::brewery::Backend::of_url(&settings.database_url).unwrap_or(bt_auth::brewery::Backend::Sqlite)
            }),
    );
    let version = store
        .prepare()
        .await
        .map_err(|error| crate::ApiError::Internal(format!("the auth store would not migrate: {error}")))?;
    tracing::info!(version, "auth store ready");
    Ok(Authority {
        inner: std::sync::Arc::new(AuthorityInner {
            store,
            allow_insecure_cookie: settings.allow_insecure_cookie,
            trust_proxy: settings.trust_proxy,
            set_up: std::sync::atomic::AtomicBool::new(false),
        }),
    })
}

#[cfg(not(feature = "auth"))]
pub async fn authority(_settings: &AuthSettings) -> Result<Authority, crate::ApiError> {
    Ok(Authority { _private: () })
}

#[cfg(feature = "auth")]
impl Authority {
    /// Who is asking, if anybody.
    ///
    /// `None` means the request carried no session, or one that has expired, been revoked, or
    /// belongs to an account that has since been disabled.  It never means "could not tell".
    pub async fn resolve(&self, parts: &axum::http::request::Parts) -> Option<Principal> {
        let token = cookie_value(parts)?;
        match bt_auth::sessions::authenticate(&self.inner.store, token).await {
            Ok(session) => session.map(Principal::of),
            // A store that will not answer is not a reason to let somebody in.
            Err(error) => {
                tracing::error!(%error, "could not read a session");
                None
            }
        }
    }

    /// Whether this server has no accounts yet, and so serves only the page that makes the first.
    pub async fn needs_setup(&self) -> bool {
        if self.inner.set_up.load(std::sync::atomic::Ordering::Relaxed) {
            return false;
        }
        match bt_auth::accounts::count(&self.inner.store).await {
            Ok(count) => {
                if count > 0 {
                    self.inner.set_up.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                count == 0
            }
            // Fail closed: if the count cannot be read, do not open the data routes.
            Err(error) => {
                tracing::error!(%error, "could not count the accounts");
                true
            }
        }
    }

    pub fn store(&self) -> &bt_auth::AuthStore {
        &self.inner.store
    }

    /// Per-user `bt_auth.preference.settings` JSON, or `None`. no-auth -> `None`.
    pub async fn preferences_json(&self, user_id: i64) -> Option<String> {
        bt_auth::preference::get(&self.inner.store, user_id).await.ok().flatten()
    }

    /// Upsert per-user `settings` JSON.
    pub async fn set_preferences_json(&self, user_id: i64, settings: &str) -> Result<(), crate::ApiError> {
        bt_auth::preference::set(&self.inner.store, user_id, settings)
            .await
            .map_err(|e| crate::ApiError::Internal(format!("could not save the preferences: {e}")))
    }

    /// Whether the cookie this server sets carries `Secure`.
    pub fn secure_cookie(&self) -> bool {
        !self.inner.allow_insecure_cookie
    }

    /// Whether `X-Forwarded-For` is believed.
    pub fn trust_proxy(&self) -> bool {
        self.inner.trust_proxy
    }
}

#[cfg(not(feature = "auth"))]
impl Authority {
    /// The one brewer, every time.  There is no cookie to read and nothing to verify.
    pub async fn resolve(&self, _parts: &axum::http::request::Parts) -> Option<Principal> {
        Some(Principal::local())
    }

    /// Never: there are no accounts to make.
    pub async fn needs_setup(&self) -> bool {
        false
    }

    /// No auth store in this build. (no-auth has no `bt_auth`, no per-user preferences.)
    pub async fn preferences_json(&self, _user_id: i64) -> Option<String> {
        None
    }

    /// no-auth: nothing to persist.
    pub async fn set_preferences_json(&self, _user_id: i64, _settings: &str) -> Result<(), crate::ApiError> {
        Ok(())
    }

    pub fn secure_cookie(&self) -> bool {
        true
    }

    pub fn trust_proxy(&self) -> bool {
        false
    }
}

/// The session token a request carried, if it carried one.
pub fn carried_token(parts: &axum::http::request::Parts) -> Option<String> {
    cookie_value(parts).map(str::to_owned)
}

/// The value of our session cookie, if the request carried one.
///
/// Hand-parsed rather than pulled in as a dependency: a `Cookie` header is a list of `name=value`
/// separated by `; `, and that is the whole grammar we need.
fn cookie_value(parts: &axum::http::request::Parts) -> Option<&str> {
    parts
        .headers
        .get(axum::http::header::COOKIE)?
        .to_str()
        .ok()?
        .split(';')
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == COOKIE)
        .map(|(_, value)| value)
}

/// The `Set-Cookie` that starts a session.
///
/// `HttpOnly` so a script cannot read it, `SameSite=Lax` so another site cannot post with it, and
/// `Secure` unless this is local development over plain HTTP.
pub fn session_cookie(token: &str, secure: bool) -> String {
    let flags = if secure { "; Secure" } else { "" };
    format!("{COOKIE}={token}; HttpOnly; SameSite=Lax; Path=/{flags}")
}

/// The `Set-Cookie` that ends one.
pub fn cleared_cookie(secure: bool) -> String {
    let flags = if secure { "; Secure" } else { "" };
    format!("{COOKIE}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0{flags}")
}

/// Whether a state-changing request came from somewhere allowed to make it.
///
/// Cross-site request forgery is a browser attack, so it is browsers this checks. A request with
/// neither `Origin` nor `Sec-Fetch-Site` is not a browser -- it is `curl`, or the desktop build's
/// own client -- and is let through; a browser always sends at least one of them on a request
/// that could be forged.
pub fn same_origin(parts: &axum::http::request::Parts) -> bool {
    let header =
        |name: axum::http::HeaderName| parts.headers.get(name).and_then(|value| value.to_str().ok()).map(str::to_owned);
    if let Some(site) = header(axum::http::HeaderName::from_static("sec-fetch-site")) {
        // `none` is a request the user started themselves, from the address bar or a bookmark.
        return site == "same-origin" || site == "none";
    }
    let Some(origin) = header(axum::http::header::ORIGIN) else {
        return true;
    };
    let Some(host) = header(axum::http::header::HOST) else {
        return false;
    };
    // The origin is a URL and the host is a bare authority, so compare the authority of each.
    origin.split_once("://").map(|(_, authority)| authority == host).unwrap_or(false)
}

/// Where a request came from, as the audit log records it.
pub fn origin_of(parts: &axum::http::request::Parts, trust_proxy: bool) -> RequestOrigin {
    let header =
        |name: axum::http::HeaderName| parts.headers.get(name).and_then(|value| value.to_str().ok()).map(str::to_owned);
    // The peer address, unless a proxy we were told to believe has named someone else. Believing
    // `X-Forwarded-For` by default would let anyone pick their own address, and the rate limiter
    // counts by address.
    let forwarded = trust_proxy
        .then(|| header(axum::http::HeaderName::from_static("x-forwarded-for")))
        .flatten()
        .and_then(|list| list.split(',').next().map(|first| first.trim().to_owned()));
    let peer =
        parts.extensions.get::<axum::extract::ConnectInfo<std::net::SocketAddr>>().map(|info| info.0.ip().to_string());
    RequestOrigin {
        ip: forwarded.or(peer),
        user_agent: header(axum::http::header::USER_AGENT).map(|agent| agent.chars().take(255).collect()),
    }
}

/// The parts of a request the audit log and the rate limiter care about.
#[derive(Debug, Clone, Default)]
pub struct RequestOrigin {
    pub ip: Option<String>,
    pub user_agent: Option<String>,
}

// The endpoints live in their own file but are declared from here, so that the one `cfg` on the
// feature stays in this module.  `auth_api.rs` itself has none: it is either compiled whole or
// not at all, which is the only arrangement in which "the gate is in one place" is true.
#[cfg(feature = "auth")]
#[path = "auth_api.rs"]
pub mod auth_api;

#[cfg(feature = "auth")]
#[path = "accounts_api.rs"]
pub mod accounts_api;

#[cfg(feature = "auth")]
#[path = "tenants_api.rs"]
pub mod tenants_api;

#[cfg(feature = "auth")]
#[path = "avatar.rs"]
pub mod avatar;

/// The routes that sign in and out.
///
/// Empty in the standalone build: there is nothing to sign in to, and offering a login page that
/// accepts nothing would be worse than offering none.
#[cfg(feature = "auth")]
pub fn routes() -> axum::Router<crate::AppState> {
    self::auth_api::routes().merge(self::tenants_api::public_routes())
}

#[cfg(not(feature = "auth"))]
pub fn routes() -> axum::Router<crate::AppState> {
    axum::Router::new()
}

/// The routes that manage accounts.
///
/// Merged into the group [`guard`] wraps, because every one of them is something you do while
/// signed in. Empty in the standalone build, which has no accounts to manage.
#[cfg(feature = "auth")]
pub fn account_routes() -> axum::Router<crate::AppState> {
    self::accounts_api::routes().merge(self::avatar::routes()).merge(self::tenants_api::routes())
}

#[cfg(not(feature = "auth"))]
pub fn account_routes() -> axum::Router<crate::AppState> {
    axum::Router::new()
}

/// An authority for a server that has not been given one.
///
/// The two builds disagree about whether that is a problem, which is the whole reason this
/// function exists rather than a `Default`. A build with accounts that was never told where they
/// live must refuse every request -- failing closed, because the alternative is a server that
/// quietly lets everyone in. A build without accounts has nothing to be told, so it is already
/// ready.
#[cfg(feature = "auth")]
pub fn unconfigured() -> Option<Authority> {
    None
}

#[cfg(not(feature = "auth"))]
pub fn unconfigured() -> Option<Authority> {
    Some(Authority { _private: () })
}

/// The tenant registry, downcast from the shared state at the one seam that knows the feature.
#[cfg(feature = "auth")]
pub fn tenancy_of(state: &crate::AppState) -> Option<std::sync::Arc<bt_tenant::Tenancy>> {
    state.tenancy_object()?.downcast::<bt_tenant::Tenancy>().ok()
}

/// Whether a superuser has left the sign-in page's registration door open.
///
/// A server without accounts has no door to open, and answers `false` rather than pretending the
/// setting exists.
#[cfg(feature = "auth")]
pub async fn registration_open(state: &crate::AppState) -> bool {
    match state.authority() {
        Some(authority) => bt_auth::settings::registration_open(authority.store()).await.unwrap_or(false),
        None => false,
    }
}

#[cfg(not(feature = "auth"))]
pub async fn registration_open(_state: &crate::AppState) -> bool {
    false
}

/// Give a freshly configured server its tenant registry.
///
/// Called once the brewing database exists -- from the setup page when there was none, or from
/// the server's start-up when the environment named one.  A standalone build has no accounts to
/// resolve a tenant from, so it stays in its pinned single-store mode.
#[cfg(feature = "auth")]
pub async fn after_configured(state: &crate::AppState, base_url: &str) {
    let Some(authority) = state.authority() else { return };
    if state.tenancy_object().is_some() {
        return;
    }
    let users = bt_tenant::namespace::users_directory(state.state_directory());
    let tenancy = match bt_tenant::Tenancy::new(
        authority.store().clone(),
        base_url,
        state.provision_database_url(),
        users,
        state.data_directory().to_path_buf(),
    ) {
        Ok(tenancy) => tenancy,
        Err(error) => {
            tracing::error!(%error, "could not make the tenant registry");
            return;
        }
    };
    if tenancy.backend() == bt_auth::brewery::Backend::Sqlite {
        tracing::warn!(
            "multi-tenant SQLite is supported, but a wrong handle opens the wrong file and \
             says nothing. Run PostgreSQL if the brewers on this server do not trust each other."
        );
    }
    state.install_tenancy(std::sync::Arc::new(tenancy.clone()));
    adopt_existing(state, &tenancy).await;
    resume_provisioning(&tenancy);
}

/// Finish breweries that a previous run left half-made, without holding up the first request.
///
/// A migration gives an account its brewery before the namespace exists, and a crash during
/// provisioning leaves the row saying so.  The library is made here rather than only when that
/// account next touches brewing data, so its status screen tells the truth from the start.
#[cfg(feature = "auth")]
fn resume_provisioning(tenancy: &bt_tenant::Tenancy) {
    let tenancy = tenancy.clone();
    tokio::spawn(async move {
        let Ok(breweries) = bt_auth::brewery::list(tenancy.auth()).await else { return };
        for brewery in breweries.into_iter().filter(|brewery| brewery.status == bt_auth::brewery::Status::Provisioning)
        {
            if let Err(error) = tenancy.provision(&brewery).await {
                tracing::error!(brewery = brewery.id, %error, "could not finish provisioning a brewery");
            }
        }
    });
}

/// Give a brewery to any account that is still without one.
///
/// This is what makes an upgrade from a server that existed before breweries change nothing for
/// anybody: the accounts keep brewing what they were brewing, in breweries named after them.
#[cfg(feature = "auth")]
async fn adopt_existing(state: &crate::AppState, tenancy: &bt_tenant::Tenancy) {
    let Some(authority) = state.authority() else { return };
    let Ok(accounts) = bt_auth::accounts::list(authority.store()).await else { return };
    let mut any_superuser = accounts.iter().any(|account| account.superuser);
    for account in accounts.into_iter().filter(|account| account.brewery_id.is_none()) {
        let brewery = match bt_auth::brewery::create(authority.store(), &account.username, tenancy.backend()).await {
            Ok(brewery) => brewery,
            Err(error) => {
                tracing::error!(account = account.id, %error, "could not give an account a brewery");
                continue;
            }
        };
        let _ = bt_auth::brewery::place_account(authority.store(), account.id, brewery.id).await;
        if !any_superuser {
            let _ = bt_auth::brewery::set_superuser(authority.store(), account.id, true).await;
            any_superuser = true;
        }
        if let Err(error) = tenancy.provision(&brewery).await {
            tracing::error!(account = account.id, %error, "could not provision an adopted brewery");
        }
    }
}

#[cfg(not(feature = "auth"))]
pub async fn after_configured(_state: &crate::AppState, _base_url: &str) {}

/// Make a [`Principal`] available to a handler that asks for one.
impl<S: Send + Sync> axum::extract::FromRequestParts<S> for Principal {
    type Rejection = crate::ApiError;

    async fn from_request_parts(parts: &mut axum::http::request::Parts, _state: &S) -> Result<Self, Self::Rejection> {
        // Put there by `guard`, which every data route goes through.  A handler that is reachable
        // without passing the guard cannot ask for a principal, which is the point: the guard is
        // not something a route can forget, it is something a route cannot do without.
        parts
            .extensions
            .get::<Principal>()
            .cloned()
            .ok_or_else(|| crate::ApiError::Internal("this route is not behind the session guard".to_owned()))
    }
}

/// Whether a method changes anything.
fn mutating(method: &axum::http::Method) -> bool {
    !matches!(*method, axum::http::Method::GET | axum::http::Method::HEAD | axum::http::Method::OPTIONS)
}

/// The store this request may use, from the authenticated account alone.
#[cfg(feature = "auth")]
async fn resolve_bound(state: &crate::AppState, principal: &Principal) -> crate::tenant::Bound {
    let Some(tenancy) = tenancy_of(state) else {
        return crate::tenant::Bound::Pinned;
    };
    let Some(account) = principal.account_id() else {
        return crate::tenant::Bound::Pinned;
    };
    match tenancy.for_account(account).await {
        Ok(store) => crate::tenant::Bound::Store(store.store().clone(), store.key().as_str().to_owned()),
        Err(error) => crate::tenant::Bound::Unavailable(error.to_string()),
    }
}

#[cfg(not(feature = "auth"))]
async fn resolve_bound(_state: &crate::AppState, _principal: &Principal) -> crate::tenant::Bound {
    crate::tenant::Bound::Pinned
}

/// Decide whether a request may proceed, and say who made it.
///
/// Wraps every data route in one place, which is what `PLAN.md` §3.3's fourth constraint asked
/// the routes to be grouped for. The standalone build runs the same code and passes every step,
/// because its [`Authority`] answers "the local brewer" and its principal may do everything.
pub async fn guard(
    axum::extract::State(state): axum::extract::State<crate::AppState>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;

    let (mut parts, body) = request.into_parts();

    let Some(authority) = state.authority() else {
        // A build with accounts that was never told where they live. Refusing everything is the
        // only safe reading: the alternative is a server that silently has no door.
        return crate::ApiError::Internal("authentication is not configured".to_owned()).into_response();
    };

    // Cross-site request forgery is checked before anything is looked up, so a forged request
    // cannot even cost a database round trip.
    if mutating(&parts.method) && !same_origin(&parts) {
        return crate::ApiError::Forbidden("that request did not come from this site".to_owned()).into_response();
    }

    if authority.needs_setup().await {
        return crate::ApiError::Unavailable("this server has no accounts yet".to_owned()).into_response();
    }

    let Some(principal) = authority.resolve(&parts).await else {
        return crate::ApiError::Unauthenticated.into_response();
    };

    // A `viewer` reads. Enforced here rather than per handler, so a new write route is covered
    // the day it is added rather than the day somebody remembers.
    if mutating(&parts.method) && !principal.may_write() {
        return crate::ApiError::Forbidden("this account may not change anything".to_owned()).into_response();
    }

    // Which brewery's library this request may touch.  It is resolved from the authenticated
    // account and from nothing else -- never a header, a query parameter or a cookie field --
    // and it is put in scope for the duration of the handler.
    let bound = resolve_bound(&state, &principal).await;

    let account = principal.account_id();
    parts.extensions.insert(principal);
    crate::tenant::scope_for(account, bound, next.run(axum::extract::Request::from_parts(parts, body))).await
}

/// Start the work that keeps the auth store from growing for ever.
///
/// The audit log is kept for `retain_days` and the rate limiter's tally for minutes. Both are
/// pruned on the way in and then once a day, which is often enough for a table whose oldest row
/// matters less the older it gets, and rare enough to be invisible.
///
/// Does nothing in the standalone build, which has neither table.
#[cfg(feature = "auth")]
pub fn start_housekeeping(authority: &Authority, retain_days: i64) {
    let store = authority.inner.store.clone();
    tokio::spawn(async move {
        let mut daily = tokio::time::interval(std::time::Duration::from_secs(24 * 60 * 60));
        loop {
            daily.tick().await;
            match bt_auth::audit::prune(&store, retain_days).await {
                Ok(0) => {}
                Ok(dropped) => tracing::info!(dropped, retain_days, "pruned the audit log"),
                Err(error) => tracing::error!(%error, "could not prune the audit log"),
            }
            if let Err(error) = bt_auth::rate_limit::prune(&store).await {
                tracing::error!(%error, "could not prune the login attempts");
            }
        }
    });
}

#[cfg(not(feature = "auth"))]
pub fn start_housekeeping(_authority: &Authority, _retain_days: i64) {}
