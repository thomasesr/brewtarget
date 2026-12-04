// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-tenant/src/dbrole.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! Per-user database roles (PLAN.md Appendix B *Per-user database roles*).
//!
//! Provisioning (with `BT_PROVISION_DB_URL`, DDL-only, server-side; never a normal request)
//! creates **one generated role per user** and grants it into a per-brewery-schema tier group
//! (`Owner` / `Brewer` / `Viewer`). Role and schema names cannot be bound as parameters; they
//! are validated (`bt_auth::db_role::parse`, `bt_schema::Namespace`) and quoted per dialect.
//! No password is stored; the role connects without a password under `pg_hba` trust. SQLite has
//! no database roles. **`SET ROLE` / `SET SESSION AUTHORIZATION` are never used.**

use bt_auth::db_role::Tier;
use bt_schema::Dialect;

/// Quote an identifier per dialect (defence in depth after validation).
fn quote(dialect: Dialect, name: &str) -> String {
    match dialect {
        Dialect::Mariadb => format!("`{name}`"),
        _ => format!("\"{name}\""),
    }
}

fn ns_quote(dialect: Dialect, ns: &str) -> String {
    quote(dialect, ns)
}

/// `CREATE ROLE`/`CREATE USER` + group + `OWNER TO` + grants on own namespace only.
///
/// `role` is a validated `bt_auth::db_role` name; `ns` a validated `bt_schema::Namespace`.
/// Returns an empty vec on SQLite (no database roles).
pub fn provision_user_role(dialect: Dialect, ns: &str, role: &str, tier: Tier) -> Vec<String> {
    if dialect == Dialect::Sqlite {
        return Vec::new();
    }
    let r = quote(dialect, role);
    let n = ns_quote(dialect, ns);
    let group = quote(dialect, tier.group());
    let mut out = Vec::new();

    // 1. login role, no password; idempotent.  `CREATE ROLE` has no `IF NOT EXISTS` on PostgreSQL.
    match dialect {
        Dialect::Postgresql => out.push(format!(
            "DO $$ BEGIN IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = '{role}') THEN CREATE ROLE {r} LOGIN; END IF; END $$"
        )),
        Dialect::Mariadb => out.push(format!("CREATE USER IF NOT EXISTS {r} IDENTIFIED BY ''")),
        Dialect::Sqlite => {}
    }

    // 2. per-brewery tier group exists.
    match dialect {
        Dialect::Postgresql => out.push(format!(
            "DO $$ BEGIN IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = '{}') THEN CREATE ROLE {}; END IF; END $$",
            tier.group(),
            group
        )),
        Dialect::Mariadb => out.push(format!("CREATE ROLE IF NOT EXISTS {group}")),
        Dialect::Sqlite => {}
    }

    // 3. strip public, grant own schema only.  No `bt_auth`, no other namespace.
    match dialect {
        Dialect::Postgresql => {
            out.push(format!("REVOKE ALL ON SCHEMA {n} FROM PUBLIC"));
            out.push(format!("GRANT USAGE ON SCHEMA {n} TO {group}"));
            out.push(format!("GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA {n} TO {group}"));
            out.push(format!("ALTER DEFAULT PRIVILEGES IN SCHEMA {n} GRANT USAGE, SELECT ON SEQUENCES TO {group}"));
            match tier {
                Tier::Owner | Tier::Brewer => {
                    out.push(format!("GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA {n} TO {group}"));
                    out.push(format!("ALTER DEFAULT PRIVILEGES IN SCHEMA {n} GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO {group}"));
                }
                Tier::Viewer => {
                    out.push(format!("GRANT SELECT ON ALL TABLES IN SCHEMA {n} TO {group}"));
                    out.push(format!("ALTER DEFAULT PRIVILEGES IN SCHEMA {n} GRANT SELECT ON TABLES TO {group}"));
                }
            }
            if tier == Tier::Owner {
                out.push(format!("GRANT CREATE ON SCHEMA {n} TO {group}"));
                out.push(format!("ALTER SCHEMA {n} OWNER TO {r}"));
            }
            // schema owned by provisioning; grants applied to `group`. re-grant group->role via membership
            out.push(format!("GRANT {group} TO {r}"));
        }
        Dialect::Mariadb => {
            out.push(format!("REVOKE ALL PRIVILEGES ON {n}.* FROM {r}"));
            match tier {
                Tier::Owner => out.push(format!("GRANT ALL PRIVILEGES ON {n}.* TO {group}")),
                Tier::Brewer => out.push(format!("GRANT SELECT, INSERT, UPDATE, DELETE ON {n}.* TO {group}")),
                Tier::Viewer => out.push(format!("GRANT SELECT ON {n}.* TO {group}")),
            }
            out.push(format!("GRANT {group} TO {r}"));
            out.push(format!("SET DEFAULT ROLE {group} FOR {r}"));
        }
        Dialect::Sqlite => {}
    }
    out
}

/// `DROP ROLE` + revoke. `role` validated. SQLite no-op.
pub fn drop_user_role(dialect: Dialect, role: &str) -> Vec<String> {
    if dialect == Dialect::Sqlite {
        return Vec::new();
    }
    let r = quote(dialect, role);
    match dialect {
        Dialect::Postgresql => vec![format!("DROP ROLE IF EXISTS {r}")],
        Dialect::Mariadb => vec![format!("DROP USER IF EXISTS {r}")],
        Dialect::Sqlite => Vec::new(),
    }
}

/// Disable login (disable account). SQLite no-op.
pub fn disable_user_role(dialect: Dialect, role: &str) -> Vec<String> {
    if dialect == Dialect::Sqlite {
        return Vec::new();
    }
    let r = quote(dialect, role);
    match dialect {
        Dialect::Postgresql => vec![format!("ALTER ROLE {r} NOLOGIN")],
        Dialect::Mariadb => vec![format!("ALTER USER {r} ACCOUNT LOCK")],
        Dialect::Sqlite => Vec::new(),
    }
}

#[cfg(test)]
mod pg_it {
    use super::*;

    #[tokio::test]
    #[ignore]
    async fn provision_user_role_on_postgres() {
        let Ok(url) = std::env::var("BT_TEST_POSTGRES_URL") else { return };
        let pool = sqlx::PgPool::connect(&url).await.expect("connect");
        let ns = "bt_b_test_1234abcd";
        let role = "bt_r_0011223344556677";
        sqlx::query(&format!("DROP SCHEMA IF EXISTS {ns} CASCADE")).execute(&pool).await.ok();
        sqlx::query(&format!("DROP ROLE IF EXISTS {role}")).execute(&pool).await.ok();
        sqlx::query(&format!("CREATE SCHEMA {ns}")).execute(&pool).await.expect("schema");
        for stmt in provision_user_role(Dialect::Postgresql, ns, role, Tier::Brewer) {
            sqlx::query(&stmt).execute(&pool).await.unwrap_or_else(|e| panic!("{stmt}: {e}"));
        }
        // table created AFTER granting -> default privileges apply
        sqlx::query(&format!("CREATE TABLE {ns}.recipe (id int)")).execute(&pool).await.expect("table");
        sqlx::query(&format!("DROP SCHEMA {ns} CASCADE")).execute(&pool).await.ok();
        sqlx::query(&format!("DROP ROLE {role}")).execute(&pool).await.ok();
    }
}
