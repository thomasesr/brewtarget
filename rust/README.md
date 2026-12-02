# The Rust port

Brewtarget as a web application: an [axum](https://github.com/tokio-rs/axum) server and a
[Dioxus](https://dioxuslabs.com/) interface, with **no Qt and no Boost**, shipped as one
binary and a directory of static files.

The existing database schema is kept byte-compatible, so a `brewtarget.sqlite` written by the
Qt application opens here unchanged and goes on working in the Qt application afterwards.

> **Status: Stage 1 — porting.** Single user, no authentication, no per-user isolation. The
> server binds to loopback by default for exactly that reason. See [`../PLAN.md`](../PLAN.md)
> for the phases and [`../AGENTS.md`](../AGENTS.md) for the rules the port works under.

## Why it is shaped like this

Two decisions explain most of the layout.

**The legacy tree is the specification.** `../src/` stays in the repository and is read, not
edited. Where the Rust and the C++ disagree, the C++ is right. Anything declarative — the
schema, the units, the enum spellings, the field labels, the file-format mappings — is
*extracted* from it by [`../tools/`](../tools/README.md) rather than retyped, so a mistake is
a bug in one extractor instead of a typo nobody notices for a year.

**The arithmetic is written once and runs in both places.** `bt-calc` compiles to native code
on the server and to `wasm32` in the browser. A recipe's gravity moves as you type because the
browser is running the same function the server would, not a second implementation of it that
drifts. This is the only reason WebAssembly earns its place here.

## The crates

| Crate | Lines | What it is |
| --- | ---: | --- |
| `bt-measure` | 575 | Units, physical quantities, conversions. From `src/measurement/`. |
| `bt-schema` | 1,228 | The 39 tables, the three SQL dialects, the migrations to schema 24. |
| `bt-model` | 13,466 | The domain: one row struct per table, plus the enums. Mostly generated. |
| `bt-calc` | 5,446 | Gravity, ABV, IBU, colour, mash, brew day instructions. From `src/calculations/`. |
| `bt-store` | 6,053 | Persistence. Replaces `ObjectStore`. SQLite, PostgreSQL, MariaDB. |
| `bt-format` | 2,655 | BeerXML, BeerJSON and `.beer` in and out. From `src/serialization/`. |
| `bt-api` | 5,055 | The HTTP JSON API, and the OpenAPI description of itself. |
| `bt-server` | 206 | The binary: configuration, database readiness, static files. |
| `bt-ui` | 14,387 | The interface. See [its own README](crates/bt-ui/README.md). |
| `bt-web` | 19 | Four lines that mount `bt-ui` in a browser. |

Each crate's `lib.rs` names the C++ directory it came from.

### What depends on what

```
shared core          bt-measure ──> bt-model ──> bt-calc
(native and wasm32)

the server           bt-schema ─┐
(native only)        bt-format ─┴─> bt-store ──> bt-api ──> bt-server

the browser          bt-ui ──> bt-web
(wasm32)
```

Both ends build on the shared core. The server adds persistence and file formats on top of
it; the browser adds nothing to it at all.

`bt-ui` depends on `bt-measure`, `bt-model` and `bt-calc` — and on **nothing else from this
workspace**. It must not depend on `bt-store` or `bt-format`: both pull in `getrandom`, which
refuses to build for `wasm32-unknown-unknown`.

Reading files and touching the database are the server's job; the interface asks over HTTP.
That restriction is also the Stage 2 boundary — when per-user isolation arrives it lands in
one place, because the interface already cannot reach the data.

(`bt-ui` does list `bt-api` and `bt-store` under `[dev-dependencies]`. Its integration test
stands up a real server to talk to, which only ever happens in a native test build and never
reaches the browser one.)

## Generated code

Four crates carry a `src/generated/` directory. Nothing in them is written by hand:

| Generated | From | By |
| --- | --- | --- |
| `bt-model/src/generated/` | `schema/v24.json`, `enums.json`, `labels.json` | `tools/generate-model.py` |
| `bt-store/src/generated/` | the same | `tools/generate-model.py` |
| `bt-api/src/generated/` | the same | `tools/generate-model.py` |
| `bt-ui/src/generated/` | `translations/*.ts` | `tools/import-translations.py` |

Edit the extractor or the JSON, re-run the generator, commit the result. The generated files
are committed so that a plain `cargo build` works without Python.

## Building and running

The toolchain is stable Rust (see `rust-toolchain.toml`) plus the Dioxus CLI for the
interface. There is **no Node and no npm anywhere in the build**, which is deliberate: the
styling is plain CSS in `crates/bt-ui/assets/`.

```sh
cargo install dioxus-cli            # provides `dx`
rustup target add wasm32-unknown-unknown
```

### The two halves

The server and the interface are separate builds, and rebuilding only one is the easiest
mistake to make here. The symptom is a fix that appears not to have worked, because a stale
`assets/` is being served against a fresh binary.

```sh
# The interface  ->  target/dx/bt-web/release/web/public
dx build --package bt-web --release

# The server
cargo build --release --package bt-server

# SQLite will not create the file, so it has to exist before the first run
touch brewtarget.sqlite

# Run it, pointed at what dx just built
BT_ASSETS_DIR=target/dx/bt-web/release/web/public \
BT_DATA_DIR=../data \
cargo run --release --package bt-server
```

Then open <http://127.0.0.1:8080>. An empty database is seeded with the recipes and
ingredients that ship with the application, so there is something to look at straight away.

For day-to-day interface work, `dx serve --package bt-web` gives hot reload and proxies to a
`bt-server` you are already running.

### Configuration

Everything is an environment variable; there is no configuration file.

| Variable | Default | What it is |
| --- | --- | --- |
| `BT_DB_URL` | `sqlite://brewtarget.sqlite` | `sqlite:`, `postgres:`/`postgresql:`, or `mysql:`/`mariadb:`. |
| `BT_DATA_DIR` | `data` | The content that ships with the application. Read, never written. |
| `BT_STATE_DIR` | `.` | Where `preferences.json` is written. Must outlive a container image. |
| `BT_ASSETS_DIR` | `assets` | The built interface. |
| `BT_BIND` | `127.0.0.1` | **See the warning below before changing this.** |
| `BT_PORT` | `8080` | |
| `BT_LOAD_DEFAULT_CONTENT` | `true` | Seed an empty database with the shipped recipes and ingredients. |

`RUST_LOG` controls logging, as usual for `tracing`.

> ### Security
>
> **Stage 1 has no authentication of any kind.** Anything that can reach the port has full
> read, write, export and delete access to the database. The server binds to loopback by
> default for that reason and warns on startup if it is told to bind anywhere else.
>
> Setting `BT_BIND=0.0.0.0` is reasonable on a private machine you control and is not
> something to do anywhere reachable from outside it. Authentication and per-user isolation
> are Stage 2 — designed in `PLAN.md` Appendices A and B, deliberately not built yet.

### Databases

SQLite needs the file to exist — it is not created for you — and nothing else. PostgreSQL and
MariaDB need the database to exist. The schema is created and migrated on first connection in
all three cases.

```sh
BT_DB_URL=postgres://brewtarget:secret@localhost/brewtarget cargo run -p bt-server
BT_DB_URL=mysql://brewtarget:secret@localhost/brewtarget    cargo run -p bt-server
```

A database written by the Qt application can be opened directly — point `BT_DB_URL` at a copy
of it first, not at the only one you have.

### Deploying

The build output is a static binary and a directory of files, so deployment is copying both
somewhere and running the binary with the environment set:

```
bt-server                 the binary, from target/release/
assets/                   the dx output, from target/dx/bt-web/release/web/public/
data/                     the repository's data/ directory
brewtarget.sqlite         the database, if you are using SQLite
preferences.json          written by the server
```

Build both halves *before* stopping the running server, so that a failed build leaves the
working one untouched.

The repository root has a multi-stage `Dockerfile` that builds both halves and a
`docker-compose.yml` with the three database profiles.  To build the image without starting a
container:

```sh
scripts/build-docker-image.sh                    # brewtarget:latest
scripts/build-docker-image.sh --tag brewtarget:dev --no-cache
```

Then deploy with one of:

```sh
docker compose up --build                        # SQLite, http://127.0.0.1:8080
docker compose --profile postgres up --build     # PostgreSQL, http://127.0.0.1:8081
docker compose --profile mariadb up --build      # MariaDB, http://127.0.0.1:8082
```

The published ports are bound to `127.0.0.1`, and the compose file sets `BT_DEV_INSECURE` so a
session cookie works over plain local HTTP. The image itself keeps the server's loopback default;
put a TLS-terminating proxy in front of it before publishing it anywhere else.

The image layout is the same as the hand-deployed one: `/bt-server`, `/assets`, the shipped
content read-only at `/app/data`, and the writable state directory at `/data`.

## Testing

```sh
cargo test --workspace                              # ~330 tests
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
cargo check -p bt-ui --target wasm32-unknown-unknown # the interface still builds for a browser
```

The last one matters: `bt-ui` compiling natively says nothing about whether it will compile
for a browser, and the dependency that breaks it is usually transitive.

**Every ported module has a Rust test mirroring the C++ test it came from, with the same
expected values.** Where the C++ test data was awkward to transcribe, `tools/extract-test-data.py`
lifted it out instead. That mirroring is what makes "the C++ is the specification" mean
something in practice rather than being a slogan.

The API tests run against the real router rather than calling handlers, so routing,
extraction, status codes and serialisation are all exercised; no socket is involved.

## Reading further

- [`../PLAN.md`](../PLAN.md) — the phases, the acceptance criteria, the open decisions, and
  the Stage 2 designs.
- [`../AGENTS.md`](../AGENTS.md) — the rules the port works under, and the traps.
- [`crates/bt-ui/README.md`](crates/bt-ui/README.md) — the interface: Dioxus, themes,
  translations, and what it may not depend on.
- [`../tools/README.md`](../tools/README.md) — the extractors and generators.
- [`../schema/README.md`](../schema/README.md) — the extracted schema and reference data.
- `/api/openapi.json` on a running server — the API describes itself.
