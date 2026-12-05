// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-tenant/tests/postgres.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! The same isolation, on PostgreSQL, where a namespace is a schema rather than a file.
//!
//! Kept out of the default run because it needs a server: set `BT_TEST_POSTGRES_URL` to a database
//! this test may make schemas in.

use std::collections::BTreeSet;

use bt_auth::brewery::{self, Backend};
use bt_auth::{NewAccount, Role, Secret};
use bt_schema::Namespace;
use bt_store::{Store, dispatch};
use bt_tenant::Tenancy;
use tokio::task::JoinSet;

fn database() -> Option<String> {
    std::env::var("BT_TEST_POSTGRES_URL").ok().filter(|url| !url.is_empty())
}

/// Every per-user role currently on the server, so a test can tell what it added.
async fn db_roles(admin: &Store) -> BTreeSet<String> {
    dispatch!(admin, |pool| {
        sqlx::query_scalar("SELECT rolname FROM pg_roles WHERE rolname LIKE 'bt_r_%'").fetch_all(pool).await
    })
    .expect("list the database roles")
    .into_iter()
    .collect()
}

#[tokio::test]
async fn concurrent_first_requests_make_exactly_one_database_role() {
    let Some(url) = database() else {
        eprintln!("BT_TEST_POSTGRES_URL is not set; skipping");
        return;
    };
    let tag = format!(
        "bt_test_{}_{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("a clock").as_nanos()
    );
    let auth_schema = format!("{tag}_auth");

    let admin = Store::connect(&url).await.expect("the test database");
    admin.create_namespace(&Namespace::Named(auth_schema.clone())).await.expect("the auth schema");
    let auth_url = format!("{url}?options=-c%20search_path%3D{auth_schema}");
    let auth = bt_auth::AuthStore::connect(&auth_url).await.expect("the auth store");
    auth.prepare().await.expect("the auth tables");

    let users = std::env::temp_dir().join(format!("{tag}-users"));
    let tenancy =
        Tenancy::new(auth.clone(), &url, None, users, std::env::temp_dir()).expect("tenancy").with_seed(false);
    let brewery = brewery::create(&auth, "Probe", Backend::Postgres).await.expect("a brewery");
    let account = bt_auth::accounts::create(
        &auth,
        NewAccount {
            username: format!("probe-{tag}"),
            email: None,
            display_name: None,
            password: Secret::new("a long enough probe password"),
            role: Role::Admin,
        },
    )
    .await
    .expect("an account");
    bt_auth::brewery::place_account(&auth, account.id, brewery.id).await.expect("put it in the brewery");
    tenancy.provision(&brewery).await.expect("provision the brewery");

    let before = db_roles(&admin).await;
    let mut requests = JoinSet::new();
    for _ in 0..8 {
        let tenancy = tenancy.clone();
        let account = account.id;
        requests.spawn(async move { tenancy.for_account(account).await.map(|_| ()) });
    }
    while let Some(result) = requests.join_next().await {
        result.expect("the task").expect("every first request must bind its store");
    }
    let made: Vec<String> = db_roles(&admin).await.difference(&before).cloned().collect();
    assert_eq!(made.len(), 1, "concurrent first requests made more than one role: {made:?}");

    let stored = bt_auth::accounts::by_id(&auth, account.id).await.unwrap().unwrap().db_role;
    assert_eq!(stored.as_deref(), Some(made[0].as_str()), "the stored role is not the one that was made");

    for role in &made {
        let owned = format!("DROP OWNED BY \"{role}\" CASCADE");
        let _ = dispatch!(admin, |pool| { sqlx::query(&owned).execute(pool).await.map(|_| ()) });
        let drop = format!("DROP ROLE IF EXISTS \"{role}\"");
        let _ = dispatch!(admin, |pool| { sqlx::query(&drop).execute(pool).await.map(|_| ()) });
    }
    admin.drop_namespace(&Namespace::Named(auth_schema)).await.expect("clean up the auth schema");
}

#[tokio::test]
async fn two_schemas_never_see_each_others_rows_and_dropping_one_leaves_the_other() {
    let Some(url) = database() else {
        eprintln!("BT_TEST_POSTGRES_URL is not set; skipping");
        return;
    };
    let tag = format!(
        "bt_test_{}_{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("a clock").as_nanos()
    );
    let auth_schema = format!("{tag}_auth");

    let admin = Store::connect(&url).await.expect("the test database");
    admin.create_namespace(&Namespace::Named(auth_schema.clone())).await.expect("the auth schema");

    let auth_url = format!("{url}?options=-c%20search_path%3D{auth_schema}");
    let auth = bt_auth::AuthStore::connect(&auth_url).await.expect("the auth store");
    auth.prepare().await.expect("the auth tables");

    let users = std::env::temp_dir().join(format!("{tag}-users"));
    let tenancy =
        Tenancy::new(auth.clone(), &url, None, users, std::env::temp_dir()).expect("tenancy").with_seed(false);

    let alpha = brewery::create(&auth, "Alpha", Backend::Postgres).await.expect("alpha");
    let beta = brewery::create(&auth, "Beta", Backend::Postgres).await.expect("beta");
    tenancy.provision(&alpha).await.expect("provision alpha");
    tenancy.provision(&beta).await.expect("provision beta");

    let one = tenancy.open(&brewery::by_id(&auth, alpha.id).await.unwrap().unwrap()).await.expect("open alpha");
    let two = tenancy.open(&brewery::by_id(&auth, beta.id).await.unwrap().unwrap()).await.expect("open beta");

    for (store, said) in [(&one, "alpha"), (&two, "beta")] {
        let store = store.store();
        dispatch!(store, |pool| {
            sqlx::query("CREATE TABLE IF NOT EXISTS tenant_probe (said TEXT)").execute(pool).await.map(|_| ())
        })
        .expect("make a probe");
        let sql = store.placeholders("INSERT INTO tenant_probe (said) VALUES (?)");
        dispatch!(store, |pool| { sqlx::query(&sql).bind(said).execute(pool).await.map(|_| ()) })
            .expect("write a probe");
    }

    for (store, expected) in [(&one, "alpha"), (&two, "beta")] {
        let store = store.store();
        let found: Vec<String> =
            dispatch!(store, |pool| { sqlx::query_scalar("SELECT said FROM tenant_probe").fetch_all(pool).await })
                .expect("read the probe");
        assert_eq!(found, vec![expected.to_owned()], "a tenant saw another tenant's row");
    }

    tenancy.deprovision(&alpha).await.expect("drop alpha");
    let two = tenancy.open(&brewery::by_id(&auth, beta.id).await.unwrap().unwrap()).await.expect("open beta again");
    let still: Vec<String> =
        dispatch!(two.store(), |pool| { sqlx::query_scalar("SELECT said FROM tenant_probe").fetch_all(pool).await })
            .expect("beta still works");
    assert_eq!(still, vec!["beta".to_owned()]);
    let gone: Option<String> = dispatch!(admin, |pool| {
        sqlx::query_scalar("SELECT schema_name FROM information_schema.schemata WHERE schema_name = $1")
            .bind(&alpha.namespace)
            .fetch_optional(pool)
            .await
    })
    .expect("ask about the dropped schema");
    assert_eq!(gone, None, "the dropped namespace is still there");

    tenancy.deprovision(&beta).await.expect("drop beta");
    drop(one);
    drop(two);
    drop(tenancy);
    drop(auth);
    admin.drop_namespace(&Namespace::Named(auth_schema)).await.expect("clean up the auth schema");
}
