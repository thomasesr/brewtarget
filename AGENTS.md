# CLAUDE.md

Guidance for Claude Code working in this repository.

## What this repo is

A fork of [Brewtarget](https://github.com/Brewtarget/brewtarget), a Qt6/C++ desktop
brewing-recipe application. **The fork's objective is to port it to a
web application with no Qt and no Boost dependency**, keeping the
existing database schema byte-compatible so existing user databases open unchanged.

Target stack: **Rust** throughout — an axum backend (HTTP + JSON API + persistence) and
a **Dioxus** interface, shipped as a Docker container. The interface renders to a
browser, and the same components build as a desktop or mobile application. There is no
Node and no npm anywhere in the build.

**Current stage: Stage 1 is feature-complete through Phase 8m; Stage 2 Phase 10
(authentication) is being built now** in `rust/crates/bt-auth`. Per-user isolation
(Phase 11, `bt-tenant`) is still designed-not-started, and the server still runs
single-user until the API layer is wired up. Respect the four forward-compat
constraints in `PLAN.md` §3.3, repeated as porting rules 7–9 below; the Stage 2
security rules below are **in force** for anything under `bt-auth`. See `PLAN.md` for the full porting plan,
phase order, and acceptance criteria. **Read `PLAN.md` before starting any port work.**

## Two trees live side by side

| Path | Status | Rule |
| --- | --- | --- |
| `src/`, `ui/`, `CMakeLists.txt`, `meson.build` | **Legacy / reference** | Read freely. Do **not** add features. Edit only to fix a porting-blocker or to extract canonical data. |
| `rust/` | New backend | All new server code. |
| `rust/crates/bt-ui/` | New frontend | All new UI code. Builds for `wasm32`, so it must not depend on `bt-store` or `bt-format`. |
| `rust/crates/bt-web/` | Browser entry point | Four lines; `dx build --platform web`. |
| `tools/` | Port tooling | Extractors/codegen that read `src/` and emit Rust/SQL/TS. |
| `data/`, `schemas/`, `testData/` | **Shared, authoritative** | Used by both trees. Do not rewrite; both trees must agree with these. |

The legacy tree is the **specification**. When Rust behaviour and C++ behaviour
disagree, the C++ is right unless `PLAN.md` says otherwise.

## Authoritative sources (do not re-derive by hand)

- **Database schema** — `src/database/ObjectStoreTyped.cpp`. Tables are declared as
  `PRIMARY_TABLE<T>` / `JUNCTION_TABLES<T>` specialisations with explicit column
  names, types, foreign keys and enum mappings. Parse it; never hand-transcribe.
- **SQL dialect differences** — `src/database/Database.cpp:74` (`DbNativeVariants`).
  Currently SQLite + PostgreSQL. MariaDB is a new third variant to be added.
- **Schema version + migrations** — `src/database/DatabaseSchemaHelper.cpp`.
  `latestVersion = 23`; `migrate_to_N()` functions carry the upgrade SQL.
- **Units and physical quantities** — `src/measurement/`.
- **Brewing maths** — `src/calculations/` plus `src/model/Recipe.cpp`.
- **File formats** — `schemas/` (BeerXML XSD, BeerJSON 1.0, `.beer`) and
  `src/serialization/`.
- **Seed content** — `data/DefaultContent*.{xml,json,beer}` and
  `data/default_db.sqlite`.
- **Behavioural oracle** — `src/unitTests/`. Every ported module must have a Rust
  test mirroring the corresponding C++ test, with the same expected values.

## The interface

`bt-ui` is Dioxus. Three things follow from that and are easy to get wrong:

- **It builds for `wasm32-unknown-unknown`.** So it may depend on `bt-measure`,
  `bt-model` and `bt-calc`, and must not depend on `bt-store` or `bt-format` — both pull
  in `getrandom`, which refuses to build for that target. Reading files and touching the
  database are the server's job; the interface asks over HTTP.
- **The model and the arithmetic are shared, not restated.** A recipe's figures are
  worked out by `bt-calc` in the browser as it is edited. Never write a second copy of a
  formula or a struct for the interface to use.
- **Styling is plain CSS** in `bt-ui/assets/`. A utility framework would mean a Node
  toolchain, which is the thing this avoids.

### Forms offer choices, not blank boxes

**A field whose valid values are a known set is a control that only offers that set.** Never
a text box the brewer has to spell into. The Qt dialogs work this way and so must these:

| What the field holds | What it is |
| --- | --- |
| An enumerated column (`stage`, `ftype`, `form`) | `select` of its values, stored spelling in, shown name out |
| A row of another table (`style_id`, `equipment_id`) | `select` of those rows, by name, storing the key |
| A unit (`unit`) | `select` from `bt-measure`, not typed |
| Yes or no | a checkbox -- unticked is false, which is how an unset flag already reads |
| A number | `inputmode="decimal"`, never `type="number"` -- see below |
| A date | `type="date"` |
| A name, a note, free prose | a text box, which is the only case that earns one |

The catalogue and ingredient editors are built from the schema and go through
`editor::FieldControl`, which decides all of the above from the column. A field that renders
wrongly there is nearly always a column whose `choices` were never extracted -- fix the
extractor, not the screen.

The hand-written forms -- the brew log, a stock purchase, scaling, the tools -- choose their
own controls, so the table above is a rule they have to be *held to* rather than one they get
for free. When adding a field to one, check it against the table.

A form also has to say why it will not accept something, and that message is a catalogue
message like any other: `scale-batch-not-a-number`, not a sentence in the source.

Two rules follow from it:

- **A number input is `type="text"` with `inputmode="decimal"`.** A browser renders the inside
  of `type="number"` in *its own* locale, so a figure the interface wrote as `25.55` appears
  as `25,55` on a Brazilian machine and disagrees with the line beside it. Parsing accepts
  either separator; `format::decimal` decides which one is written.
- **The stored value and the shown value are two different strings.** A `select` stores
  `add_to_mash` and shows "Mash"; it never stores what was shown.

Desktop and mobile builds render the same components and are not yet written. Desktop
needs a system WebView (`webkit2gtk-4.1` on Linux), which is **not** installed here, so
those targets cannot be built or verified in this environment — only the web one can.

## Toolchain available in this environment

`cargo`, `rustc`, `dx` (the Dioxus CLI), `g++`, `psql`, `python3`.
**Missing: `cmake`, `meson`, Qt6, `sqlite3` CLI.** The legacy C++ app therefore
**cannot be built or run here** — do not attempt it or propose it as a verification
step. To inspect `.sqlite` files use `python3 -c "import sqlite3; ..."`.

## Commands

Backend (once `rust/` exists):

```
cargo build --workspace
cargo test  --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
```

Frontend:

```
dx serve  --package bt-web            # with hot reload, proxying to a running bt-server
dx build  --package bt-web --release  # -> rust/target/dx/bt-web/release/web/public
cargo test -p bt-ui
```

Point the server at the result with `BT_ASSETS_DIR`.

Full stack:

```
docker compose up --build              # sqlite, single container
docker compose --profile postgres up   # external postgres
docker compose --profile mariadb  up   # external mariadb
```

## The test server

A running deployment lives at **`/home/dev/brewtarget-test/`**, outside the repository and
not in git. It serves the browser build on port 80 of this machine. The three scripts there
are the whole deployment; there is no container, no systemd unit and no CI step.

| Script | What it does |
| --- | --- |
| `deploy.sh` | Rebuild **both** halves, stop the server, swap binary + assets, start it again. This is the one to run after changing code. |
| `restart.sh` | Stop and start the running build. Rebuilds nothing; the database is left alone. |
| `run.sh` | Sets the environment and `exec`s `bt-server`. Called by the other two, not directly. |

```
/home/dev/brewtarget-test/deploy.sh    # after any change to rust/
/home/dev/brewtarget-test/restart.sh   # config-only change, or the process died
```

`deploy.sh` builds before it kills anything, so a build failure leaves the running server
untouched. It ends by printing the last lines of `server.log`.

Contents of the directory: `bt-server` (the deployed binary), `assets/` (the deployed wasm
build), `brewtarget.sqlite` (the test database), `auth.sqlite` (accounts and per-user
preferences), `server.log`. An old `preferences.json` may still be present; it is ignored, since
options now live per account in `bt_auth` and appearance lives in the browser cookie.

### Environment it runs under

Set by `run.sh`; `deploy.sh` and `restart.sh` inherit it.

| Variable | Value | Note |
| --- | --- | --- |
| `BT_DB_URL` | `sqlite:///home/dev/brewtarget-test/brewtarget.sqlite` | Test database. Not the repo's seed. |
| `BT_DATA_DIR` | `/home/dev/git/brewtarget/data` | Read straight from the working tree, so shipped content changes need no redeploy. |
| `BT_ASSETS_DIR` | `/home/dev/brewtarget-test/assets` | The copied `dx` output, not `rust/target/`. |
| `BT_STATE_DIR` | `/home/dev/brewtarget-test` | Where `brewtarget.toml` and the SQLite auth store are written; no `preferences.json`. |
| `BT_BIND` | `0.0.0.0` | See the warning below. |
| `BT_PORT` | `80` | Works as an unprivileged user because the host has `net.ipv4.ip_unprivileged_port_start = 0`. |

### Rebuild both halves

The server and the interface are separate builds. Rebuilding only one is the easiest mistake
to make here, and the symptom is a fix that appears not to have worked — a stale `assets/`
serves the old UI against a new binary. `deploy.sh` exists so this cannot happen; prefer it
over running `cargo build` and copying by hand.

### Security

**This deployment has no authentication**, and `BT_BIND` is deliberately `0.0.0.0`, so
anything that can route to this machine on port 80 has full read, write, export and delete
access to the test database. That is an accepted choice for a box on a private network and
**must not be copied anywhere reachable from outside it**. It does not relax the rule in
*Security posture* below: the server still defaults to `127.0.0.1`, and this one overrides it
in its own start script rather than in the code. Authentication is Stage 2 — `PLAN.md`
Appendix A.

### Checking it came up

```
pgrep -af brewtarget-test/bt-server          # the running process
curl -s -o /dev/null -w '%{http_code}\n' http://127.0.0.1/
tail -n 20 /home/dev/brewtarget-test/server.log
```

A healthy start logs `database ready schema_version=23`, `default content already loaded`
and `listening address=0.0.0.0:80`.

## Porting rules

1. **Schema is frozen.** Column names, types, nullability and foreign keys must match
   what the C++ produces for schema v23. New columns require a new migration and a
   bump of the schema version in *both* trees.
2. **Generate, don't transcribe.** Schema DDL, enum string mappings and model structs
   come from `tools/` extractors run against `src/`. Check the generated output into
   git so builds are hermetic, and note the generator in a header comment.
3. **Port maths literally first.** Keep the C++ variable names, formula shape and
   magic constants in the first Rust pass. Refactor only after the mirrored test
   passes. Brewing formulas are full of empirical constants — a "cleaner" rearrangement
   silently changes results.
4. **Floating point.** Compare with the same tolerance the C++ test uses. Do not
   substitute exact equality.
5. **No Qt types in the public Rust API.** `QVariant`-shaped dynamic property access
   is a Qt artefact; model it with typed structs and `serde`, not a dynamic bag.
6. **Units stay in the model.** Values are stored canonically (SI-ish) in the DB and
   converted only at the presentation edge, exactly as `src/measurement/` does.
7. **No ownership columns, ever.** Do not add `user_id` / `owner_id` to a ported
   table and do not add a tenant predicate to a query. Stage 2 isolates users by
   giving each a separate store (SQLite file / PostgreSQL schema / MariaDB database),
   which also keeps every store a complete, desktop-openable Brewtarget database. If
   a query looks like it needs a tenant predicate, the design is wrong.
8. **Every repository is built from an explicit store handle.** No global pool, no
   `static CURRENT_DB`, no ambient "current database". A function that reaches brewing
   data without being handed a store is a bug. Stage 2 then only changes where the
   handle comes from.
9. **Generated DDL takes the target namespace as a parameter** and never hardcodes
   `public` or a fixed database name — even though Stage 1 always passes the default.
   Likewise, keep `bt-api` routes grouped so a session layer can wrap them later
   without touching handlers.
10. **Licence.** Brewtarget is GPLv3. New files in `rust/` carry a GPLv3
   header and preserve the upstream copyright line when the file is a port of a
   specific C++ file; name that file in the header.

## Security posture

**Stage 1 ships with no authentication.** Anyone who can reach the port has full
read/write control of the database and can export or wipe it. Therefore:

- The server binds to `127.0.0.1` by default. `BT_BIND` must be set deliberately to
  change that, and the server logs a prominent warning when it is not loopback.
- Do not publish the container port beyond the host, and do not deploy Stage 1 to a
  shared or public network. Wait for Stage 2.
- Do not paper over this with a hardcoded password, a shared secret, or an IP
  allowlist invented ad hoc. If auth is needed, that is Stage 2 — say so rather than
  improvising one.

### The `auth` feature

Authentication is a Cargo feature on `bt-server` and `bt-api`, **on by default**. The
unsafe choice is the one that has to be asked for, the same way the server binds to
loopback unless told otherwise.

```
cargo build -p bt-server --release                        # with accounts
cargo build -p bt-server --release --no-default-features  # standalone, no auth compiled in
```

The standalone build has no accounts, no sessions and no Argon2 in the binary. It is
the right build for one brewer on one machine and for the eventual desktop
application, which must not show a login page. It is the wrong build for anything
reachable by someone else. The server says which one it is at startup, every time.

**`#[cfg(feature = "auth")]` lives in `bt-api/src/principal.rs` and nowhere else.** CI
fails the build if it appears anywhere else under `crates/*/src`. The way
conditionally-compiled authentication goes wrong is that the gate spreads into the
handlers, and one build quietly loses a check that the other build's tests still
cover. A handler never asks whether authentication is compiled in — it asks a
`Principal` what the caller may do (`may_write()`, `is_admin()`, `account_id()`), and
both builds answer truthfully. Add a capability to `Principal` rather than a `cfg` to
a handler.

CI builds, clippies and tests both configurations. A configuration nobody compiles is
a configuration that stops compiling, and this one is a security boundary.

**Routes outside the guard.** `/healthz`, `/api/auth/status` and the `/api/auth/*`
routes are reachable without a session, because each is something you need before you
have one. Everything under `/api` goes through `principal::guard`, which checks CSRF,
first-run setup, the session and the write role in that order. The layers inside it —
`lock_guard` and `version_guard` — see the path with `/api` already stripped, because
they are applied inside the nest so the session resolves before they do.

Adding a route outside that group is a decision to make it public. There is no way to
do it by accident: a handler that asks for a `Principal` and is not behind the guard
fails its own request rather than running without one.

**One writable directory.** `--config <dir>` (or `-c`) names where everything the server
writes lives: `brewtarget.toml`, `auth.sqlite`, and any SQLite database the setup page
is asked to make. It overrides `BT_STATE_DIR`, because somebody typing it is being
more specific than an environment set up for them. A container mounts a volume there:

```
docker run -v brewtarget:/config brewtarget --config /config
```

Precedence throughout is **command line → environment → config file → default**. An
argument the server does not understand is refused rather than ignored: one quietly
dropped is a server doing something other than what it was told, with no way for the
person who typed it to find out.

**Environment:** `BT_AUTH_DB_URL` (its own database, never the brewing one),
`BT_DEV_INSECURE=1` (drops `Secure` from the cookie — local HTTP only),
`BT_TRUST_PROXY=1` (believe `X-Forwarded-For`; off by default because the rate
limiter counts failures by address), `BT_AUDIT_RETAIN_DAYS` (365; the log records
addresses, which are personal data in most places this will run).

**The audit log is append-only.** Write through `bt_auth::audit::record` and nothing
else. It records session, account and coarse library events — never per-field edits,
which would be a row per keystroke and would put brewing data in the one store shared
across tenants. `session_ref` is stored but never served: it is the value sessions
are looked up by.

The same switch eventually gates tenancy: with no account there is nothing to resolve
a tenant from, so a build without `auth` is the pinned single-store mode of `PLAN.md`
§5.

### Stage 2 rules

**The authentication rules are in force** — `bt-auth` exists and implements them. The
tenancy rules (namespace keys, pool keying, `search_path`, the two roles) are still
ahead of the code: Phase 11 has not started, so treat them as the specification to
build to rather than as something to work around. Breaking one of these is a
vulnerability, not a style nit.

- Passwords are hashed with **Argon2id** only. Never MD5, SHA-*, or an unsalted hash.
  Never store or log a plaintext password.
- Session cookies carry an opaque random token; the database stores only its SHA-256.
  Never put user identity, role or expiry in the cookie itself.
- Cookies are always `HttpOnly` + `SameSite=Lax`, and `Secure` unless
  `BT_DEV_INSECURE=1` is explicitly set for local HTTP development.
- Every state-changing request is checked for a same-origin `Origin` /
  `Sec-Fetch-Site`. Do not add a route that mutates state on `GET`.
- Authorisation is enforced **server-side on every route**. Hiding a button in the
  frontend is a usability affordance, never an access control.
- Login failures return one generic message. Do not leak whether an account exists,
  is locked, or has the wrong password.
- Passwords, tokens, and the `Cookie` / `Authorization` headers are redacted by the
  logging layer. Do not add a `Debug`/`Display` impl that prints them; use a redacting
  wrapper type for secrets.
- Secrets come from files or a secret store (`BT_ADMIN_PASSWORD_FILE`), never from an
  inline environment variable and never committed.
- There is no default password anywhere. A fresh install blocks on a first-run setup
  page until an admin is created.
- **Namespace identifiers are the one place a tenant value reaches SQL as text**,
  because schema and database names cannot be bound as parameters. Keys are
  server-generated 128-bit hex, never derived from a username or email; they are
  validated against `^bt_u_[0-9a-f]{32}$` in a single choke-point function
  immediately before interpolation, and quoted per dialect. Do not add a second code
  path that builds DDL.
- **Connection pools are keyed strictly by namespace key.** Handing a pool to a
  request bound to another tenant is a cross-user data leak — the most severe failure
  this system can have.
- On PostgreSQL the `search_path` is pinned in the connection string at connect time.
  **Never issue `SET search_path` at runtime**; a recycled pooled connection would
  then carry another tenant's path.
- Two database roles: `BT_DB_URL` has DML rights only, `BT_PROVISION_DB_URL` has the
  DDL rights used solely by provisioning and migration. Do not run normal requests
  with the provisioning role.
- The tenant for a request is always re-derived from the authenticated account. Never
  read it from a header, query parameter, request body, or cookie field.

See `PLAN.md` Appendix A and Appendix B for the full designs and the test lists that
prove them.

## Conventions

- SQL identifiers are `snake_case`; SQL keywords upper case.
- Rust crates are named `bt-*`; modules mirror the C++ directory they came from
  (`src/calculations/IbuMethods.cpp` → `bt-calc/src/ibu.rs`).
- Every ported file gets a header comment: `Ported from src/<path> @ <git-sha>`.
- Commits: Conventional Commits. Scope by crate (`feat(bt-calc): ...`).
- Branch: work lands on `develop`. `main` tracks upstream Brewtarget.

## Watch out for

- `data/default_db.sqlite` is an **old-schema** seed (it still has `hop_in_recipe`,
  `yeast_in_recipe`, …). It is migrated forward on first load. Do not treat its table
  list as the v23 schema.
- `migrate_to_20` and `migrate_to_21` are large data transformations, not plain DDL.
  They need real porting, not SQL copy-paste.
- Boost appears in two unrelated roles: JSON (`boost/json`) and networking
  (`boost/asio`, `boost/beast`, used by the release checker). Both disappear in the
  Rust port; do not look for a single replacement.
- **MariaDB has no schema-vs-database distinction** — `CREATE SCHEMA` is a synonym
  for `CREATE DATABASE`. Relevant in Stage 2: PostgreSQL's "schema per user" maps onto
  "database per user" on the same MariaDB server. Same isolation, different DDL verb,
  different way of selecting the namespace on connect.
- `data/DefaultContent*` is ~1.6 MB of source files (820 KB as a built SQLite). In
  Stage 2 that is seeded into every per-user store, so provisioning will need to be a
  background job — another reason seeding must stay a callable function, not something
  welded into server startup.
- `src/model/` uses deep CRTP/template inheritance (`IngredientBase`, `StepBase`,
  `StockPurchaseBase`, …). The shared columns live in `*_COMMON_FIELDS` vectors in
  `ObjectStoreTyped.cpp` — resolve those when extracting a table's real column list.
