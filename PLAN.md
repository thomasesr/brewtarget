# PLAN.md — Porting Brewtarget to a Qt-free, Boost-free web application

Status: **draft, not yet started.** No code under `rust/`, `web/` or `tools/` exists yet.

## 1. Objective

Run Brewtarget as a server-rendered web application:

- **No Qt6, no Boost** anywhere in the shipped artefact.
- **Rust** throughout: an axum backend and a Dioxus interface. No Node, no npm.
- **Same database schema** as the C++ application — an existing Brewtarget SQLite or
  PostgreSQL database opens unchanged, and MariaDB is added as a third backend.
- Behaviour ported **as-is**: same brewing maths, same units, same import/export
  formats, same screens.
- Ships as a **Docker container**: SQLite embedded by default, or PostgreSQL /
  MariaDB as sibling containers via `docker compose`.

### Non-goals (v1)

- **Authentication and per-user data isolation.** Both are designed (Appendix A and
  Appendix B) but deliberately deferred to Stage 2. Stage 1 is single-user and binds
  to loopback by default — see §3.3 for the constraints that keep Stage 2 cheap.
- Compiling the existing Qt app to WebAssembly. Qt-for-WASM would keep the Qt
  dependency and renders to a canvas, not a web page. Explicitly rejected.
- Rewriting the audio timers, printing, or the "check for new release" feature in v1.

## 2. Current state (measured, 2026-11-21)

| Area | Path | LOC | Fate |
| --- | --- | ---: | --- |
| Domain model | `src/model/` | 28,253 | **Port** to Rust |
| Serialization (BeerXML / BeerJSON / .beer) | `src/serialization/` | 14,765 | **Port** to Rust |
| Persistence | `src/database/` | 11,211 | **Port** to Rust |
| Units & physical quantities | `src/measurement/` | 6,457 | **Port** to Rust |
| Brewing maths | `src/calculations/` | 3,392 | **Port** to Rust |
| Tests | `src/unitTests/` | 9,106 | **Mirror** in Rust |
| Qt widgets / editors / trees / models / catalogs / tools | `src/widgets/`, `src/editors/`, `src/trees/`, `src/qtModels/`, `src/catalogs/`, `src/tools/`, `src/undoRedo/` | ~30,000 | **Replace** with web UI |

Roughly **64k LOC to port**, **30k LOC to replace**.

Dependencies to eliminate and their Rust replacements:

| Current | Used for | Replacement |
| --- | --- | --- |
| Qt6 Core | containers, strings, `QVariant`, i18n | std, `serde`, `fluent`/`rust-i18n` |
| Qt6 Sql | DB access, SQLite + Postgres drivers | `sqlx` (sqlite, postgres, mysql) |
| Qt6 Widgets / Gui / Svg / PrintSupport | desktop UI | Dioxus, rendered to a browser (and, later, to a desktop window) |
| Qt6 Network | release check | `reqwest` (or drop in v1) |
| Qt6 Multimedia | timer sounds | browser `Audio` |
| Boost.JSON, Blaze/sourcemeta | BeerJSON parse + schema validation | `serde_json` + `jsonschema` |
| Boost.Asio / Boost.Beast | HTTP client for release check | `reqwest` / dropped |
| Boost.Stacktrace | crash logging | `backtrace` / `color-eyre` |
| Boost.Algorithm, Boost.Container | string split, flat_set | std, `itertools`, `indexmap` |
| libxml2 + Xerces | BeerXML parse + XSD validation | `quick-xml` + `xsd`-driven checks |
| OpenSSL | TLS for release check | `rustls` / dropped |

## 3. Target architecture

```
browser (bt-ui, wasm)  ──HTTP/JSON──>  bt-server (Rust, axum)  ──sqlx──>  SQLite | PostgreSQL | MariaDB
         ▲                                     │
         └── static assets ────────────────────┘   (built by `dx`, served by Rust)
```

**One process, one container.** The Rust binary serves both the JSON API and the
interface. `dx` is the frontend toolchain — bundler, dev server, hot reload — and is not
a runtime dependency of the shipped image, which stays a single static Rust binary plus
an assets directory.

Because the interface is Rust, it depends on `bt-model` and `bt-calc` directly. Nothing
about the model or the arithmetic is described twice, and no client is generated from
the OpenAPI document — that document is for anyone else's client, not ours.

*Alternative considered:* server-rendered HTML. Rejected for v1 — the screens are
data-dense editing views, not content pages needing SEO, and rendering client-side is
what lets the same components become the desktop application. Dioxus can render either
way later without the components changing.

### Rust workspace

| Crate | Ports from | Responsibility |
| --- | --- | --- |
| `bt-measure` | `src/measurement/` | units, physical quantities, unit systems, conversions |
| `bt-model` | `src/model/` | entity structs, enums, enum↔string mappings, invariants |
| `bt-calc` | `src/calculations/`, `src/model/Recipe.cpp` | OG/FG/ABV/IBU/colour/mash maths |
| `bt-schema` | `src/database/ObjectStoreTyped.cpp`, `DatabaseSchemaHelper.cpp` | generated DDL, dialect layer, migrations 1→23 |
| `bt-store` | `src/database/ObjectStore*.cpp` | repository layer over `sqlx`, transactions, inventory |
| `bt-format` | `src/serialization/` | BeerXML, BeerJSON, `.beer` import/export |
| `bt-api` | — | axum routes, DTOs, OpenAPI |
| `bt-server` | — | binary: config, static assets, migrations on boot |

Dependency order is strictly left-to-right; no cycles.

`bt-format` sits below `bt-store` rather than above it, which is a correction to the
original ordering. It reads a file into a graph whose edges are the file's own local
identifiers and depends only on `bt-measure` and `bt-model`; turning those identifiers
into foreign keys needs to know what key each row was given, so the importer belongs
with the layer doing the storing.

### Frontend

**Dioxus**, in Rust, built with `dx`. The deciding reason is sharing: `bt-ui` depends on
`bt-model` and `bt-calc`, so a recipe's figures move as it is edited, worked out by the
same code the mirrored C++ tests cover. A TypeScript interface would have meant every
row type and every formula described a second time, with nothing to keep the two honest.
The same components build as a desktop application — which, with `bt-server` embedded
and a SQLite file, is a replacement for the Qt application rather than an alternative to
it.

The costs are real and worth stating. Dioxus is young (0.7, with 0.8 in alpha) and its
ecosystem is small: there is no equivalent of TanStack Table, and Brewtarget is very
table-heavy, so tables are written by hand. The desktop build needs a system WebView
(`webkit2gtk-4.1` on Linux), so "no Qt" becomes "a WebView for desktop"; browser builds
need nothing. Mobile is the least mature target and is treated as Phase 9b, not a
promise.

Styling: plain CSS. A utility framework would mean a Node toolchain, which is the thing
this avoids.

Screens mirror the Qt `mainWindow.ui` structure: left tree (Recipes, Styles,
Equipment, Mash/Boil/Fermentation Profiles, Fermentables, Hops, Miscs, Yeasts, Water)
and a recipe view with tabs (Fermentables, Hops, Miscs, Yeast, Extras, Water,
Brewday). Editors in `ui/*.ui` become modal forms, one per entity type.

### 3.3 Forward-compatibility constraints

Authentication and per-user isolation are **deferred to Stage 2** (§5, Appendix A and
Appendix B). Stage 1 is a single-user server: whoever can reach the port has full
control of the data, exactly like the desktop app on a local machine.

That deferral is only cheap if Stage 1 does not design itself into a corner. These
four constraints cost nothing now and are what make Stage 2 mechanical rather than a
rewrite:

1. **No ownership columns.** Never add `user_id` / `owner_id` to a ported table and
   never add a tenant predicate to a query. Isolation in Stage 2 is by namespace — a
   separate SQLite file, PostgreSQL schema, or MariaDB database — which also keeps
   each store a complete, desktop-openable Brewtarget database.
2. **No ambient database handle.** Every `bt-store` repository is constructed from an
   explicit store handle passed in by the caller. No global pool, no
   `static CURRENT_DB`, no function that reaches brewing data without being given a
   handle. Stage 2 then only has to change *where the handle comes from*.
3. **Namespace-agnostic DDL.** The generated schema must not hardcode `public` or a
   fixed database name. Phase 1's DDL renderer takes the target namespace as a
   parameter, even though Stage 1 always passes the default.
4. **A middleware seam in the API.** `bt-api` routes are grouped so a session/role
   layer can be wrapped around them later without touching handlers, and handlers
   receive their store handle from an extractor rather than reading a global.

Stage 1 ships bound to `127.0.0.1` by default. Exposing it on a network before
Stage 2 means publishing an unauthenticated database to that network; `BT_BIND` must
be set deliberately, and the server logs a prominent warning when it is not loopback.

## 4. Stage 1 — Port the application

The whole of Stage 1 is the port: get Brewtarget running as a web application with no
Qt and no Boost, single-user, on all three backends. Authentication and per-user
isolation come afterwards, in Stage 2 (§5).

Each phase is independently mergeable and ends with a green `cargo test --workspace`.
Nothing in a later phase starts before the previous phase's acceptance criteria hold.

### Phase 0 — Scaffolding

- `rust/` cargo workspace with the crates above, `tools/`.
- CI: `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`.
- GPLv3 headers, `rustfmt.toml`, `clippy.toml`.

**Done when:** empty workspace builds and CI is green.

### Phase 1 — Schema extraction and the dialect layer

The highest-leverage step: it removes all hand-transcription risk from the schema.

1. `tools/extract-schema.py` parses `src/database/ObjectStoreTyped.cpp`, resolving
   `PRIMARY_TABLE<T>`, `JUNCTION_TABLES<T>` and the `*_COMMON_FIELDS` vectors, and
   emits `schema/v24.json` — the canonical table/column/type/FK/enum-mapping model.
2. `tools/gen-ddl.rs` (or a `build.rs`) renders `schema/v24.json` into per-dialect
   DDL, mirroring `DbNativeVariants` in `src/database/Database.cpp:74` and adding a
   **MariaDB** column to every variant (`DOUBLE`, `AUTO_INCREMENT`, backtick quoting,
   `utf8mb4`).
3. Validate: create a fresh DB from the generated SQLite DDL, and compare its
   `sqlite_master` against a DB created by the C++ app. (The C++ app cannot be built
   in this environment — the reference dump must be produced on a machine with Qt6
   and committed to `testData/schema-v23.sqlite.sql`. **This is a prerequisite
   someone must produce; flag it early.**)

**Done when:** generated SQLite DDL is byte-equivalent (modulo whitespace and column
order normalisation) to the C++-produced schema for all 28 tables.

### Phase 2 — Migrations 1 → 23

- Port `src/database/DatabaseSchemaHelper.cpp` into `bt-schema/src/migrations/`.
- Migrations that are pure SQL strings are copied with dialect substitution.
- `migrate_to_20` and `migrate_to_21` are data transformations (they restructure
  recipe ingredient additions and inventory) — port the logic, not just the SQL.
- Schema version lives in the `settings` table, as today — read from whichever store
  is being opened, so Stage 2 gets per-tenant versioning for free.

**Done when:** `testData/Brewtarget_2.3.1_default_database.sqlite` (v3) and
`data/default_db.sqlite` (v13) both migrate to v23, the resulting schema matches
Phase 1's, and row counts are preserved per table. ✅

Note on verification: a freshly created v23 database and a migrated one are compared
against each other. The schema definitions and the migration chain are written
independently in the C++, and extracted independently here, so their agreeing is
meaningful evidence for both — and needs no Qt.

### Phase 3 — `bt-measure`

- Port `Unit`, `UnitSystem`, `PhysicalQuantity`, `Amount`, `NonPhysicalQuantity`,
  `Qualitative`, `SucroseConversion`, `PhysicalConstants`.
- Mirror `src/unitTests/MeasurementTests.cpp` as Rust tests, same tolerances.

**Done when:** every assertion in `MeasurementTests.cpp` has a passing Rust twin. ✅

`testUnitInverses` in the C++ walks a hand-maintained list of units carrying the
warning "If you add a new Unit, please add it here!"; the Rust twin walks every unit
in `schema/units.json` instead, so a new one cannot be missed. The two C++ cases that
exercise Qt widgets and locale-dependent number formatting
(`testPercentageDecimalPlaces`, `testNumberDisplayAndParsing`) belong to the
presentation edge and are deferred to Phase 8.

### Phase 4 — `bt-model` + `bt-store`

- Generate entity structs from `schema/v24.json` (Phase 1), hand-write the behaviour
  that the C++ keeps in the model classes (validation, derived properties, the
  `Recipe` ↔ `RecipeAddition*` ownership rules, folder paths, lock/share flags).
- `bt-store`: typed repositories over `sqlx`, replacing `ObjectStore` /
  `ObjectStoreTyped`. Every repository is constructed from an explicit **store
  handle**, never from a global pool (§3.3 constraint 2). Keep the C++ semantics for soft delete (`deleted`), display
  flag (`display`), and cascading deletes of owned objects.
- [x] Load `data/DefaultContent*.{xml,json,beer}` on first run, tracking the default
  content version exactly as `DefaultContentLoader.cpp` does. All six files load into
  a fresh database — 3487 rows across all three formats — in about half a second.
- Mirror `src/unitTests/DatabaseTests.cpp` and `CoreTests.cpp`.

**Done when:** a fresh DB is seeded identically to the C++ app (same row counts and
same primary keys per default-content file), and round-trip CRUD tests pass on all
three backends.

### Phase 5 — `bt-calc`

- Port `Algorithms.cpp`, `ColorMethods.cpp`, `IbuMethods.cpp`,
  `MashFermentability.cpp`, and the calculation half of `Recipe.cpp` (OG, FG, ABV,
  IBU by method, SRM/EBC colour, calories, efficiency, boil-off, water needs).
- Literal transcription first: same names, same constants, same order of operations.
- Mirror `RecipeCalcTests.cpp`, `MashFermentabilityTests.cpp`,
  `MashAutoAdjusterTests.cpp`.

**Done when:** all mirrored calculation tests pass at the C++ tolerances.

Partly. The gravity, colour, bitterness and fermentability work is done and mirrored --
`RecipeCalcTests.cpp` and `MashFermentabilityTests.cpp` both have passing Rust twins.

**`MashAutoAdjusterTests.cpp` does not.** `src/MashAutoAdjuster.cpp` is 1,215 lines
working out strike water, infusion volumes and temperatures, sparge and decoction, and
its test file is another 1,554 across 17 cases. This phase was marked done in error.

`bt-calc/src/mash_adjust.rs` now has it: the heat model, infusions, decoctions, both
sparge methods, pinned amounts and temperatures, the balancing step that makes the water
add up when there is no sparge, mash volume limits, and the problems reported with them.
Checked against the figures the C++ tests work out in their own comments -- 77.5 °C of
strike water, 71.75 °C into a pre-heated tun, 23 L at a pinned 74 °C, 14 L to balance a
two-step mash.

Not ported from that file: `apply`, `affectsAdjustment` and the undo plumbing, which are
about writing the result back into a Qt model and are not arithmetic. Of the 17 C++ test
cases, this mirrors the ones that pin down the numbers; `testUndo`,
`testStepChangesAutoAdjust` and `testAffectsAdjustment` test that plumbing rather than
the schedule.

`WaterAutoAdjusterTests.cpp` **does** exist -- 13 cases against the 1,121 lines of
`src/WaterAutoAdjuster.cpp`, which holds the salt model, the acid model and the mash pH
model. I claimed here that it did not, having listed the test directory with a `head`
that cut the listing off before the W's.

`bt-calc/src/water.rs` has the forward half: what the water comes to given a base
profile, how much of it is reverse osmosis and what salts go in; residual alkalinity by
Kolbach; and the mash pH by Troester's model. Checked against the figures the C++ tests
work out by hand -- 232.788 ppm of calcium from a gram of gypsum per litre, a distilled
water mash pH of 5.495, 5.640714 with alkaline water, 5.395 with 25 mEq of acid.

Not ported: the optimiser that goes the other way -- which salts, and how much of each, to
get from a base profile to a target. That is a non-negative least squares over six ions,
solved by trying every subset of the salts, and it is what the auto-adjust button does.
There is no such button here yet, so the forward model is what the Water tab needs and the
optimiser can wait for the screen that would use it.

### Phase 6 — `bt-format`

- BeerXML v1 import/export via `quick-xml`, validated against
  `schemas/beerxml/v1/BeerXml.xsd`.
- BeerJSON 1.0 import/export via `serde_json`, validated against
  `schemas/beerjson/1.0/*.json` with the `jsonschema` crate.
- `.beer` format via `schemas/dotBeer/*.beer.schema`.
- Mirror `SerializationTests.cpp`; add round-trip property tests
  (import → export → import is a fixpoint) over `testData/`.

**Done when:** every file in `testData/` imports, and re-export round-trips. ✅

Done for all three formats, reading and writing, with the record definitions extracted
rather than transcribed — adding BeerJSON needed nothing but the list of collection
names. Every example file reads, and each of the three shipped libraries survives being
written and read again unchanged: 17 records for the kitchen-sink `.beer` recipe, 578
for the BeerJSON ingredient library, 547 including 29 recipes for the BeerXML one.

### Phase 7 — `bt-api` + `bt-server`

- axum, one resource group per entity type, plus:
  - `GET /api/recipes/:id/calculated` — the derived values the Qt recipe tab shows.
  - `POST /api/import` / `GET /api/export` — the file formats from Phase 6.
  - `GET /api/inventory`, stock purchase/use endpoints.
  - `GET /api/brewday/:id` — the Brewday instruction sheet.
- DTOs are `serde` structs; OpenAPI emitted with `utoipa` and consumed by the frontend
  for typed clients.
- `bt-server`: config via env (`BT_DB_URL`, `BT_DATA_DIR`, `BT_BIND`, `BT_PORT`),
  runs migrations on boot, serves `web/dist` as static files with SPA fallback.
- No authentication in Stage 1. Routes are grouped so a session layer wraps them
  later without touching handlers, and each handler receives its store handle from an
  extractor rather than a global (§3.3).

**Done when:** every Phase 4–6 capability is reachable over HTTP, with an integration
test suite driving the API against all three backends.

Done. 86 paths: five routes for each of the 39 tables, generated from the schema so a
table cannot be added without them; the recipe aggregate, its calculated figures and its
brew day sheet; inventory totals; import and export; and the OpenAPI description of all
of it. `bt-server` reads its settings from the environment, migrates on boot, seeds the
shipped content into an empty database and serves the built frontend with a single-page
fallback, bound to loopback unless told otherwise.

`bt-api/tests/backends.rs` drives the whole API against PostgreSQL and MariaDB, each run
inside a namespace it makes and drops; it is skipped unless `BT_TEST_POSTGRES_URL` or
`BT_TEST_MYSQL_URL` is set. **The PostgreSQL arm has been run and passes. The MariaDB arm
has not: no MariaDB server was available.** Running it is the one piece of Phase 7 still
outstanding, and it is where the next backend difference would surface — `TINYINT`
booleans and backtick-quoted identifiers are the two the code already allows for.

Two things SQLite was too forgiving to catch turned up when the PostgreSQL arm first ran,
both since fixed: keys and integer columns are 32-bit in this schema and were modelled as
`i64`, and `SELECT *` on PostgreSQL returns the three mixed-case columns folded to lower
case, so every read of `hop` or `equipment` failed to find them.

### Phase 8 — The interface

Written in **Dioxus**, in Rust, rather than in TypeScript. The deciding reason is not
taste: the interface shares `bt-model` and `bt-calc` with the server, so a recipe's
figures are worked out by the same code that the mirrored C++ tests cover, and no type
is restated in a second language. The same components build as a desktop application —
which, with `bt-server` embedded and a SQLite file, is what this fork set out to
produce. There is no Node and no npm in the build.

`bt-ui` holds the components; `bt-web` is the browser entry point and is four lines.
`bt-ui` builds for `wasm32-unknown-unknown`, which is why it may not depend on
`bt-store` or `bt-format`.

Ported screen by screen, in this order (each independently useful):

1. Left tree + ingredient catalogue tables (Fermentables, Hops, Miscs, Yeasts, Water,
   Styles, Equipment, Mash/Boil/Fermentation profiles) — read-only, then editable.
2. Recipe view: header (name, style, equipment, batch size, boil time) + the derived
   panel (OG, FG, ABV, IBU, colour) + the ingredient tabs.
3. Entity editor modals, one per `ui/*Editor.ui`.
4. Brewday sheet, print via browser print CSS (replaces Qt PrintSupport).
5. Tools: OG correction, refractometer, priming, pitch rate, strike water
   (`src/tools/`).
6. Timers (`src/tools/Timer*`, `TimerDialog`) — browser `Audio` plus
   `data/sounds/*.wav`.

**Done when:** every tab and dialog in `ui/` has a web equivalent, or is listed as a
deliberate v1 omission in this file.

Steps 1–6 are all ported now. The ten catalogues are editable, with the "N° Recipes"
count and the inventory column the Qt tables end with (`/api/usage` and `/api/inventory`).
The recipe view has its header, its derived figures, the four ingredient tabs, the mash/
boil/fermentation step tabs, Extras, Water and the Brewday sheet (printed by the browser).
The recipe figures are also drawn as the six style rulers the Qt `recipe_range_bars` panel
shows — OG, FG, ABV, bitterness, colour and IBU/GU, each a marker against the range its
style allows, with the beer-colour and malt-to-hops gradients the C++ paints.

Editors are generated from the schema for every table. The five calculators are ported,
plus the unit-conversion tool. Inventory is not just read: a stock purchase and a stock
use are recorded from the inventory screen, and the holdings the totals come from are the
same rows the C++ writes. A recipe can be scaled to a new batch size and efficiency
(`ScaleRecipeTool::scale`, without the equipment selection). The timers are ported: a boil
countdown with a timer per addition that rings when its moment comes, played through the
browser `Audio` element from `data/sounds/`, which `bt-server` serves under `/sounds`.

The **Brew Log** is ported too — see below. A recipe can also be created, edited and
deleted from the interface, which step 2 above did not say and an earlier draft of this
paragraph wrongly claimed was covered: until that was written the only way to get a recipe
into the database was to import a file. Creating one is `POST /api/recipes` rather than the
generated row route, because `MainWindow::newRecipe` builds a graph — the recipe, a boil
with the standard three-step profile, and a fermentation with a primary step, without which
the recipe cannot be exported at all. Deleting is `DELETE /api/recipes/{id}` for the same
reason: the generated route would leave the additions and brew logs behind.

Still missing from the recipe screen, and not yet scheduled: choosing a recipe's mash
profile (the steps are editable, the choice of profile is not), copying a recipe, and the
folder tree the Qt application files recipes in — `bt-store` has folders, nothing in the
interface uses them. Deliberately left out, and listed here as a v1 omission: the
**Ancestors** folder picker (`tools/AncestorDialog.cpp`), a minor selection helper.

The release bundle is 1.16 MB of wasm, 405 KB gzipped, with the whole brewing model and
every calculation in it.

Deliberate: the browser renders client-side rather than the server rendering HTML.
Dioxus can do either, the components are the same under both, and client-side keeps
`bt-api` as the single contract — which is the boundary Stage 2's session layer wraps,
and the same one the desktop build will use.

### Phase 8b — Brew Log (done)

The last remaining screen. The C++ `BrewLogWidget` is a per-recipe tab where each brew log
records **measured readings** — pre-boil, post-boil and post-fermentation gravity, volume and
temperature, plus wort clarity — alongside a name, brew/ferment dates and notes. A panel of
**derived figures** (forecast OG, efficiency into boil kettle, brewhouse efficiency, projected
ABV, ABV, measured attenuation) is computed from those readings by `model/BrewLog.cpp` and
stored back in the row.

The `brew_log` table already has full generated CRUD (39-table routes), but the recipe aggregate
does not carry brew logs, and the derived-value formulas are not ported. Three parts:

#### Part 1 — aggregate

- `bt-model/src/recipe.rs`: add `brew_logs: Vec<BrewLogRow>` to `Recipe`.  `BrewLogRow`
  already derives `ToSchema`, so no API description change is needed.
- `bt-store/src/recipes.rs::load`: fetch the logs with
  `fetch_children!(store, BrewLogRow, "brew_log", "recipe_id", id, "brew_date, name")` and add
  them to the `Recipe { .. }` literal.
- `bt-api`: nothing — `/recipes/{id}/full` returns the whole `Recipe`.

#### Part 2 — calculation (`bt-calc/src/brewlog.rs`, new)

Port `model/BrewLog.cpp` literally (rule 3 — same constants, same shape). Uses the existing
`bt_measure::Unit::by_name("gravityPoints")` / `("plato")` by-formula units,
`algorithms::abv_from_og_and_fg` and `recipe::sugar_totals`:

- `efficiency_into_boil_kettle_pct(measured_pre_boil_sg, measured_pre_boil_vol_l, expected_pre_boil_sg, expected_pre_boil_vol_l)`
  — `actualPoints / maxPoints * 100` in gravity points, 0 when `maxPoints <= 0`.
- `forecast_original_gravity_sg(measured_pre_boil_sg, measured_pre_boil_vol_l, expected_pre_boil_vol_l, expected_boil_off_l)`
  — pre-boil points scaled by `measuredVol / (expectedPreBoilVol - boilOff)`, back to SG, 0 when the expected volume is not positive.
- `brewhouse_efficiency_pct(measured_og, volume_into_fv_l, sugars: &Sugars)`
  — Plato from measured OG, wort mass = `vol * SG`, `100 * actualSugar / allPossibleSugar_kg`, guarded by `og > 1.0` and non-zero sugar.
- `projected_abv_pct(measured_og, attenuation_pct)` — the `calculateABV` estimate: FG from
  attenuation, then `abv_from_og_and_fg`.
- `computed_abv_pct(og, fg)` and `computed_attenuation_pct(og, fg)` — `abv_from_og_and_fg` and
  `(og - fg)/(og - 1) * 100`, 0 when the inputs are not both measured.
- `defaults(&Recipe) -> BrewLogRow` — the `populateNote` init: measured = expected, from the
  recipe's pre-boil/post-boil/FV/final volumes, OG/FG, strike and mash-final temperatures,
  efficiency, ABV and yeast attenuation.

Mirrored Rust tests with hand-computed values.  There is no dedicated C++ BrewLog test — the
`DatabaseTests`/`SerializationTests` references only cover schema and round-trip.

#### Part 3 — UI

- `views/recipe.rs`: add a fifth **Brew Log** tab (`View::BrewLog`), matching the C++
  `tabWidget_recipeView`; render `brewlog::BrewLogs { recipe }`.
- New `views/brewlog.rs`:
  - `BrewLogs` (the tab): list of `recipe.brew_logs` by brew date + batch name, with an
    **"Add brew log"** button.
  - `BrewLogEditor` (a screen): three sections — Preboil (SG, volume, strike temp, mash-final
    temp), Postboil (OG, post-boil volume, volume into fermenter, pitch temp, wort clarity),
    Postferment (FG, final volume, ferment date) — plus batch name, brew date and notes.  A
    derived panel (forecast OG, efficiency into BK, brewhouse efficiency, projected ABV, ABV,
    measured attenuation) recomputed live in the browser via `bt-calc` as the values are typed,
    then stored on save — matching the C++, which persists the computed columns.
  - Adding a log seeds `defaults(&Recipe)` so measured starts equal to expected.
- `route.rs`: `/recipes/:id/brewlog` (new) and `/recipes/:id/brewlog/:logid` (edit);
  `mod.rs`: `pub mod brewlog`.
- CSS for the editor sections and derived panel.

**Done:** `bt-calc/src/brewlog.rs` ports the six derived figures and `populateNote`, against
16 tests built from the formulae rather than from this implementation; `Recipe` carries
`brew_logs` and `bt-store` loads them; the fifth recipe tab lists them and
`/recipes/:id/brewlog[/:log]` edits one, with the derived panel following the readings as they
are typed.  A client test stores a log, reads it back off the recipe aggregate, and corrects
it.

Two notes on what the plan above assumed.  `defaults` takes the recipe's `Calculated` figures
as a second argument rather than working them out again: they are already on the screen when
a log is added, and recomputing them with different settings would seed the log with a
different OG than the brewer was reading.  `projected_abv_pct` returns `Option<f64>`, where
`None` is the C++'s "cannot improve on the recipe's own estimate" — the C++ returns the
expected figure it already holds, which a free function does not have.  `bt-calc` also gained
`recipe::boil_grav` (and `boil_size_l_or`), ported from `recalcBoilGrav`, which `populateNote`
needs and which no earlier phase had required.

### Phase 8c — Closing the gap with the Qt interface

Everything in `ui/` now has a web equivalent, but having one is not the same as doing
what it did. This is the list of what the Qt application can still do that the browser
cannot, found by reading every `ui/*.ui` and every action in `ui/mainWindow.ui` against
`bt-ui`. In the order they are worth doing.

**1. Brew It — the brew log that also empties the shelf.** `MainWindow::brewItHelper`
creates a brew log and then calls `reduceInventory` (`MainWindow.cpp:888`), which walks
each addition and takes it out of stock:
`StockPurchaseBase::reduceTotalInventory` (`StockPurchaseBase.h:422`) goes through that
ingredient's unexhausted purchases oldest first, writes a `*_stock_use` row against the
brew log for each, and moves on to the next lot when one runs out. Two things it reports
rather than fixes: a lot measured in a different physical quantity than the recipe asks
for is **skipped** (mass against volume -- the user is told and adjusts by hand), and a
shortfall when the lots do not cover the recipe is logged. The `brew_log_id` column on
`hop_stock_use` and its three siblings exists for exactly this, and `bt-store`'s
`inventory` module already works out what each lot has left. Without it the three
subsystems -- recipe, brew log, inventory -- never meet.

**2. Sorting and filtering on every table.** Qt gives each table a
`SortFilterProxyModel` (`MainWindow.cpp:131`), so a catalogue of several hundred hops is
searchable and sortable by any column. Ours are fixed-order lists. This is the gap most
felt per-minute of use, and the cheapest to close.

**3. A locked recipe is not locked.** `Recipe::is_locked` is ported and nothing in the
interface reads it. A recipe that has been brewed and kept as a record can be edited
freely, which is the one thing the flag exists to prevent.

**4. Copy a recipe.** `actionCopySelected`. Also "Brew Again", which copies a brew log
(`MainWindow::brewAgainHelper`).

**5. Choosing a recipe's mash, boil or fermentation profile.** The steps are editable;
pointing a recipe at an existing profile, or saving its schedule as a named one, is not.

**6. Folders.** The Qt tree files recipes and ingredients into folders. `bt-store` has
folders, with path reconstruction and cycle detection; no screen uses them.

**7. Snapshots and ancestors.** Recipe versioning: `actionAncestors`, plus the three
Options settings that go with it (snapshot automatically, what deleting a recipe does to
its snapshots, show snapshots by default). `ancestor_id` is in the schema and
`Recipe::ancestor_id` is ported. The `AncestorDialog` folder picker stays a v1 omission;
the versioning behind it is not the same thing and is worth having.

**8. Smaller omissions.** Two calculators -- `AlcoholTool` and `HydrometerTool` (ours is
ported from `ogCorrectionTool.ui` and is misnamed "Hydrometer Correction"; Qt has all
three). Recipe to text or BBCode for forum posts (`RecipeFormatter`). Print and preview
of the recipe and the inventory, not only the brew day sheet. Database backup and
restore, which library export and import overlap but do not replace. Multi-select and
bulk delete. Drag and drop of an ingredient into a recipe.

The two calculators are done: the misnamed "Hydrometer Correction" is now "Hydrometer"
(`HydrometerTool`), and `AlcoholTool` is added with its advanced temperature-correction
mode.  `OgCorrectionTool` is done too, as a recipe-reached "Correct OG" screen, and
`RecipeFormatter` as a "Copy" dialog that emits plain text or BBCode.  A full-recipe
page prints through the browser (`/recipes/{id}/print`), the inventory has a Print
button, and the catalogues and recipe list tick rows and delete them together, as the
Qt tree's extended selection does.  Item 8 closes with one deliberate omission, **drag and drop of an
ingredient into a recipe** -- the Add button on each ingredient tab already covers it, and a
cross-screen drag is a large feature for little more.

**Database backup and restore was the other, and is no longer.**  The argument for leaving it
out was that export and import already save the data and that a raw file copy would not
generalise past SQLite, so it was deployment tooling rather than a screen.  The first half was
only ever half true -- BeerJSON carries recipes and ingredients, not brew logs, inventory,
folders or snapshots -- and the second half stopped applying when a brewery became a tenant.
A brewery's library is now a thing one person owns, and somebody who owns their data should be
able to take a copy of it away and put it back without asking whoever runs the server.  See
Appendix B, *Taking a copy away*.

Still deferred, unchanged: undo/redo (§9b), i18n (§9b), and the Options tabs that
configure the server rather than the application -- database engine and logging -- which
are environment variables in this design and not a screen.

Items 1 to 6 are done. Brewing writes a brew log and the stock uses it caused, reporting
what it could not take. Every catalogue and the recipe list sorts by any column and
narrows to a typed search. A locked recipe refuses the edits `MainWindow::lockRecipe`
disables, and the lock is a button on the recipe so it can be undone — and the lock is
enforced on the server, not only hidden in the interface: `bt-api` refuses to write, delete
or add to a locked recipe, and to touch the rows it owns, with the one exception that a
locked recipe may be written to unlock it. Copying a recipe
duplicates its additions and brew logs, refers to the same style, equipment and
schedules, and counts the name up as `NamedEntity::modifyClashingName` does. Each steps
tab has the profile picker `mashComboBox` and its siblings give, and can name a recipe's
own schedule to turn it into a profile. Recipes are filed in folders, made by path as
`ensurePath` does, with a column and a filter where the Qt tree would be.

Item 7 is done. With automatic snapshots enabled, the first change to a brewed recipe spawns a
snapshot first — a deep copy the recipe then descends from, with the brew log moved onto the
copy — enforced on the server (`bt-api` version guard) rather than left to the interface, and a
"Take a snapshot" button does the same by hand. The recipe screen gains a Versions tab listing
the older and newer ends of the chain (`/recipes/{id}/ancestors` and `/descendants`). The Options
screen gains a Snapshots tab (automatic, what deleting does, show by default), and the recipe
list hides superseded versions unless they are shown.  Automatic snapshotting also covers the
mash, boil and fermentation *steps*: editing a step versions every recipe using that profile.

**Done when:** 7 and 8 are either done or restated here as deliberate omissions with a
reason.

### Phase 8d — Theming, the desktop look, and mobile

The interface has two presentations over one codebase: the **modern** theme (a responsive
browser SPA) and the **classic** theme (a faithful Brewtarget desktop replica, which will be
the eventual desktop application's default).  They share the brewing logic, the form data and
the field controls; only the layout and the navigation presentation differ.  Trees and the
dialog system are shared features used by both themes.

#### The two switches

Two independent preferences, applied as attributes on `<html>`: `theme` (`modern` | `classic`)
and `mode` (`system` | `light` | `dark`).  The header carries a sun/moon toggle for the mode;
Options gains an Appearance tab for both.  The classic palette is Qt Fusion (gray window, white
fields, `#308cc6` selection blue, beveled buttons, sunken inputs, boxed tabs), with a dark
variant.

These three — `theme`, `mode` and `scale` — are **per-computer**, not per-account: they live in
the `bt_appearance` cookie the browser applies directly, while the account's other preferences
(language, decimal separator, units, formulae) live in `bt_auth`.  Appendix A, *Preferences, and
why appearance is not one*, is the full split.

#### What differs, and what is reused

- **Reused unchanged:** `bt-model`/`bt-calc`, the client, the editor's `Vec<Page>` form data
  and its `Field` controls, the recipe view's `View`/`Tab` structure, the style rulers.
- **CSS-only:** colours, fonts, button/input/tab/group/table bevels, the Fusion palette.
- **Rust-level:** the `Shell` branches on the theme (`ModernShell` vs `ClassicShell`); editors,
  tools, inventory and options open as **modal dialogs** in classic rather than routes; a
  **`FolderTree`** component (folders nested by `parent_id`, items filed under them, recipes
  additionally nesting brew logs and ancestors); a **menu bar + toolbar** (classic only).

#### Phases

1. **Editor refactor (foundation).** Split `editor.rs` into the shared form data
   (`Vec<Page>`) and field controls, and the modern layout renderer, so a classic renderer can
   lay the same pages out later.
2. **`FolderTree` (shared).** A generic expand/collapse tree, wired into the modern recipes
   screen — the folder tree that lets a large library be managed, in both themes.
3. **Dialog system.** A `Dialog` overlay and a `DialogHost` context; theme-aware "open" that
   opens a dialog in classic and navigates in modern.
4. **Classic Shell.** Menu bar + toolbar + the left vertical-tab strip (Recipes, Styles,
   Equipment, Mash, Boil, Fermentation, Fermentables, Hops, Miscs, Yeasts, Water — each a
   `FolderTree`) + the recipe pane reusing the existing tabs.
5. **Classic editor dialogs.** West tabs + `QGroupBox` + `QFormLayout`, reusing the shared
   `Field` controls; all edit/new actions in classic open these dialogs.
6. **Tools / inventory / options / brew-log as dialogs** + the full Qt menu wiring.
7. **Fusion fidelity polish** (bevels, focus rects, selection, splitter, west-tab look).

Noted: the Edit menu stays placeholder (undo/redo is deferred, §9b); `QGroupBox` fidelity
depends on introducing a boxed-group wrapper in the classic renderer rather than the shared
markup.

#### The menu bar is an emulation

A browser has no native menu bar, so the classic theme emulates the Qt one in the DOM.  It is a
state-driven `MenuBar` (a `Signal` tracking which top-level menu is open), not native
`<details>`/`<summary>` elements: click a top-level item to open its dropdown, hover a sibling to
switch, click-away or Escape to close.  File and Tools are wired (dialog/navigation actions);
Edit, Recipe and Help are present but disabled until their actions land.  The theme and mode
selectors in Options apply live — they call `ThemeState::set_theme`/`set_mode` on change rather
than only on Save — so the shell switches without a reload.

### Phase 8e — Icons and logo

The Qt application's icons live in `images/` (registered in `resources.qrc`, referenced by
`ui/mainWindow.ui` and the C++ as `:/images/…`).  The port reuses them verbatim: they are copied
into `bt-ui/assets/icons/` and referenced through Dioxus's `asset!`, which bundles and hashes them
the way `brewtarget.css` already is.  A `views/icon.rs` module holds the lookups so icon paths are
named, not scattered.

- **Logo/wordmark:** `title.svg` (the wide wordmark) sits above the classic tree strip, mirroring
  Qt's `label_Brewtarget`; `brewtarget.svg` (the mark) sits beside the modern header title and is
  also the browser favicon (`document::Link { rel: "icon" }`).
- **Tree tabs (classic):** `brewtarget.svg` (Recipes), `smallStyle`, `smallKettle` (Equipment),
  `iconMash`, `iconBoil`, `iconFermentation`, `smallBarley` (Fermentables), `smallHop`,
  `smallQuestion` (Miscs), `smallYeast`, `smallWater`.
- **Folder nodes** (both themes): `folder.png` (16×16).
- **Menu/toolbar (classic):** New recipe `smallPlus`, Inventory `iconInventory`, Options
  `preferences-other.png`; the seven tools and Timers take their Qt icons (`smallWater`,
  `refractometer`, `hydrometer`, `iconAlcoholPct`, `bubbles`, `yeastVial`, `convert`, `clock`).
  The disabled Recipe/Help entries carry their icons (`play`, `kbruch`, `iconGravityCorrection`,
  `edit-copy`, `clipboard`, `help-contents`) for visual parity.
- **Tools index/calculators** (both themes): the same seven tool icons.

The icons are coloured SVGs (fixed fills), so they read the same in light and dark mode rather
than recolouring with the theme — deliberately faithful to Qt.

### Phase 8f — Toolbar, splitters and the tree columns

Three Qt-fidelity gaps closed after the icon pass:

- **Toolbar (classic)** is now the Qt icon bar rather than a lone "New recipe" button: new, delete,
  copy-recipe-text, the ten catalogue sections, inventory, the seven tools plus timers, and brew —
  each an icon button with a tooltip, separated as `toolBar` separates them.  Delete removes the
  recipe open in the pane, with a two-step confirm.
- **Delete recipe** was added to the recipe view's header (with the same two-step confirm), since
  it previously lived only in the editor dialog.
- **Menu bar** is corrected to the Qt order and contents — File, Edit, View, Tools, About — with a
  View menu listing the catalogue sections and inventory, Options moved into Edit, and the stray
  top-level "Recipe" menu dropped.
- **Draggable splitter** between the tree strip and the pane: a drag handle resizes the strip
  (160–600 px), mirroring `splitter_vertical`.  The two recipe-internal splitters are deferred.
- **Tree columns.** The classic tree is now multi-column like the Qt `QTreeView`, with a sticky
  header and click-to-sort headings.  Recipes show Name, Snapshots, Date Created, Style; each
  catalogue shows its own columns (batch sizes, type, % alpha, category, water ions, …) from
  `src/trees/TreeNode.cpp`.  The Snapshots count is walked client-side from `recipe_rows`
  (`ancestor_id` chains), and style names come from the styles table.  A few computed Qt columns
  (mash total water/time, boil time) are shown as their stored columns for now.
- **Resizable columns.** Each heading carries the divider `QHeaderView` has at its right edge:
  dragging it sets that column's width, and the width is kept in the browser's own storage so it
  survives a reload, as `StockManagerBase::saveUiState` keeps the Qt header's state in
  `QSettings`.  Before anything is dragged the name column is sized to the longest name, which is
  `TreeViewBase`'s `resizeColumnToContents(0)`.  The sorted heading now shows which way it sorts
  (▴/▾), and a row's indentation moved inside the name column so that every other column lines up
  with its heading however deep the row is.  The whole width of a heading sorts, not only the word
  in it, as clicking a `QHeaderView` section does.
- **Scale.** Options gains a scale slider and box on its Appearance tab: the classic frame is sized
  in `rem` throughout, so one root font size draws it larger or smaller, the way Qt's application
  font does.  It is a preference like the theme and the mode, applies live, and runs from 0.7 to
  2.0.  The modern theme lays itself out to the window and ignores it; the tree's column widths are
  kept at their natural size and drawn scaled, so a scaled-up frame does not clip them.
- **The colour ruler is a window, not a block.** `MainWindow` gives the colour slider a transparent
  brush and a thick black pen, so the style's range reads as a pane of glass held over the beer
  colours; ours painted `StyleRangeWidget`'s dark green over them instead.  The range is now that
  outline, the marker is the half-height white tick `setMarkerBrush` gives it, and every ruler
  gains the white-to-clear sheen `paintEvent` lays over the lot.

### Phase 8g — The tree's right-click menu

`CommonContextMenus` is one menu shared by every Qt tree and catalogue, and `TreeViewBase::doContextMenu`
decides what in it is greyed out from what is under the cursor.  Both halves are ported in
`views/context.rs`: a `New` submenu (the thing itself, a folder, and -- for the four ingredients --
a stock purchase), then `Add to recipe` or `Set for recipe` against the recipe open in the pane,
then `Edit`, `Copy`, `Delete`, `Rename`, `Show stock purchases`, import and export, and for recipes
a `Snapshots` submenu and `Brew It!`.  Right-clicking empty space still opens it, which is what
`showContextMenu` is careful to allow: "that, eg, can make it hard to create folders at root level".

Folders can be made, renamed and deleted from it.  A folder's path is rebuilt from its name and its
parent, so renaming one row renames every path beneath it.  `Copy` on a catalogue row is the C++
copy constructor's behaviour -- every column but the key, and `NamedEntity::modifyClashingName`'s
next name in the series, which `bt_model::naming::unused_name` already works out for recipes.

The menu is checked by driving a real browser against the test deployment, not by reading the
markup: a stylesheet that silently landed inside the `@media print` block left every rule inert on
screen, which no amount of reading the source would have shown.

Four entries are deliberately not ported, each for a stated reason in the module: **Merge selected**
(the C++ itself calls it an edge case for people migrating from old versions, and it needs a
server-side merge nothing else wants), **Detach Recipe** (breaking a recipe out of its ancestry is
exactly what the API's version guard exists to prevent), **export of the selection** (`/api/export`
writes the whole library, so the entry opens the import/export screen rather than claiming to export
only what is ticked), and **the brew log menu** (`Brew again`, `Change date` -- our tree files
recipes in folders but does not nest their brew logs under them, and the recipe's own Brew Log tab
has both).

### Phase 8h — Catching up with upstream v5.4.0 (schema 24)

`upstream/main` moved the schema to 24 and added the volumes that go with it.  The extractors
carried most of it: `schema/v24.json`, `migrate_to_24` in `schema/migrations.json`, the two new
`equipment` columns through `bt-model`, `bt-store` and `bt-api`, the dotBeer 1.2.0
`hop_absorption_rate/{pellet,leaf}` mapping, and the labels and editor fields.  Only the
arithmetic was hand-ported.

- **Hop absorption.**  `Equipment::hopAbsorption_LKg` by form -- pellet and powder at one rate,
  leaf and plug at another, nothing for an extract or a wet hop.  Kettle hops become part of
  `kettleLoss_l`, which now stands where the trub and chiller loss stood on its own: in the final
  volume, in the sugar the kettle keeps, and in `batchSizeNoLosses_l`, which our port had never
  included at all.
- **Packaged volume.**  The batch less the fermenter loss, what the dry hops hold, and the losses
  of any aging and packaging vessel -- those two counted only where the vessel is used, which is
  what having a volume means.  It is on the recipe tab under Batch Size, and a new brew log's
  final volume starts there.
- **Brew log volumes** come from the recipe's own target pre-boil volume and batch size rather
  than from the water in the mash, so a mash short of water no longer reads as less wort reaching
  the fermenter.
- **Hot liquor tank loss** is part of the water to heat, once, however many infusions are drawn.
- Six mirrored tests, and the three shipped recipes' gravity bands widened a little: their
  equipment says nothing about hop absorption, so it gets the typical rates, and the wort the
  hops hold is counted in the volume the sugar is dissolved in.

Exporting from the tree's right-click menu now writes **the recipe under the cursor**, in any of
the three formats, rather than the whole library: `/api/export?recipe=` keeps the recipe and the
records it names -- its style, equipment, schedules and the ingredients it adds -- and leaves the
rest of the catalogue behind.  17 kB against 4.6 MB for the shipped library.

### Phase 8i — Two layout corrections

- **The recipe pane's tabs sit at the top.**  `tabWidget_recipeView` is the outermost widget of
  the Qt pane, and its `tab_recipe` holds the header fields and the style rulers.  Ours had those
  above the tab strip, so they showed on Extras, Water and Brewday as well and pushed the strip
  half way down the screen.  They are now inside the Recipe tab, where the `.ui` file has them.
- **A menu is not a scroll box.**  `overflow` on either axis clips both, and a submenu is drawn
  outside its parent's right edge, so the `overflow-y` that let a tall menu scroll was cutting
  every submenu off -- which is why Export appeared to have a submenu that never opened.  The
  panel is `overflow: visible` again and stays on screen by the `min()` clamp alone.

### Phase 8j — The recipe tab edits itself

`ui/mainWindow.ui` does not put a read-out on the recipe tab with an editor behind it: the batch
size, the efficiency and the boil are `SmartLineEdit`s on the tab itself, and the style and the
equipment are combo boxes, so everything worked out from them follows as soon as one is changed.
`views/live.rs` is that: a field changes the recipe held on the screen first, so `bt-calc` works
every figure out again in the browser and the rulers move while the brewer is still looking at
them, and the save follows behind.  Waiting for the network before moving a ruler would make the
screen feel like a form rather than like a calculator, which is the whole reason the interface
shares the calculation crate.

The fields are the ones `tools/extract-editors.py` pulls out of the `.ui` for the main window:
Name, Style, Equipment, Batch Size (Target), Efficiency, Pre-Boil Volume and Boil Time are typed
in or chosen; Batch Size (Calculated), Packaged and Boil SG are worked out.  Pre-boil volume
belongs to the recipe's boil and boil time to the step that holds at temperature, so those two
write to the rows that actually hold them.  A locked recipe shows the same figures as text.

Two things found while doing it:

- A boil whose steps record nothing lasted **-0 min**.  Summing an empty list of `f64` gives
  `-0.0`, that being the identity `Sum` starts from, and the shipped library has boils with blank
  steps.  Normalised in `bt_model::boil::boil_time_mins`, with a test.
- A `<select>` given its value before its options exist drops it and shows the first entry, so a
  recipe with a style read "no style" until the list arrived.  The chosen entry is marked on the
  options instead.

### Phase 8k — Extras and Water edit themselves too

The same fields, on the two other tabs that are forms rather than tables.

- **Extras.**  Every field `RecipeExtrasWidget` has: brewer and assistant, the date, the taste
  rating, the expected wort clarity (the enumeration's own words), the bottle or keg age and
  temperature, carbonation volumes, final pH and apparent attenuation, and Notes and Taste Notes
  as boxes to write in.  The calories stay read-outs, being worked out from the gravities rather
  than recorded.
- **Water.**  The base and target profiles are pickers over the water catalogue, and the RO
  shares, the mash pH to aim at and whether the agents are kept in sync are typed or ticked.
  The ion tables and the "Actual" prediction stay read-outs: they are worked out, not recorded.

`views/live.rs` grew the field kinds those needed -- a word from an enumeration, a date, a
yes-or-no, and a box for prose -- so a tab is now a list of fields rather than a layout.

### Phase 8l — The water wheel, and the tables that move it

`RecipeWaterWidget` is a chart and two tables, not a list of figures.  Both are here now.

- **The wheel** (`views/wheel.rs`) is `RadarChart`, described in SVG rather than painted with a
  `QPainter`: six spokes, one per mineral ion, starting at twelve o'clock and advancing
  anticlockwise, rings every 50 ppm, and an outermost ring that is the smallest multiple of 50
  covering the largest figure on it.  The base water is light slate grey, the target dodger blue
  and the actual green and dashed, as `colorForBase`, `colorForTarget` and `styleForActual` have
  them.  A profile the recipe does not name is left off rather than drawn flat at the origin,
  which would read as water with nothing in it.
- **The adjustment tables** are the recipe's own misc and fermentable tables with
  `RecipeWaterWidget`'s filters on them -- a water agent is a misc addition of that type, an acid
  malt a fermentable that records a lactic acid percentage -- so adding and removing work there
  exactly as they do on the ingredient tabs rather than through a second set of screens.

Changing a profile had to bring the row in, not just the key.  A recipe names its style, its
equipment and its waters by key, but the figures come from the rows themselves; setting the key
alone left the page showing the old equipment's volumes under the new equipment's name.
`Editing::amend_link` saves the key at once and puts the fetched row in place as it arrives, so
the wheel and the volumes follow the picker.

Still not ported: the **Auto Adjust** button and its notes (`WaterAutoAdjuster`), which works out
what salts to add to reach the target.  The chart now shows the gap it would close.

### Phase 8m — The tables edit in place

`TableModelBase::flags` makes every column of a recipe's tables editable except the name, the
inventory total and anything whose property is read-only, so the Qt tables are typed into
directly rather than through a row editor.  Ours now are too.

A cell says which row of which table it writes to (`live::Edit`) and what kind of value it holds
(`live::Cell`).  Which column is being written is only known at run time and the rows are typed
structs, so the row goes out to JSON, takes the new value and comes back -- which is also the
shape `put_row` wants, so nothing is converted twice.  The edit lands on the recipe held by the
screen first, so the figures and the rulers follow at once, and the save goes behind it.

- **Additions**: how much, when in the brew, which step of that stage, how long before the end of
  it -- and a culture's attenuation.  Doubling a hop moves the bitterness while the brewer
  watches.
- **Steps**: a mash step's type, water and temperatures, a boil or fermentation step's times,
  temperatures and gravities.

The ingredient's own columns beside them -- a hop's alpha, a malt's yield and colour -- are shown
but not edited here.  Qt does allow it, but that row belongs to the catalogue rather than to this
recipe, and changing it from inside one recipe changes every recipe that uses it.  The catalogue
is a right-click away.

### Phase 9 — Packaging

Multi-stage Dockerfile:

```
FROM rust:slim         AS web     # dx build --package bt-web --release -> /assets
FROM rust:slim         AS backend # cargo build --release --locked
FROM gcr.io/distroless/cc-debian12
COPY --from=backend /app/bt-server /bt-server
COPY --from=web     /assets        /assets
VOLUME /data
ENV BT_DB_URL=sqlite:///data/brewtarget.sqlite \
    BT_DATA_DIR=/data \
    BT_BIND=127.0.0.1
EXPOSE 8080
```

`docker-compose.yml` with profiles:

| Profile | Services | `BT_DB_URL` |
| --- | --- | --- |
| *(default)* | `brewtarget` only, named volume at `/data` | `sqlite:///data/brewtarget.sqlite` |
| `postgres` | `brewtarget` + `postgres:17` | `postgres://…@db/brewtarget` |
| `mariadb` | `brewtarget` + `mariadb:11` | `mysql://…@db/brewtarget` |

Stage 2 adds a second credential per profile (a DDL-capable provisioning role) — see
Appendix B. Stage 1 needs only the one.

**Built once, for both stages.** §5 settles that authentication and tenancy run inside this same
binary, so the image does not change shape when they land — but the layout it commits to now
does have to leave room for them, or the compose files get written twice. The volume is
therefore laid out as `/data/brewtarget.sqlite` for the single-store mode, with
`/data/users/<key>.sqlite` reserved beside it, and the environment
surface reserves `BT_AUTH_DB_URL`, `BT_PROVISION_DB_URL`, `BT_TENANT_POOL_MAX` and `BT_TENANT`
(the pinned single-namespace mode) without Stage 1 reading any of them. There is a practical
reason to do packaging first rather than after Phase 10: Phase 11's test list has to be green on
all three backends, and nothing brings up `postgres:17` and `mariadb:11` for that as cheaply as
the compose file this phase writes.

The default profile stays SQLite, because the common case is one brewer on one machine and that
case should need no database server. Once Stage 2 lands, a deployment serving brewers who do not
know each other wants the `postgres` profile instead: multi-tenant SQLite is supported and
tested, but it is the one backend that cannot make a handle bug fail loudly. The compose file
says so in a comment, and the server says so at startup — see Appendix B, *SQLite as a
multi-tenant store*.

Healthcheck on `GET /healthz` (liveness only — no version or schema detail). The app
waits for the DB and runs migrations before serving. Image target: < 50 MB. The
container runs as a non-root user; `/data` is the only writable path. The published
port must not be exposed beyond the host until Stage 2 lands.

**Done when:** all three profiles start clean, and a pre-existing Brewtarget SQLite
file mounted at `/data` is migrated and served, still containing only the 28
Brewtarget tables afterwards.

### Phase 9b — Optional, unscheduled

- **WASM**: compile `bt-calc` to `wasm32-unknown-unknown` so the recipe screen
  recalculates on keystroke without a round-trip, sharing one implementation with the
  server. This is the only place WASM earns its keep.
- Sharing a recipe between accounts, or a shared read-only ingredient catalogue
  (needs Stage 2 first).
- SSO (OIDC) and TOTP, on top of the Phase 10 password login.
- Tenant sharding across multiple database servers.
- i18n: `translations/*.ts` are Qt translation files; converting them to Fluent/JSON
  preserves ~20 existing locales.
- Undo/redo (`src/undoRedo/`) as a client-side command stack over the API.

## 5. Stage 2 — Authentication and tenancy (deferred)

Designed, not scheduled. Starts once Stage 1's Phase 9 is green. The full designs are
preserved in **Appendix A** (authentication) and **Appendix B** (per-user isolation);
they are unchanged by the deferral, and §3.3 lists what Stage 1 must respect for them
to drop in cleanly.

**The shape it takes.** Authentication and tenancy live **in the server process**, not behind a
gateway that starts a container per tenant. One binary, one image: a session resolves to an
account, the account to a namespace, and the namespace to a pooled handle, all inside
`bt-server`. The alternative — a routing front end that runs a `bt-server` per tenant, each
pinned to one namespace — buys isolation at the process boundary, but it buys it by giving that
front end the right to start containers on the host, which is a larger thing to get wrong than
the pool bookkeeping it replaces. It also costs a resident process per live tenant, a cold start
after every idle reap, and a test suite that can no longer run in one process.

What keeps that reversible rather than final is that the binary also keeps the mode it has today:
given one store and no accounts, it serves that store and asks nobody who they are. The desktop
build needs exactly that — a local application does not show a login page — so the mode has to
exist whether or not tenancy does. It is a **Cargo feature**, `auth`, on by default: the
standalone binary is `--no-default-features`, and it carries no accounts, no sessions and no
Argon2 at all rather than carrying them switched off. One file holds the gate
(`bt-api/src/principal.rs`), a handler asks a `Principal` what the caller may do instead of
asking whether authentication exists, and CI fails if a `cfg` on the feature appears anywhere
else — because the way this goes wrong is never the flag, it is the flag spreading. A deployment that genuinely needs process-level isolation
therefore runs this same image once per tenant behind a front end of its own, as a deployment
topology rather than a second architecture. What defends the in-process case is Appendix B,
*Defence in depth*.

- **Phase 10 — Authentication.** New crate `bt-auth`: accounts, Argon2id, server-side
  sessions, login rate limiting, first-run admin setup, login page. See Appendix A.
- **Phase 11 — Per-user data isolation.** New crate `bt-tenant`: namespace per
  account (SQLite file / PostgreSQL schema / MariaDB database), bounded per-tenant
  pool cache, provisioning lifecycle, split DML and DDL database roles. See
  Appendix B.

Phase 10 depends on Phase 9; Phase 11 depends on Phase 10.

## 6. Risks

| Risk | Impact | Mitigation |
| --- | --- | --- |
| No Qt6 in this environment → cannot produce the reference schema dump or run the C++ tests | Blocks Phase 1 verification | Produce `testData/schema-v23.sqlite.sql` and a C++ test-output snapshot on a machine with Qt6, commit both. **Do this first.** |
| Migration 20/21 data transforms are subtle | Silent data corruption on upgrade | Port with per-migration fixture DBs; assert row-level equality against C++-migrated output |
| Floating-point drift between C++ `double` maths and Rust | Wrong IBU/OG shown | Literal transcription; mirrored tests at C++ tolerances; no algebraic "cleanups" before green |
| `ObjectStoreTyped.cpp` uses heavy templates; a naive parser will miss inherited columns | Missing columns | Extractor must resolve `*_COMMON_FIELDS`; cross-check column counts against the reference dump |
| Schema divergence if upstream Brewtarget bumps past v23 | Fork drifts | Pin the ported version to a git SHA in each file header; re-run extractors on upstream merge |
| MariaDB is a *new* backend, untested upstream | Unknown breakage | Run the full integration suite on all three backends in CI from Phase 4 onward |
| **Stage 1 has no authentication at all** | Anyone who can reach the port has full read/write control of the database, and can export or wipe it | Bind to `127.0.0.1` by default; require `BT_BIND` to be set deliberately and log a prominent warning when it is not loopback; do not publish the container port beyond the host; do not deploy Stage 1 to a shared or public network — wait for Stage 2 |
| Stage 1 design that blocks Stage 2 | Auth/tenancy becomes a rewrite instead of an addition | The four constraints in §3.3, each cheap now and checked in review: no ownership columns, no ambient handle, namespace-agnostic DDL, middleware seam |

Stage 2's own risks — cross-tenant pool leakage, DDL injection via namespace names,
over-privileged database roles, pool exhaustion, catalogue pressure at scale, and
shipping without TLS — are recorded with their mitigations in Appendix A and
Appendix B, and move into this table when Stage 2 starts.

## 7. Open decisions

### Needed for Stage 1

1. ~~**Frontend framework**~~ — decided: **Dioxus**, for the sharing and the desktop
   build. See §3 Frontend for what that costs.
2. ~~**Translations**~~ — decided: **Fluent, seeded English-only**. The interface reads
   its labels from `crates/bt-ui/assets/i18n/*.ftl` through `bt-ui::i18n`, and the
   Appearance tab has the selector. English is compiled in with `include_str!` so a label
   is never a bare message key; other catalogues are fetched, and a language is offered
   only once its catalogue exists (`i18n::TRANSLATED`).

   `translations/*.ts` is **not** converted and stays as it is. Measured first: of the
   397 labels `bt-ui` actually uses, 221 appear verbatim in the Qt corpus, and once
   unfinished entries are discounted the best-covered locale is Danish at 44%, with the
   majors near 32% and ten locales under 10%. Importing that would give every brewer a
   two-thirds-English screen and hide which strings still need work.

   Still to do: ~397 call sites move to `t!`, an extractor in `tools/` to keep `en.ftl`
   honest against them, then the `.ts` conversion as a separate pass. Related: the
   display names for enumerated values (`EnumDisplayNameMapping` in `src/model/`) are not
   extracted yet, so the catalogues tidy the stored strings instead; both want the same
   extractor. *Gates Phase 8.*
3. **Legacy tree** — keep `src/` in the repo as reference indefinitely, or delete it
   once the port is green? Keeping it costs nothing and preserves the oracle.

### Deferred with Stage 2

These are already answered with working assumptions in Appendix A and Appendix B;
they only need confirming when Stage 2 starts: auth store location, registration
model, whether an admin can read another user's library, whether an admin gets a
library of their own, and whether each tenant seeds its own copy of the default
content.

4. ~~**Where authentication and tenancy run**~~ — decided: **in the server process**, one
   binary and one image, with the binary keeping the single-store no-accounts mode the desktop
   build needs anyway. A gateway starting a container per tenant stays available as a deployment
   topology over the same image. See §5 and Appendix B, *Defence in depth*.
5. ~~**One database role per tenant, or one for all of them?**~~ — decided: **one per
   brewery _and_ one per user**, on PostgreSQL and MariaDB. **Per user:** every account gets its
   own generated database role (`db_role` on `bt_auth`), connecting **as that role** rather than
   the master `BT_DB_URL`, keyed-pool `(namespace, db_role)`. **Per brewery schema:** a brewery
   owns one namespace; each user is granted into it. It is what makes a mis-keyed pool a
   permission error rather than somebody else's recipes, and provisioning a brewery is already a
   step that creates things. Database permission is expressed in **three database roles** —
   **`Owner`** (brewery schema owner; exactly **one per brewery**; currently `Role::Admin`, **not
   renamed**; `ALTER SCHEMA … OWNER TO`), **`Brewer`** (read + write own schema; currently
   `Role::User`), **`Viewer`** (read-only; currently `Role::Viewer`) — **not** a rename of the
   app `Role`, which stays `admin|user|viewer`. These database roles are distinct from app
   authorisation and from **`superuser`**. **Only `superuser` (Admin) uses the master
   `BT_DB_URL`; provisioning always uses `BT_PROVISION_DB_URL`, never a normal request.** No
   database password is stored: the per-user role connects **without a password** and the
   database is configured in `pg_hba.conf` to `trust` the server's own IP (see Appendix B).
   It does not apply to SQLite, where the file path is the credential and there are no database
   roles — which is why multi-tenant SQLite ships with a startup warning and a recommendation
   rather than a third answer, and a single-user SQLite deployment runs the no-auth standalone
   build.
6. **How much the audit log records.** Appendix A logs session, account and coarse library
   events in the auth store, and deliberately not each edit a brewer makes — that would put
   brewing data in the one store shared across tenants, and Phase 8m's in-place table editing
   would make it a row per keystroke. If per-recipe history is wanted it belongs in the
   tenant's own store, as a separate piece of work. *Confirm before Phase 10 builds the table.*

## 8. Immediate next steps

- [x] **Phase 0 scaffolding** — `rust/` workspace (8 crates, all three sqlx backends
  compiled in), `.github/workflows/port.yml`.
  `cargo fmt`/`clippy -D warnings`/`test`/`build` all green.
- [x] **`tools/extract-schema.py` → `schema/v24.json`** (Phase 1 step 1). Parses the
  `PRIMARY_TABLE<T>` declarations, resolves the `*_COMMON_FIELDS` vectors, expands the
  `TABLE_FOLDER_DEFN` macro, and emits 39 tables / 530 columns / 55 foreign keys at
  schema version 23. Output is byte-reproducible; CI diffs a fresh run against the
  committed file.
- [x] **Phase 1 step 2** — the Rust DDL renderer in `bt-schema`, driven by
  `schema/v24.json`. Reproduces the C++ output format exactly (including its `", \n"`
  field separator), renders all three dialects, and takes the target namespace as a
  parameter per §3.3. Verified by executing the generated DDL against in-memory
  SQLite: 39 tables with exactly the expected columns, and all 55 foreign keys
  resolving to their targets. A PostgreSQL equivalent runs inside a rolled-back
  transaction when `BT_TEST_POSTGRES_URL` is set.
- [x] **Phase 2** — migrations 1 → 23. 814 statements lifted into
  `schema/migrations.json`; `migrate_to_202` and `migrate_to_20` hand-ported in
  `bt-schema`. Both checked-in databases migrate to v23 with their data intact, and a
  database created from the schema definitions has exactly the same shape as one
  brought up by migration — a check the C++ never makes.
- [x] **Phase 3** — `bt-measure`. 79 units, 40 unit systems and the 801-point USDA
  sucrose table lifted into `schema/units.json`; the six by-formula units hand-ported.
  Mirrors `MeasurementTests.cpp`, including all 142 SG/Brix rows at the C++'s own
  per-row tolerances.
- [x] **Phase 4, generated half** — `bt-model` row structs and enums generated from the
  schema; `bt-store` repositories over typed sqlx pools, with round-trip CRUD tests.
- [x] **Phase 5** — `Algorithms`, `ColorMethods`, `MashFermentability` and all seven
  IBU formulae, each with mirrored tests. mIBU matches Hosom's worked examples; SMPH
  follows the bitterness past the kettle, through fermentation and into the bottle.
- [x] **Phase 4, hand-written half** — folder tree with path reconstruction and cycle
  detection; the recipe aggregate, assembled from the eleven tables a recipe is spread
  across; ownership and cascade delete, including the rule that an unnamed one-off
  mash/boil/fermentation is cleaned up while a named profile is kept. Typed accessors
  for the 33 enum and unit columns are generated.
- [x] **Recipe-level calculations** — grains, volumes, sugar totals, colour, OG/FG,
  ABV and calories, plus the boil-phase logic `RecipeCalcTests::testBoilStepPhases`
  covers, and `recalcIBU` wired through the recipe: per-addition timing against the
  boil proper, kettle sugar and gravity over time, and the saturation order SMPH
  needs.
- [ ] **Get `testData/schema-v23.sqlite.sql` produced on a Qt6-capable machine.**
  Phase 1 can be *written* without it but cannot be *verified* without it, and Qt6,
  CMake and Meson are all absent from the current environment. **Still the only
  external dependency in Stage 1.**


## Appendix A — Authentication design (deferred to Stage 2)

*Written while auth was in v1 scope; retained verbatim as the Phase 10 specification.*

The desktop app had no login because it was a local single-user program. A server
exposed over a network needs one, so v1 ships a login page.

**Scope.** Local accounts, each belonging to a brewery (Appendix B). No SSO in v1.

Self-service registration **exists but is off**. A server starts closed: the only way in is an
account somebody made for you. A superuser may open it, and then the sign-in page offers to make
a brewery as well as to enter one. Whichever way a server is run, a brewery's admin can always
invite people into their own brewery by a link. See *Getting in*, below.

Logging in does two things: it establishes the session, and it resolves **which
brewing data store the session is bound to** (Appendix B). A session is bound to exactly
one tenant for its whole lifetime; the binding is re-derived from the account on every
request, never taken from the client.

| Role | May |
| --- | --- |
| `user` | full control of their own library; no visibility of any other library |
| `viewer` | read their own brewery's library; refused by every write route. For a shared or demonstration account, and the reason a role is a column rather than an admin flag |
| `admin` | everything a `user` may do in their own brewery, plus managing that brewery's accounts (create, disable, delete, reset password). **Not** any reach into another brewery |
| `superuser` | make and destroy breweries, manage every account, and configure the server. The account first-run setup creates. **Not** implicit read access to a brewery's recipes — reaching those means holding an account in that brewery, which is itself recorded |

Three roles and a flag, which is how the table above is actually built. `role` answers what
somebody may do *in their brewery*; `superuser` answers whether they may administer *the
server*. They are two questions, so they are two columns — one column would have to answer both
at once, and then whoever runs the server would have no role in their own brewery, or would stop
being able to administer it in order to become a brewer in it. The superuser row above is the
flag, not a fourth value.

Keeping them apart is the point: a brewpub's head brewer administers their own brewery and
cannot touch anybody else's, and whoever runs the server does not have to be a brewer anywhere
to do their job.

The superuser does get a brewery of its own, made by first-run setup alongside the account, so
an install with one person in it behaves exactly as it did before any of this existed.

**Storage.** Auth data lives in its own store with its own migration chain, so the
brewing database stays a pristine Brewtarget file that the C++ desktop app can still
open. The auth store is **never a `auth.sql`/`auth.sqlite` dropped beside the code** — it is
its own named store, `bt_auth`.

**Which backend holds auth follows the brewing backend.** When the brewing database is
**PostgreSQL**, auth lives in a **schema `bt_auth` inside the same PostgreSQL database**; when it
is **MariaDB**, auth lives in a **database `bt_auth` on the same server**; `bt_auth` stands beside
the tenant namespaces and is **never inside one**. This triggers whenever brewing is
PostgreSQL/MariaDB **and no explicit auth URL is set**, **regardless of source**: environment
(`BT_DB_URL`), the `database.url` line in `brewtarget.toml`, `--config <dir>` + the file in it,
or the setup page that writes that file. The auth URL is **derived** from the brewing URL:
same server, same credentials (see *Per-user database roles*, Appendix B), re-namespaced to
`bt_auth`, connection-time namespace (`options=-c search_path=bt_auth` / `/bt_auth`), no runtime
`SET`. **SQLite is not a *derived* default:** SQLite brewing never pulls auth onto a SQLite
`bt_auth` (SQLite has no schema separation); it keeps a **separate `auth.sqlite` file**. SQLite
is **not recommended** for auth (it is recommended for single-user only), and a SQLite
single-user server should run the **no-auth standalone build** (`--no-default-features`, no
`bt_auth` at all). **`BT_AUTH_DB_URL` always wins** over derivation when set, and may itself name
PostgreSQL, MariaDB or SQLite. An already-existing legacy `auth.sqlite` is **ignored** when auth moves to
`bt_auth`; it is not migrated automatically. There is no `auth.sql`; the schema is rendered to
SQL per dialect by `bt-auth`, versioned by its own `auth_schema_version`. 

It gets its own pool, never one from `TenantPool`, and both directions are closed: no
`TenantStore` can reach `bt_auth`, and `bt-auth` holds no tenant handle; no per-user database
role is granted any privilege on `bt_auth`. A brewing handler that
needs to know who is asking is told by the session layer, not handed a connection to look it up
with. Nine tables — `brewery` is Appendix B's, `invite` and `setting` are described under
*Getting in*, `preference` under *Preferences*; the rest are below.

**The account row.**

```
account
  id                 surrogate key
  username           as the brewer typed it, for display
  username_key       NFKC + case-folded, UNIQUE — what a login actually matches
  email              as typed; optional
  email_key          NFKC + case-folded, UNIQUE where not null
  display_name       the human name, free text, never an identifier
  password_hash      Argon2id PHC string: algorithm, parameters and salt all inside it
  role               'admin' | 'user' | 'viewer', CHECK-constrained
  status             'active' | 'disabled'
  created_at  updated_at  password_changed_at  last_login_at     UTC
  db_role            per-user database role name on PostgreSQL/MariaDB, server-generated,
                     safe-validated, never derived from username, NOT secret (no DB password
                     is stored); absent on SQLite / no-auth builds.  See Appendix B,
                     *Per-user database roles*.
```

`role` (app authorisation, unchanged `'admin'|'user'|'viewer'`, **not renamed**) is distinct
from `db_role` (database identity) and from `superuser` (server administration). A brewing
`admin` administers its own brewery, is the brewery schema **Owner**, and is **not**, by itself,
able to reach another brewery. **Admin = superuser for master access:** the server administrator
is `superuser` (`BT_ADMIN_USER` + `BT_ADMIN_PASSWORD_FILE`, or a config-file/ENV entry; **no
default password**; not inline `BT_ADMIN_PASSWORD`) and is what may use the **master database
role** `BT_DB_URL`. App-`admin`, `superuser`, `db_role`, and DB `Owner` are kept distinct; **no
`Role` rename**.

Normalised keys beside the typed forms, because `Tom` and `tom` must not become two accounts and
a login should match what was meant rather than what was keyed. The fold and the uniqueness both
live on the `*_key` columns; the typed columns are only ever displayed.

Email is **optional**. There is no self-service password reset in this design — an admin resets
them — so requiring an address would only produce invented ones on a household server. Unique
when present.

`role`, not `profile`: this codebase already has mash profiles, water profiles, fermentation
profiles and equipment profiles, and a permission column named `profile` would read as one more
of them in every query that touches it. The screen can still say Profile. Say the word and the
column follows.

`password_changed_at` is what "revokes all other sessions" is enforced against, so a stolen
session cannot outlive the password it was issued under.

**The avatar, and why it is its own table.** `account` is read on every authenticated request,
so it has to stay narrow; an image in that row is dragged through every session lookup.

```
account_avatar
  account_id    PK, FK → account ON DELETE CASCADE
  bytes         the re-encoded image
  content_type  what we produced, not what was uploaded
  sha256        strong ETag, so a picture is then cached by hash
  width  height  byte_len
  updated_at
```

Uploads are **re-encoded, never stored as received**: decode, downscale to fit 256×256, write
out PNG or WebP. That is the only reliable way to know the bytes are an image rather than a
polyglot carrying something else, and it drops the EXIF a phone camera attaches — which
routinely includes the coordinates the photograph was taken at. PNG, JPEG and WebP in, 10 MB
cap, served from its own authenticated endpoint with the hash as the ETag and
`X-Content-Type-Options: nosniff`. The uploaded bytes are never written to disk and never served.

The cap is 10 MB rather than something tidier because of what a phone takes and how the refusal
arrives. A photograph straight off a camera roll is measured in megabytes, and axum refuses on
the `Content-Length` and closes — which a browser still uploading reports as the connection
going away rather than as the refusal it is. So the interface checks the size itself and the
server's limit is the backstop for everything that is not the interface. The two numbers live in
two crates, because `bt-ui` builds for a browser and cannot depend on `bt-api`, and a test holds
them together.

In the database rather than in a file under the state directory, so the auth store stays
self-contained: on the PostgreSQL and MariaDB deployments the database is the thing that gets
backed up, and the container filesystem is not.

**Preferences, and why appearance is not one.** The options a brewer chooses — units, precision,
the IBU and colour formulae, the hop adjustments, the versioning flags, the interface language
and the decimal separator — are **per account and live in `bt_auth`**, not in a
`preferences.json` beside the database and not in the brewing store. They are a person's choices,
not brewing data, and the brewing database must stay a pristine Brewtarget file the C++ app can
open, so a new table there is out of the question and an ownership column on an existing one is
forbidden by §3.3 constraint 1.

```
preference
  user_id     PK, FK → account ON DELETE CASCADE
  settings    the whole set as one JSON document, NOT NULL
  updated_at  UTC
```

One row per account and one JSON document rather than a column per setting, because which options
exist is the interface's business and changes more often than the schema should. The shape is
owned by `bt-api` and validated before it is written; `bt-auth` stores the document opaquely and
never parses it. `user_id` is `account.id`, the table is reached through the **auth pool** and
never through a per-user brewing role, and it is **not** per-brewery — tenancy never enters it.
No legacy data is migrated: an existing `preferences.json` is ignored, because there is no account
to attach its values to before there are accounts, and inventing one is worse than defaults.

*Appearance is deliberately not in that table.* The theme (`modern` | `classic`), the mode
(`system` | `light` | `dark`) and the scale belong to the **screen**, not to the person: the same
brewer may want the classic desktop replica on one machine and the responsive modern view on
another, and a shared machine should keep its look when someone else signs in. So they are kept in
a **per-computer cookie, `bt_appearance`**, holding `{"theme","mode","scale"}`, and never sent to
the server as preferences. The cookie is `SameSite=Lax; Path=/; Max-Age=31536000` and `Secure`
when the page is HTTPS, matching the session cookie's flags; it is **not `HttpOnly`**, because the
browser itself must read it and apply the attributes before the first paint, and it carries no
identity, secret or session material. With this split, `language` and `decimal_separator` follow
the account across machines while `theme`, `mode` and `scale` follow the browser, which is the
behaviour the two kinds of choice actually want.

The preference routes are `GET`/`PUT`/`PATCH /api/preferences`, per-account and behind the same
session guard as every other `/api` route; `PATCH` merges one named choice at a time so concurrent
edits do not put back one another's stale values. The standalone no-auth build has no account to
key on, so it serves and accepts the defaults and the appearance cookie still works; nothing about
the options dialog is broken by running without accounts, it simply does not remember per person.

**The audit log.** `audit_event` is append-only, and answers what was done, by whom, and when.

```
audit_event
  id
  at             UTC, indexed — SQLite has no timestamp type, so epoch milliseconds
  actor_id       FK → account, NULLABLE: a failed login names no account
  actor_label    the username as typed, so a failure against an unknown name is still legible
  action         see below
  outcome        'ok' | 'denied' | 'error'
  ip             source address
  user_agent     truncated
  session_ref    which session did it — a copy, not a foreign key
  target_type  target_id    what was acted on
  detail         bounded JSON; never content
```

`session_ref` is a copy rather than a foreign key because a session is deleted at logout and the
record of what it did has to outlive it.

Actions in three groups:

- **Session** — `login`, `login_failed`, `logout`, `session_expired`, `lockout`.
- **Account** — `account_created`, `account_disabled`, `account_deleted`, `password_changed`,
  `password_reset`, `role_changed`, `avatar_changed`.
- **Library** — `tenant_provisioned`, `tenant_exported`, `tenant_deleted`, `library_imported`,
  `recipe_created`, `recipe_deleted`, `recipe_locked`.

Deliberately absent from that list: every edit a brewer makes. The recipe tables edit in place
now (Phase 8m), so a brewer dragging a hop amount would write a row here per keystroke — and
those rows would carry brewing data into the one store shared across every tenant, crossing the
isolation boundary the rest of this design is built to hold. Coarse lifecycle events say what an
account did. **Field-level history, if it is ever wanted, belongs in the tenant's own store**,
where it exports with the library it describes and stays behind the same namespace. This is the
one choice in this section worth confirming before it is built.

**Getting in.** There are three ways to have an account, and a server decides which of them it
offers.

*Somebody made you one.* A brewery's admin makes accounts in their own brewery; a superuser
makes them anywhere. This always works and needs nothing turned on.

*You made a brewery.* Off by default. A superuser may turn it on, and then the sign-in page
grows a second button beside the first: not *create an account* but **create a brewery**, which
is a sign-up form with the brewery's name on it as well. Whoever fills it in becomes the admin
of the brewery it makes — of that one and of nothing else. The button is absent, not disabled,
when the setting is off, and the route behind it refuses whether or not the button was drawn.

That setting lives in a `setting` table rather than in the configuration file, because it is a
thing a superuser changes from a screen rather than a thing a deployment declares; the file is
for what a container needs before it can serve anything.

An open server is a server anyone can make work for: each brewery is a namespace and a copy of
the shipped content, which is a megabyte or two each time. So creation is rate limited by
address like a login is, every one is recorded, and a superuser can close it again without a
restart. A server that expects to grow should still be closed and use invitations.

*You were invited.* A brewery's admin — and only into their own brewery — makes an invitation
and gets back a link. It names the brewery and the role the invitation will grant, and whoever
opens it chooses a username and a password and is thereby in.

```
invite
  id
  token_sha256   {k} NOT NULL UNIQUE   what is stored; the link carries the token itself
  brewery_id     who they will join
  role           what they will be: 'admin', 'user' or 'viewer' -- never 'superuser'
  created_by     which account offered it
  label          free text, so an admin can tell two unsent invitations apart
  created_at  expires_at             seven days by default
  accepted_at  accepted_by           NULL until it is used, and then never again
```

The token is 256 bits from the operating system and the table keeps only its SHA-256, for the
same reason a session does: what is stored cannot be replayed by whoever reads the table. It is
shown exactly once, when it is made, because there is nowhere to show it from afterwards.

Single use and dated. An invitation that has been accepted is not a credential any more, and one
left lying in an inbox for a year is not either. An admin can revoke one before it is used.

A link that is not a live invitation says so in the same words whichever way it is wrong —
unknown, expired, already used — because telling them apart tells somebody holding a guessed
token which guesses are close. Guessing 256 bits is not a real worry; saying so anyway costs a
sentence.

**Retention, and who may read it.** `BT_AUDIT_RETAIN_DAYS`, default 365, with a pruning job.
`login_attempt` stays a separate table rather than being merged into this one: it is hot, tiny
and pruned in minutes for rate limiting, where an audit row is kept for a year. Deleting an
account nulls `actor_id` and keeps the row — the record of an administrative action should not
vanish with its subject, and `actor_label` keeps it readable. Reading the log is admin-only and
paginated. IP addresses are personal data in most places this will run, which is the real reason
the retention default is a year rather than forever.

The runtime role gets `INSERT` and `SELECT` on `audit_event` and neither `UPDATE` nor `DELETE`;
the pruner runs as the provisioning role. Append-only is then the database's rule rather than
the application's good intentions. What never reaches the table is the list under *What is never
logged* below, plus avatar bytes and any brewing data past an id.

**Mechanism.**

- Passwords hashed with **Argon2id** (`argon2` crate), per-password random salt,
  parameters recorded in the stored hash string so they can be raised later. Existing
  hashes are re-hashed transparently on next successful login when parameters change.
- Password verification is constant-time; a failed lookup still performs a dummy hash
  so response timing does not reveal whether an account exists.
- Sessions are **server-side**: the cookie carries an opaque 256-bit random token
  (`rand::rngs::OsRng`), and the database stores only its SHA-256. Nothing about the
  user is encoded in the cookie, so revocation is immediate and total.
- Cookie flags: `HttpOnly`, `SameSite=Lax`, `Path=/`, and `Secure` unless
  `BT_DEV_INSECURE=1` is set for local HTTP development.
- Idle timeout 7 days, absolute lifetime 30 days, both configurable. Session token is
  rotated on login and on privilege change.
- CSRF: `SameSite=Lax` plus an `Origin`/`Sec-Fetch-Site` check on every state-changing
  request. Requests that fail the check are rejected with 403.
- Login rate limiting: per-account and per-IP exponential backoff recorded in
  `login_attempt`, with a lockout after repeated failures. Lockout is reported to the
  user as a generic failure, not as "this account is locked".

**Bootstrap.** There is no default password. On first boot with an empty `account`
table the server serves only a one-time setup page that creates the admin; every
other route returns 503 until that completes. Alternatively `BT_ADMIN_USER` and
`BT_ADMIN_PASSWORD_FILE` can seed the admin non-interactively for automated deploys,
and the server refuses to start if `BT_ADMIN_PASSWORD` is passed inline as an
environment variable.

**Deployment requirement.** The container must sit behind a TLS-terminating reverse
proxy. Running it on plain HTTP over a network exposes session cookies and passwords;
the server logs a loud warning at startup when `BT_DEV_INSECURE=1` is set.

**What is never logged:** passwords, session tokens, password-reset tokens, or the
`Cookie` and `Authorization` headers. The logging layer redacts these by name.

### A.1 Phase 10 work breakdown

New crate `bt-auth`, sitting between `bt-store` and `bt-api`. Implements §3.3.

- `bt-auth`: `account` / `account_avatar` / `session` / `login_attempt` / `audit_event`
  schema and migrations, Argon2id hashing, session issue/verify/revoke, rate limiting and
  lockout. Its own pool and its own namespace (`bt_auth`), unreachable from a `TenantStore`.
- Identifier normalisation in one place: NFKC + case fold producing `username_key` and
  `email_key`, with the uniqueness on those and never on the typed columns.
- Avatar handling: decode, downscale to 256×256, re-encode PNG or WebP, 10 MB cap on the
  upload and a ceiling on what the decoder may allocate, `sha256` as the ETag. The received
  bytes are never persisted and never served, and the interface checks the size before sending
  so the cap is never met halfway through an upload.
- `audit_event` writer: one call site per action, `INSERT`-only by grant, with the pruning job
  (`BT_AUDIT_RETAIN_DAYS`, default 365) running as the provisioning role.
- `bt-api` middleware: session extraction from the cookie, role guard per route,
  `Origin` / `Sec-Fetch-Site` CSRF check on mutating methods, redaction of
  credentials in the logging layer.
- Endpoints:
  - `GET  /api/auth/setup` / `POST /api/auth/setup` — first-run admin creation; 410
    once an account exists.
  - `POST /api/auth/login`, `POST /api/auth/logout`.
  - `GET  /api/auth/me` — current account and role.
  - `POST /api/auth/password` — change own password; revokes all other sessions.
  - `GET/POST/PATCH/DELETE /api/accounts` — admin only; account creation triggers
    tenant provisioning (Phase 11).
  - `GET  /api/library/status` — `provisioning` / `ready` / `failed`, for the
    "preparing your library" screen.
  - `GET/PUT/DELETE /api/auth/avatar` — own picture; `GET /api/accounts/{id}/avatar` for
    another's, ETag from the hash, admin or self only.
  - `PATCH /api/auth/me` — own display name and email.
  - `GET  /api/audit` — admin only, paginated, filterable by account, action and date.
- Tests: wrong password rejected; locked account reports a generic failure; session
  revoked on password change; `viewer` blocked from every write route; cross-origin
  POST rejected; cookie carries `HttpOnly` + `SameSite=Lax` + `Secure`; no secret
  appears in captured log output; timing of a login against a non-existent account is
  indistinguishable from one against a real account with a wrong password.
- Further tests: `Tom` and `tom` cannot both be created, and either logs in as the one account;
  an account with no email is valid and two of them do not collide; a JPEG with a payload
  appended survives re-encoding as a plain image and the appended bytes are gone; an upload that
  is not an image is refused before anything is stored; EXIF location in an upload is absent
  from what is served; `login`, `login_failed`, `logout` and `password_changed` each write
  exactly one `audit_event`; the runtime role cannot `UPDATE` or `DELETE` one; deleting an
  account leaves its audit rows with a null `actor_id` and a readable `actor_label`; a brewing
  edit writes no audit row at all.

**Done when:** an unauthenticated request to any data route returns 401, the setup
flow creates exactly one admin, and the test list above is green.

## Appendix B — Per-brewery isolation design

*Written while tenancy was in v1 scope and revised once the shape of it was settled: the tenant
is a **brewery**, not an account.*

Every brewery owns a private, physically separate brewing data store, and accounts belong to a
brewery. The Brewtarget schema inside each store is the untouched schema from Phase 1 —
isolation is achieved by giving each brewery its own namespace, never by adding an owner column
to the ported tables. That keeps the "schema identical, opens in the desktop app" guarantee
intact, and makes a brewery's export a file copy rather than a query.

**Why a brewery rather than an account.** Brewing is not a solitary activity in the places this
has to work: a club, a brewpub or a household wants one library of recipes and several people
with different rights over it. One store per account would make sharing a recipe an export and
an import. So a brewery is what owns the data, and the roles in Appendix A are roles *within*
one — an `admin` administers their own brewery and nobody else's.

Above all of them is the **superuser**, which is the account first-run setup creates. It is the
only role that can make or destroy a brewery, and it is deliberately not the same thing as a
brewery's own admin: a brewpub's head brewer administers their brewery without being able to
touch anybody else's, and the person running the server does not have to be a brewer at anyone's
to do their job. They do get a brewery of their own on first run, so a single-person install is
exactly what it was before any of this existed.

#### How each backend provides a namespace

| Backend | Isolation unit | Create | Connect | Drop |
| --- | --- | --- | --- | --- |
| **SQLite** | one file per brewery | create `$BT_DATA_DIR/users/<key>.sqlite` | `sqlite://…/users/<key>.sqlite` | delete file |
| **PostgreSQL** | one *schema* per brewery, inside one database | `CREATE SCHEMA bt_b_<key>` | same DSN, with `options=-c search_path=bt_b_<key>` fixed **at connect time** | `DROP SCHEMA bt_b_<key> CASCADE` |
| **MariaDB** | one *database* per brewery, on one server | `CREATE DATABASE bt_b_<key> CHARACTER SET utf8mb4` | same DSN with `/bt_b_<key>` as the default database | `DROP DATABASE bt_b_<key>` |

**The MariaDB answer.** MySQL and MariaDB have no schema-vs-database distinction —
`CREATE SCHEMA` is a documented synonym for `CREATE DATABASE`, and there is no
intermediate grouping level. So the PostgreSQL "schema per user" maps onto "database
per user" on the same server instance. Isolation, connection endpoint and credential
handling are identical; only the DDL verb and the way the namespace is selected
differ. Nothing about the design is weaker on MariaDB.

#### Namespace naming — the injection hot spot

Schema and database names **cannot be bound as query parameters**; they are
interpolated into DDL as text. This is the one place in the system where a tenant
identifier reaches SQL as a string, so:

- The name is `bt_b_<slug>_<key>` — for example `bt_b_ashdown_brewery_3f9a1c22`. It is
  readable on purpose: somebody holding a `psql` prompt or a directory listing at three in the
  morning should be able to tell which brewery they are looking at without a lookup table.
- The **slug is generated by the server from the brewery's name, never taken from it**. The name
  is normalised, lower-cased, and everything that is not an ASCII letter or digit becomes an
  underscore; runs are collapsed, the ends are trimmed, and the result is cut to 24 characters.
  A name that leaves nothing behind — one written entirely in a script with no ASCII — slugs to
  `brewery`, which is honest rather than clever.
- The `<key>` is eight hex characters from the same source of randomness as everything else. It
  is what makes the name unique, so two breweries called the same thing need no retry loop, and
  it is why the slug can be lossy without consequence.
- The whole name is validated against `^bt_b_[a-z0-9_]{1,24}_[0-9a-f]{8}$` immediately before
  every interpolation, in a single choke-point function. A value failing the check is a
  panic-worthy internal invariant violation, not a user error.

That the slug is derived from a name the brewer chose is worth being explicit about, because the
earlier rule said no part of an identifier may come from user-supplied text. What made that rule
necessary is that the identifier reaches SQL as interpolated text, and what answers it is the
validation rather than the provenance: the slug can only contain `[a-z0-9_]` both by how it is
built and by the regex it must pass immediately before use, and the two are independent. A name
of `"; DROP SCHEMA public CASCADE; --` slugs to `drop_schema_public_casc` — cut to length like
any other, and a perfectly ordinary identifier rather than a statement.
- Identifiers are additionally quoted per dialect (`"…"` for PostgreSQL, backticks for
  MariaDB) and path components are rejected outright for SQLite (no separators, no
  `.`, no `..`).

#### Connection management

- A `TenantPool` cache holds at most `BT_TENANT_POOL_MAX` (default 64) live pools,
  LRU-evicted, each with a small connection cap (default 4) and a 10-minute idle
  timeout. Total server connections are therefore bounded independently of the number
  of accounts.
- Pools are keyed strictly by **`(namespace key, database role)`**. A pool is never handed to a
  request bound to a different tenant — or to the same tenant under a different database role —
  this is the single most important invariant in the system, and it gets a dedicated concurrency
  test. With per-user database roles, a `viewer`'s pool cannot reuse a `Brewer` connection even
  in the same schema.
- For PostgreSQL the `search_path` is pinned in the connection string, not issued as a
  runtime `SET`. A pooled connection therefore cannot be recycled carrying another
  tenant's search path. **Never call `SET search_path` at runtime.**
- The database **role is pinned in the connection string** (`user=<db_role>`, no password,
  `pg_hba trust`): a request **connects as its own role** rather than issuing a runtime
  `SET ROLE` / `SET SESSION AUTHORIZATION`. **Never switch role at runtime**, for the same
  reason `search_path` is never `SET`.

#### Database roles, not one

Provisioning needs `CREATE SCHEMA` / `CREATE DATABASE` / `CREATE ROLE` / `GRANT`;
serving requests does not. Running everything as one all-powerful role means an
application-level SQL flaw can drop every tenant. There are **three tiers**, not two,
plus **one role per user**.

**Provisioning + master tier (server-side, operator-set):**
- `BT_PROVISION_DB_URL` — the DDL role: `CREATE SCHEMA`, `CREATE DATABASE`, `CREATE TABLE`,
  `ALTER`, `CREATE ROLE`, `ALTER ROLE`, `ALTER SCHEMA … OWNER TO`, `ALTER DEFAULT PRIVILEGES`,
  `GRANT`, `REVOKE`, `DROP ROLE`, `DROP SCHEMA`, `CREATE DATABASE`, migrations, and pruning of
  `bt_auth`. **Used only by provisioning/deprovisioning and migration; never a normal request.**
  Optional; falls back to `BT_DB_URL` with a startup warning.
- `BT_DB_URL` — the **master runtime role**: DML only, plus `USAGE` on existing namespaces;
  source of host/database for deriving per-user URLs; **`BT_DB_URL` requests are made only by a
  `superuser` (Admin)**. Never used for provisioning. 
- `BT_AUTH_DB_URL` — the **auth store** `bt_auth`, separate, never the brewing store, **never
  granted to per-user roles**. See Appendix A.
- `BT_ADMIN_USER` + `BT_ADMIN_PASSWORD_FILE` (or config file / ENV; **no inline password**, **no
  default**) — seeds the first `superuser` non-interactively; **Admin = superuser**. 

**Per-user tier (server-generated, kept in `bt_auth`; see *Per-user database roles* below):**
- one generated database role per account (`db_role`), `LOGIN`, **no password**, granted **only**
  on its own brewery namespace, into one of **`Owner` / `Brewer` / `Viewer`**; **not** granted
  `bt_auth`, any other namespace, or `BT_PROVISION`.

#### Defence in depth: what stops a request reaching the wrong tenant

The one risk the in-process design carries that a process-per-tenant one does not is a request
authenticated as one account executing its SQL inside another account's namespace. Six things
could cause that, and they do not share an answer, so they are defended separately.

**Make it unrepresentable.** Three of the six stop being runtime problems once the handle cannot
be obtained in the first place.

- *No store on the shared state.* `AppState` holds a `Store` today (`bt-api/src/state.rs`), which
  is right for a single-user server and fatal for a multi-tenant one: every handler would keep an
  ambient path to *a* store, and only review would stand between that and the wrong one. The
  field goes. A handler receives a `TenantStore` from a `FromRequestParts` extractor that mints
  one from the session and from nothing else — never from a header, a query parameter, a path
  segment or a cookie field.
- *Private constructors.* `TenantKey` and `TenantStore` keep their fields and their constructors
  private to `bt-tenant`, so `Store::connect` is not reachable from `bt-api` at all. The rule is
  then held by the type system rather than by a convention somebody has to remember.
- *A compile-fail test.* `trybuild` asserts that unreachability, so the day the constructor is
  re-exported for a good reason the build says so rather than the reviewer.

**Let the database enforce it.** The tiers above bound what the application may do; they do
not stop a correctly-privileged runtime role from reading the wrong namespace. Issuing **one
database role per user** (plus per-brewery `Owner`/`Brewer`/`Viewer` groups), granted only on
that brewery's own namespace, does: a mis-keyed pool then fails with
`permission denied for schema …` instead of quietly serving somebody else's recipes, a `Viewer`
cannot write even if the application forgets to check, and the master `BT_DB_URL` is not reached
except by a `superuser`. That is the single change that converts a silent leak into a loud
error, and it is the one with real design weight, since the role is generated at provisioning
time and recorded in the auth store. Connection counts rise modestly — pools are now
`(namespace, db_role)`, still bounded by `BT_TENANT_POOL_MAX`. Catalogue pressure rises with the
role count, which keeps the ceiling where *Costs* below already puts it.

#### Per-user database roles

- **On account creation** (and brewery provisioning), server-side with `BT_PROVISION_DB_URL`,
  atomically with storing the account in `bt_auth`: `CREATE ROLE "<db_role>" LOGIN` **no
  `PASSWORD`**, then grant into the account's **tier group** (`Owner`/`Brewer`/`Viewer`) and onto
  the account's **own brewery namespace only**. Brewery admin = `Owner`, **exactly one per
  brewery**, schema `OWNER TO`. Nothing is granted on `bt_auth`, other namespaces, `public`
  data, or `BT_PROVISION`. 
- **`db_role` name** is **server-generated and safe-validated**, **never derived from
  `username`** (`username` is not charset-restricted; `username_key` is NFKC + case-fold, not
  `[a-z0-9_]`). One choke-point regex + per-dialect quoting, same rule as namespace keys; recorded
  as `account.db_role`. The three group names `Owner`/`Brewer`/`Viewer` are constants. The app
  `role` `'admin'|'user'|'viewer'` is **not renamed**. 
- **No secret.** No generated DB password is stored, nothing user-defined is stored in plain
  text; **no `Cookie`/`Authorization`/password/token logging**; `bt_auth` is not reachable from a
  per-user pool. 
- **App→DB mapping.** app `viewer`→`Viewer`, `user`→`Brewer`, `admin`→`Owner`, `superuser`→master
  `BT_DB_URL`, keeping app `role` `admin` distinct from `superuser` (no rename; see
  `Owner/Brewer/Viewer` above). App authorisation (`may_write`, `is_admin`, `is_superuser`,
  CSRF, `viewer` read-only) remains **and** DB `permission denied` is defence in depth. 
- **Request connection.** per request, from the authenticated account only (never header/query/
  body/cookie), build `…user=<db_role>&no-password…` + pinned namespace; **connect as, no
  `SET ROLE`**; pool `(ns, db_role)`; `before_acquire` `current_schema()`. 
- **Database authentication: `pg_hba.conf`.** PostgreSQL configured `host all all <server-ip>/32
  trust` (server reachable only from its own host/firewalled; `hostssl` preferred where TLS is
  available; **never `trust all all 0.0.0.0/0`**). Because trust has no per-role DB password, a
  process able to reach the server IP could connect as any role — per-user roles are then
  app-level defence-in-depth; `BT_PROVISION_DB_URL`, `bt_auth`, `BT_DB_URL`, `BT_ADMIN_*` secrets
  stay secret, from files not inline. **MariaDB has the same shape** (`CREATE USER`+`CREATE
  ROLE`, `GRANT … ON <db>.*`, `SET DEFAULT ROLE`, no password + host trust for the server IP,
  per-tenant database); exact `pg_hba`-equivalent (`host`/`auth_socket`/TLS) differs and is
  settled on MariaDB. 
- **Lifecycle.** app-role change re-applies grants; disable → `NOLOGIN` + revoke sessions;
  delete → `REVOKE` + `DROP ROLE`; brewery delete → drop role + `DROP SCHEMA`; transfer admin →
  `OWNER TO`. 
- **Passwords are unchanged.** This is the *database* role; **application login stays Argon2id
  server-side** (`account.password_hash`; never MD5/SHA; never plaintext; constant-time verify;
  `verify_absent`; rehash). Client does not send a pre-hashed password. SQLite has no database
  roles; no-auth single-user is unaffected.

**Assert what cannot be prevented.** The pool cache is bookkeeping, and bookkeeping can be wrong.

- *The pool carries its key.* `TenantStore` checks `self.key == self.pool.key` before it issues a
  query. Near-free, and it catches an eviction-and-rebuild race in the LRU. A mismatch is an
  internal invariant violation: it fails the request loudly and is never allowed to fall through.
- *The connection is asked what namespace it is in.* On checkout (`sqlx`'s `before_acquire`):
  `SELECT current_schema()` on PostgreSQL, `SELECT DATABASE()` on MariaDB,
  `PRAGMA database_list` on SQLite. Always on in debug and test builds, sampled in release. This
  is the check that catches a recycled PostgreSQL connection carrying another tenant's
  `search_path` — the hazard the "pin it in the DSN, never `SET` at runtime" rule exists for.
- *A canary that is not a table.* `COMMENT ON SCHEMA bt_b_<key> IS '<key>'` on PostgreSQL is free
  and invisible to the desktop application; SQLite has the filename, which serves the same
  purpose. A namespace that cannot name itself is not opened.

**Two leak paths that are not about handles.** Both are easy to miss because neither involves a
pool.

- *In-process caches.* Row ids are per-namespace integers, so recipe 5 exists in every tenant. A
  memo keyed by a bare id serves the wrong one. The rule is that no cache key omits the tenant
  key. The live example is `AppState::Preferences`, which is server-global today and has to
  become per-account — see the work breakdown.
- *Background work.* Provisioning, migration and the snapshot job run without a session, so there
  is no extractor to mint their handle. They take a `TenantKey` as an explicit argument and never
  capture one from a struct that may have moved on.

**Considered and rejected**, so they are not proposed again:

- *PostgreSQL row-level security.* It needs ownership columns on the ported tables, which §3.3
  constraint 1 forbids and which would end the "opens unchanged in the C++ desktop app"
  guarantee. RLS is the alternative to this whole design, not an addition to it.
- *A marker table inside each namespace.* Same objection: 39 tables is the guarantee, 40 is not.
  Hence the schema comment above, which is metadata rather than a table.
- *A phantom-typed `Store<T: Tenant>`.* The tenant is a runtime value, so the parameter would
  carry no information the key does not. It buys nothing over private constructors.

**Where the risk actually remains.** On SQLite the file path *is* the credential, so there is no
database-level enforcement to add: a wrong path silently opens a different file, and the private
constructors, the key check and the checkout assertion are the whole defence. PostgreSQL and
MariaDB get the per-tenant role on top, which is what makes a bug fail loudly rather than
quietly.

#### SQLite as a multi-tenant store — supported, and warned about

A tenant per SQLite file is **supported on every path tenancy takes**: provisioning, opening,
migrating, exporting and dropping all work, and the tests in B.1 run against it like the other
two backends. There is a good reason to want it. Isolation is physical rather than logical, so a
tenant's library is a file: backing one up is a copy, exporting one is a copy, deleting one is an
unlink, and that file opens in the C++ desktop application unchanged. Write contention is
per-tenant rather than per-server, which is a property the shared-server backends do not have at
all. For a household, a club, or a few dozen brewers who already trust each other, it is the
right choice and needs no server to administer.

What it cannot do is fail loudly. Everything in *Defence in depth* above applies except the one
entry under "let the database enforce it": there is no role to grant, so a handle that is wrong
despite the private constructors, the key check and the checkout assertion opens the wrong
library and says nothing. On PostgreSQL the same bug is a permission error in the log. That is
the whole of the difference, and it is a difference in the **second** line of defence, not the
first — but a second line is exactly what is worth having when the first one is application code.

Two operational limits come with it, neither fatal and both worth stating. Every live tenant
holds an open file descriptor, so `BT_TENANT_POOL_MAX` is also a file-handle budget and the
process needs an `RLIMIT_NOFILE` to match. And `users/` becomes a directory with one file per
account, which large filesystems handle well and some network ones do not.

So the recommendation, stated once and meant: **run PostgreSQL for a deployment whose tenants
have no particular reason to trust each other.** The server says so itself rather than leaving it
to a document — starting multi-tenant on SQLite logs a warning at startup naming the missing
enforcement and the recommended backend, in the same way §3.3 warns on a non-loopback `BT_BIND`
and Appendix A warns on `BT_DEV_INSECURE`. It is a warning and not a refusal: the configuration
is supported, and the operator is the one who knows whether their brewers are strangers. Where
even PostgreSQL with per-tenant roles is not enough, the pinned single-tenant mode behind a front
end is the next step up, as §5 describes.

#### Configuration, and a server that has not been configured yet

Until now the server has been configured entirely by environment variables, which suits a
container and suits nothing else. A brewer putting this on a machine at home should not have to
learn what an environment variable is to say "use SQLite, here is my name, here is my password".

**Precedence is the command line, then the environment, then the file, then default.** A
variable that is set always wins over the file, so a container stays exactly as declarative as
it is now and nothing the wizard writes can quietly override a deployment; and `--config`
outranks both, because somebody typing it is being more specific than an environment set up for
them.

`--config <dir>` names one writable directory and everything the server writes goes in it: the
configuration file, the accounts, and any SQLite database the wizard is asked to make. That is
what a container mounts a volume at — `docker run -v brewtarget:/config brewtarget --config
/config` — and it is why the setup page offers a SQLite path inside it rather than one relative
to wherever the process started, which would put the database inside the image, where it lasts
exactly as long as the container.

```toml
[database]
url = "postgres://brewtarget@db/brewtarget"     # BT_DB_URL
# auth_url is OPTIONAL.  When omitted on PostgreSQL/MariaDB, auth auto-derives `bt_auth`
#   on the same server with the same credentials (schema `bt_auth` / database `bt_auth`).
#   SQLite is not a derived default; no `auth.sql`.  re-namespaces explicitly; explicit wins. 
auth_url = "postgres://brewtarget@db/brewtarget?options=-c%20search_path%3Dbt_auth"  # BT_AUTH_DB_URL
provision_url = "postgres://ddl@db/brewtarget"  # BT_PROVISION_DB_URL

[server]
bind = "127.0.0.1"                              # BT_BIND
port = 8080                                     # BT_PORT
```

**A server with no configuration serves one page.** With neither `BT_DB_URL` nor a config file,
there is nothing to open and nothing to serve, so rather than refusing to start it starts
*unconfigured*: every route answers 503 except the setup one, which asks which backend to use,
takes the connection details, **tests them before writing anything**, and then creates the
superuser and its brewery. The configuration is written, the stores are opened, and the server
begins serving — without a restart, because telling somebody to restart a thing they have just
configured through its own web page is an admission that the page did not work.

That no-restart requirement is the only part of this with real weight: the store handles have to
be replaceable while the process is running. `AppState` holds them behind one swappable cell and
the routes keep asking it for a store exactly as they do now, which is the same seam §3.3's
second constraint has been protecting all along.

Nothing here weakens the first-run rules in Appendix A. There is still no default password, the
setup route is still gone the moment an account exists, and a configured server with no accounts
still serves only the page that makes the first one.

#### Taking a copy away

A brewery's admin can download their whole library and put it back, from a screen of their own.

**Not a database dump.**  `pg_dump` and `mysqldump` are not in the image, produce three
incompatible things, and -- the part that decides it -- restoring one means *executing* it. A
backup file somebody is invited to upload is untrusted input, and a SQL dump is a program. A
restore would then be "run this as me", which is the whole of the attack.

So a backup is **every row of the brewery's tables, as data**: a header saying which format and
which schema version it is, and then the rows. Faithful where an export is not -- it keeps brew
logs, inventory, folders, snapshots and the keys that tie them together -- portable across the
three backends, because it is the ported schema rather than one backend's idea of it, and
inert, because restoring it is typed inserts into tables we already know the shape of. Nothing
in the file is executed, and nothing in it can name a table that is not in the schema.

Restoring **replaces** the library, so:

- It is the brewery's admin or a superuser, and it lands in **their own** brewery. The file
  records which brewery it came from, for a person reading it; that is never what decides where
  it goes. Taking the target from the session is what stops a file being a way into somebody
  else's brewery.
- It is all or nothing. A restore that stops halfway leaves a brewery with some of its old
  library and some of its new one, which is worse than either, so it happens in one transaction
  and the rows go in in dependency order rather than with the foreign keys switched off.
- A file from a newer schema than this server is refused rather than half-understood.
- It is asked for twice, and recorded.

The rows are written and read by generated code, from the same schema the tables come from, so
a column added to the port is in the backup the day it is added rather than the day somebody
remembers.

#### Provisioning lifecycle

Tenant state lives in the auth store (`tenant` table: key, account id, backend,
status, schema version, created/last-opened timestamps). Status is one of
`provisioning`, `ready`, `failed`, `deleting`.

1. **Create** (on brewery creation, by a superuser): slug the name and allocate a key → create
   the namespace → create a database role that may reach only that namespace → apply the DDL →
   seed `data/DefaultContent*` → mark `ready`. Runs as a background job; somebody who signs in
   before it finishes sees a "preparing your library" screen. The brewery's first admin is made
   in the same step, because a brewery nobody can administer is not a finished brewery.
2. **Open**: look up tenant → check its schema version → migrate if behind, under a
   per-tenant lock (`pg_advisory_lock` / `GET_LOCK` / SQLite file lock) so two
   concurrent requests cannot migrate the same tenant twice.
3. **Export**: BeerJSON export, plus a raw store copy (file copy for SQLite,
   `pg_dump --schema` for PostgreSQL, `mysqldump` for MariaDB).
4. **Delete**: admin-confirmed, two-step. The account is disabled and all its sessions
   revoked immediately; the namespace is dropped after a grace period
   (`BT_TENANT_GRACE_DAYS`, default 7), and an export is taken first.

#### Costs

Seeding costs roughly 1–3 MB per tenant (the default content is 1.6 MB of source
files, 820 KB as a built SQLite). A thousand accounts is single-digit GB, which is
fine. Catalogue pressure is the real ceiling: PostgreSQL carries each schema's tables
in `pg_class`, and MariaDB creates a filesystem directory per database and slows down
on `information_schema` scans. Treat low thousands of tenants per server as the
supported range, and document sharding as the answer beyond that.

### B.1 Phase 11 work breakdown

Implements Appendix B. New crate `bt-tenant`, between `bt-store` and `bt-api`.

In the order it has to be built, because each step is what makes the next one testable:

1. **Configuration.** `bt-config`: the TOML file, the precedence (environment, then file, then
   default), and writing back only what the environment did not supply. No behaviour change yet
   — the server reads its settings through it and everything carries on as before.
2. **An unconfigured server.** `AppState` holds its stores behind a swappable cell; a server
   with no database configured starts anyway and answers 503 everywhere but the setup route.
   Still no breweries: the wizard writes the configuration, opens the stores, and hands over to
   the first-run page that already exists.
3. **The brewery.** The `brewery` table in the auth store, `account.brewery_id`, the `superuser`
   role, and the slug-and-key naming with its choke point. Every existing account becomes a
   member of one brewery, made by the migration, so a server that already has accounts keeps
   working without anybody doing anything.
4. **Namespaces.** `Namespace` per backend (SQLite file, PostgreSQL schema, MariaDB database)
   behind one trait, and the per-brewery database role that goes with it. Creating, opening,
   migrating, exporting, dropping.
5. **Resolution.** `TenantPool`, and `AppState::store()` answering with the store belonging to
   the brewery of whoever is asking. This is the step every handler has been written for and
   none of them change.
6. **The screens.** Breweries for a superuser, and the account screens learning that an admin
   administers one brewery rather than the server.
7. **Getting in.** The `setting` table and the switch a superuser throws, *create a brewery*
   beside *sign in*, and invitations: making one, the link, accepting it, revoking it.
8. **Taking a copy away.** Backup and restore of a brewery's whole library, as data rather than
   as a dump, from a screen its admin can reach.

The rest of this list is what those steps consist of.

- `bt-config`: TOML at `$BT_STATE_DIR/brewtarget.toml`, environment-wins precedence, and a
  write that records only what the environment did not supply.
- An unconfigured mode: no database, no refusal to start, 503 everywhere but the setup route,
  and a wizard that tests a connection before it writes anything.
- `AppState` holds its stores behind a swappable cell so the wizard needs no restart.
- The `brewery` table, `account.brewery_id`, the `superuser` role, and a migration that puts
  every existing account into a brewery of its own so an upgrade changes nothing for anyone.
- `Namespace` abstraction with the three backend implementations (SQLite file,
  PostgreSQL schema, MariaDB database), behind one trait: `create`, `open`, `migrate`,
  `export`, `drop`.
- The identifier choke-point: slugging a brewery's name, key generation,
  `^bt_b_[a-z0-9_]{1,24}_[0-9a-f]{8}$` validation, and per-dialect quoting, all in one module
  with no other call path to DDL.
- `TenantPool` LRU cache, bounded pools, strict keying `(namespace, db_role)`, PostgreSQL
  `search_path` pinned in the DSN.
- Database roles not one: provisioning (`BT_PROVISION_DB_URL`, DDL only, never requests),
  master runtime (`BT_DB_URL`, `superuser`-only requests, DML), auth (`BT_AUTH_DB_URL` → `bt_auth`,
  never granted), **and one generated per-user role per account.**
- `tenant` table in the auth store; provisioning as a background job with
  `provisioning` / `ready` / `failed` / `deleting` states.
- Per-tenant migration lock (`pg_advisory_lock` / `GET_LOCK` / SQLite file lock).
- Per-tenant export, and two-step deletion with a grace period and a pre-drop export.
- `bt-api` resolves the tenant from the authenticated account on **every** request.
  The tenant is never read from a header, query parameter, or cookie field.
- The `Store` field is removed from `AppState`, and `TenantStore` reaches a handler only
  through a `FromRequestParts` extractor. `TenantKey` and `TenantStore` keep private fields
  and private constructors, so `Store::connect` is unreachable from `bt-api`.
- The key check on every query, and the `before_acquire` namespace check (`current_schema()` /
  `DATABASE()` / `PRAGMA database_list`), on in debug and test builds and sampled in release.
- **Per-user database roles** on PostgreSQL and MariaDB, generated at provisioning time and
  held in the auth store (`db_role`, no secret), granted only on that user's own brewery
  namespace, in `Owner`/`Brewer`/`Viewer`; **one `Owner` per brewery**; `LOGIN` no password +
  `pg_hba` trust server-IP; **not** `SET ROLE`.
- `COMMENT ON SCHEMA` carrying the key, checked when a namespace is opened.
- Multi-tenant SQLite is implemented on every path — provision, open, migrate, export, drop —
  and warned about: a startup warning naming the enforcement it cannot provide and recommending
  PostgreSQL, worded like the `BT_BIND` and `BT_DEV_INSECURE` warnings and, like them, not a
  refusal. `BT_TENANT_POOL_MAX` is documented as a file-handle budget, and the server checks
  `RLIMIT_NOFILE` against it at startup rather than discovering the ceiling under load.
- **Preferences become per-account.** `AppState::Preferences` is server-global today and lives
  in one rewritten file under the state directory; it moves into `bt_auth.preference`, one JSON
  row per account, keyed by `account.id` and reached through the auth pool — never a tenant
  predicate and never a brewing table (Appendix A, *Preferences*). The per-computer appearance
  cookie (`bt_appearance`) stays a browser concern and is not stored server-side. Any other
  per-brewer state the state directory holds moves the same way, or is deleted if the account is
  deleted.
- Background jobs — provisioning, migration, snapshotting — take a `TenantKey` as an argument
  and never capture a handle.
- Ordering: the session layer runs **before** the version and lock guards, which take the
  resolved tenant rather than the shared state they take today (`bt-api/src/router.rs`).

**Tests, on all three backends:**

- Two breweries writing concurrently never observe each other's rows.
- A brewery's admin may manage its accounts and is refused every route that touches another
  brewery; only a superuser may make or destroy one.
- A name of `"; DROP SCHEMA public CASCADE; --` slugs to an ordinary identifier, and a name in a
  script with no ASCII in it slugs to `brewery` rather than to nothing.
- Two breweries given the same name get two namespaces, and neither has to retry.
- A server started with no configuration serves the wizard and nothing else, and a wizard given
  a connection that does not work says so without having written a configuration file.
- An environment variable beats the file; the file beats the default; and the wizard does not
  write what the environment already said.
- A server whose accounts predate breweries comes up with each of them in a brewery of its own.
- With registration off the sign-up route is refused whether or not a button was drawn for it,
  and with it on a brewery made that way has exactly one account, which is its admin.
- An invitation is single use: the second attempt is refused, and so are an expired one, a
  revoked one and one that never existed — all in the same words.
- An invitation only ever lands in the brewery that made it, whatever the account that accepts
  it asks for, and an admin cannot make one for a brewery that is not theirs.
- The token is never stored, never logged and never served; it appears once, in the answer to
  the request that made it.
- A request bound to tenant A can never be served a pool belonging to tenant B, under
  concurrent load with an undersized pool cache that forces eviction and rebuild.
- On PostgreSQL, a recycled connection always reports the expected `search_path`.
- A namespace key failing the regex aborts before any SQL is issued; a crafted
  username containing `"; DROP SCHEMA` has no effect on the generated identifier.
- Dropping tenant A leaves tenant B intact, and the dropped namespace is gone from
  `information_schema` / the filesystem.
- A tenant at schema v19 is migrated to v23 on first open, exactly once, under
  concurrent first requests.
- The runtime role cannot create or drop a namespace.
- A tenant's own role is refused by another tenant's namespace: the failure is a permission
  error from the database, not a row from the wrong library.
- `trybuild` confirms a `bt-api` source file calling `Store::connect` does not compile.
- A pool whose key does not match the request's key fails the request rather than serving it,
  and a PostgreSQL connection recycled across tenants is caught by the checkout check.
- Starting multi-tenant on SQLite emits the warning; starting on PostgreSQL or MariaDB, or
  single-tenant on SQLite, does not. The warning names no credential, path or key.
- A pool cache larger than the process file-handle limit is refused at startup, not at the
  request that would have exhausted it.

**Done when:** the test list above is green on SQLite, PostgreSQL and MariaDB, and an
exported tenant store opens unchanged in the C++ desktop app.
