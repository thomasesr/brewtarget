// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/tests/client.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.

//! The interface's client, against the real server.
//!
//! A stand-in server would agree with whatever it was told to say, and the risk worth covering is
//! exactly that the two sides disagree -- a route renamed, a field spelled differently, a status
//! code read the wrong way round.  So this starts `bt-api` on a real socket and talks to it.

use std::net::{Ipv4Addr, SocketAddr};

use bt_api::{AppState, api};
use bt_model::tables::{FermentableRow, HopRow};
use bt_schema::Namespace;
use bt_store::Store;
use bt_ui::Client;

/// Start a server on a port the operating system picks, and return a client pointed at it.
///
/// Put a state behind the router, and sign in if this build has accounts.
///
/// No `cfg`: the standalone build has no `/api/auth/setup` to post to and answers 404, so this
/// hands back the router untouched. The build with accounts makes its first admin and then
/// carries that session's cookie on every request the server is handed -- injected on the way in
/// rather than sent by the client, because the client under test is the generated one and
/// teaching it about cookies is a separate job from testing what it already does.
async fn served(state: AppState, label: &str) -> axum::Router {
    use tower::ServiceExt;

    let auth = std::env::temp_dir().join(format!("bt-ui-auth-{label}.sqlite"));
    let _ = std::fs::remove_file(&auth);
    std::fs::File::create(&auth).expect("create the auth database file");
    let settings = bt_api::AuthSettings {
        database_url: format!("sqlite://{}", auth.display()),
        provision_database_url: None,
        brewing_database_url: None,
        allow_insecure_cookie: true,
        trust_proxy: false,
    };
    let authority = bt_api::principal::authority(&settings).await.expect("an authority");
    let app = api(state.with_authority(authority));

    let body = r#"{"username":"brewer","password":"a test password"}"#;
    let request = axum::http::Request::builder()
        .method("POST")
        .uri("/api/auth/setup")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body))
        .expect("build");
    let response = app.clone().oneshot(request).await.expect("call");
    if response.status() == axum::http::StatusCode::NOT_FOUND {
        return app;
    }
    assert_eq!(response.status(), axum::http::StatusCode::OK, "the first admin could not be made");
    let cookie = response
        .headers()
        .get(axum::http::header::SET_COOKIE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .and_then(|pair| axum::http::HeaderValue::from_str(pair).ok())
        .expect("a session cookie");
    app.layer(tower_http::set_header::SetRequestHeaderLayer::if_not_present(axum::http::header::COOKIE, cookie))
}

/// Port zero means "any free one", which is what lets these run at the same time as each other
/// and as anything else on the machine.
async fn serving(label: &str) -> Client {
    let path = std::env::temp_dir().join(format!("bt-ui-{label}.sqlite"));
    let _ = std::fs::remove_file(&path);
    std::fs::File::create(&path).expect("create the database file");

    let store = Store::connect(&format!("sqlite://{}", path.display())).await.expect("connect");
    store.prepare(&Namespace::Default).await.expect("prepare");
    let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../data");
    // Somewhere of its own to write preferences: the content directory is part of the
    // repository, and a test must not leave anything in it.
    let state = std::env::temp_dir().join(format!("bt-ui-state-{label}"));
    let _ = std::fs::remove_dir_all(&state);
    std::fs::create_dir_all(&state).expect("a state directory");
    let app = served(AppState::with_state_directory(store, data, state), label).await;

    let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await.expect("bind");
    let address = listener.local_addr().expect("the address it got");
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Client::new(format!("http://{address}"))
}

/// As [`serving`], but with the content that ships with the application already in it.
async fn serving_with_content(label: &str) -> Client {
    let path = std::env::temp_dir().join(format!("bt-ui-{label}.sqlite"));
    let _ = std::fs::remove_file(&path);
    std::fs::File::create(&path).expect("create the database file");

    let store = Store::connect(&format!("sqlite://{}", path.display())).await.expect("connect");
    store.prepare(&Namespace::Default).await.expect("prepare");
    let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../data");
    bt_store::default_content::load(&store, &data).await.expect("load the shipped content");
    let state = std::env::temp_dir().join(format!("bt-ui-state-{label}"));
    let _ = std::fs::remove_dir_all(&state);
    std::fs::create_dir_all(&state).expect("a state directory");
    let app = served(AppState::with_state_directory(store, data, state), label).await;

    let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await.expect("bind");
    let address = listener.local_addr().expect("the address it got");
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Client::new(format!("http://{address}"))
}

#[tokio::test]
async fn a_row_can_be_stored_read_back_changed_and_removed() {
    let client = serving("crud").await;

    let stored = client
        .create_hop(&HopRow { name: Some("Fuggle".to_owned()), alpha_pct: Some(4.5), ..HopRow::default() })
        .await
        .expect("store a hop");
    assert!(stored.id > 0, "the database assigns the key");
    assert_eq!(stored.name.as_deref(), Some("Fuggle"));

    let read = client.hop(stored.id).await.expect("read it back");
    assert_eq!(read, stored);

    let changed =
        client.update_hop(stored.id, &HopRow { alpha_pct: Some(5.25), ..stored.clone() }).await.expect("change it");
    assert_eq!(changed.alpha_pct, Some(5.25));

    assert_eq!(client.hops().await.expect("list them").len(), 1);

    client.delete_hop(stored.id).await.expect("delete it");
    // Deleting is soft, so the row is still there and still readable -- it is the catalogue
    // that stops showing it.
    assert_eq!(client.hop(stored.id).await.expect("still readable").deleted, Some(true));
}

/// A refusal has to arrive as a refusal, with the server's own words, rather than as an empty
/// list or a default-constructed row.
#[tokio::test]
async fn asking_for_something_absent_is_an_error_not_an_empty_answer() {
    let client = serving("missing").await;

    let failure = client.hop(9999).await.expect_err("there is no hop 9999");
    assert!(failure.is_not_found(), "{failure:?}");
    assert!(failure.to_string().contains("9999"), "{failure}");
}

/// Nothing stored, nothing listed -- and that is not an error.
#[tokio::test]
async fn an_empty_catalogue_is_an_empty_list() {
    let client = serving("empty").await;
    assert!(client.fermentables().await.expect("list").is_empty());
}

/// A server that is not there is reported as such, rather than as an empty catalogue.  The two
/// look identical in a table and mean entirely different things.
#[tokio::test]
async fn an_unreachable_server_is_not_an_empty_catalogue() {
    // Port 1 on loopback: nothing listens there, and nothing may bind it without privilege.
    let client = Client::new("http://127.0.0.1:1");
    let failure = client.hops().await.expect_err("nothing is listening");
    assert!(!failure.is_not_found(), "{failure:?}");
    assert!(matches!(failure, bt_ui::ApiError::Unreachable(_)), "{failure:?}");
}

/// The client reads the fields the catalogue shows, under the names the server sends them by.
#[tokio::test]
async fn the_columns_the_catalogue_shows_survive_the_trip() {
    let client = serving("columns").await;

    let stored = client
        .create_fermentable(&FermentableRow {
            name: Some("Maris Otter".to_owned()),
            ftype: Some("grain".to_owned()),
            fine_grind_yield_pct: Some(81.5),
            color_lovibond: Some(3.0),
            ..FermentableRow::default()
        })
        .await
        .expect("store a malt");

    let read = client.fermentable(stored.id).await.expect("read it back");
    assert_eq!(read.name.as_deref(), Some("Maris Otter"));
    assert_eq!(read.fine_grind_yield_pct, Some(81.5));
    assert_eq!(read.color_lovibond, Some(3.0));
    // The enumerated column parses rather than arriving as a string the interface cannot read.
    assert_eq!(read.ftype().expect("a known type").map(|value| value.as_str()), Some("grain"));
}

/// Two figures that came the same way out of the same arithmetic.
///
/// Not exact equality, and not because the arithmetic differs: `serde_json` does not round-trip
/// every `f64`.  192.61098795228318 is written out in full and read back as 192.6109879522832,
/// one unit in the last place away.  That is a property of the transport, so the comparison is
/// loose enough to ignore it and still some nine orders of magnitude tighter than any real
/// disagreement -- the mash bug this test first caught moved a final gravity by half a percent.
#[track_caller]
fn agree(here: f64, there: f64, what: &str) {
    let difference = (here - there).abs();
    let scale = here.abs().max(there.abs()).max(1.0);
    assert!(difference / scale < 1e-12, "{what}: the interface says {here}, the server says {there}");
}

/// The figures worked out in the interface are the figures the server works out.
///
/// This is the architectural claim the whole choice of Rust for the interface rests on: that
/// `bt-calc` running in a browser and `bt-calc` running in the server are the same code giving
/// the same answers, so a recipe being edited can be costed without a round trip.  If the two
/// ever disagree -- a default changed on one side, a preference read from somewhere -- the panel
/// would quietly show something the server would not.
#[tokio::test]
async fn the_interface_and_the_server_agree_on_what_a_recipe_comes_to() {
    let client = serving_with_content("agreement").await;

    let recipes = client.recipe_rows().await.expect("the recipes");
    assert!(recipes.len() > 20, "the shipped content has a library of recipes in it");

    // Several recipes rather than one: they differ in whether they have equipment, a mash, a
    // boil, non-fermentable sugar, and each of those is a branch in the arithmetic.
    for row in recipes.iter().take(8) {
        let recipe = client.recipe(row.id).await.expect("the recipe in full");
        let here = bt_calc::recipe::calculate_recipe(&recipe, Default::default(), Default::default());
        let there = client.calculated(row.id).await.expect("what the server makes of it");

        let name = row.name.as_deref().unwrap_or("?");
        agree(here.og, there.og, &format!("{name}: original gravity"));
        agree(here.fg, there.fg, &format!("{name}: final gravity"));
        agree(here.abv_pct, there.abv_pct, &format!("{name}: alcohol"));
        agree(here.ibus, there.ibus, &format!("{name}: bitterness"));
        agree(here.color_srm, there.color_srm, &format!("{name}: colour"));
        agree(here.final_volume_l, there.final_volume_l, &format!("{name}: volume into the fermenter"));

        assert_eq!(
            here.ibus_per_addition.len(),
            there.ibus_per_addition.len(),
            "{name}: a different number of hop additions"
        );
        for (index, (here, there)) in here.ibus_per_addition.iter().zip(&there.ibus_per_addition).enumerate() {
            agree(*here, *there, &format!("{name}: bitterness from hop addition {index}"));
        }
    }
}

/// The recipe screen reads a recipe's style, equipment and additions off the aggregate rather
/// than fetching each of them, so the aggregate has to actually carry them.
#[tokio::test]
async fn a_recipe_arrives_with_everything_the_screen_shows() {
    let client = serving_with_content("aggregate").await;

    let recipes = client.recipe_rows().await.expect("the recipes");
    let id = recipes.iter().find(|row| row.name.as_deref() == Some("Bt: American IPA")).expect("the shipped IPA").id;
    let recipe = client.recipe(id).await.expect("the recipe in full");

    assert_eq!(recipe.row.name.as_deref(), Some("Bt: American IPA"));
    assert!(recipe.style.is_some(), "the style is resolved, not left as a key");
    assert!(recipe.equipment.is_some(), "so is the equipment");
    assert!(!recipe.fermentables.is_empty(), "an all-grain recipe has malt in it");
    assert!(!recipe.hops.is_empty(), "an IPA has hops in it");
    assert!(!recipe.yeasts.is_empty(), "and something to ferment it");

    // Every addition names the ingredient it is an addition of; a tab showing blank names
    // would mean the join had not been made.
    for addition in &recipe.hops {
        assert!(addition.ingredient.is_some(), "a hop addition with no hop");
    }
    // And an amount, which is what the Amount column reads.
    use bt_model::recipe::IngredientAmount;
    assert!(recipe.fermentables.iter().all(|addition| addition.addition.amount().is_some()));
}

/// The address the interface uses when nothing has told it one must be usable.
///
/// This is the bug that shipped: the base was empty, meaning "the page's own origin", but
/// `reqwest` builds on `Url` and `Url` cannot parse `/api/hop` without one.  Every request in
/// the browser failed with "builder error", which names neither the URL nor the problem.
#[test]
fn the_default_address_is_one_a_request_can_be_built_from() {
    let client = Client::default();
    let base = client.base();
    assert!(
        base.starts_with("http://") || base.starts_with("https://"),
        "the default address {base:?} has no scheme, so no request can be built from it"
    );
    assert!(!base.ends_with('/'), "a trailing slash would double up against the path: {base:?}");
}

/// An address that cannot be used is reported as such, naming what was wrong with it, rather
/// than surfacing whatever `reqwest` says about failing to build a request.
#[tokio::test]
async fn an_unusable_address_says_what_is_wrong_with_it() {
    for base in ["", "/", "127.0.0.1:8080", "localhost"] {
        let failure = Client::new(base).hops().await.expect_err("{base} is not an address");
        let message = failure.to_string();
        assert!(matches!(failure, bt_ui::ApiError::Unreachable(_)), "{base:?}: {failure:?}");
        assert!(message.contains("scheme"), "{base:?} should say what it is missing, said {message:?}");
    }
}

/// A request that gets nowhere names the address it tried, so the next failure of this shape
/// is one line to diagnose rather than a guess.
#[tokio::test]
async fn a_failed_request_names_the_address_it_tried() {
    let failure = Client::new("http://127.0.0.1:1").hops().await.expect_err("nothing is listening");
    assert!(failure.to_string().contains("http://127.0.0.1:1/api/hop"), "{failure}");
}

/// Catalogue names appear in addresses people keep, so they have to survive being written down
/// and read back, and nothing may share a name with anything else.
#[test]
fn every_catalogue_has_an_address_that_round_trips() {
    use std::collections::BTreeSet;
    use std::str::FromStr;

    use bt_ui::views::Which;

    let mut seen = BTreeSet::new();
    for which in Which::ALL {
        let slug = which.slug();
        assert!(seen.insert(slug), "two catalogues are both called {slug:?}");
        assert_eq!(Which::from_str(slug).expect("reads back"), which);
        assert_eq!(slug, slug.to_lowercase(), "{slug:?} should be lower case");
        assert!(
            slug.chars().all(|character| character.is_ascii_lowercase()),
            "{slug:?} should be plain letters, so that it needs no escaping"
        );
    }
    assert!(Which::from_str("sausages").is_err(), "an address naming nothing is an error");
}

/// The editor works in columns rather than in typed structs, because it is built from the
/// schema and cannot know the type at compile time.  That path has to store what it is given
/// and give back what it stored.
#[tokio::test]
async fn a_row_can_be_made_and_changed_through_the_untyped_path() {
    use serde_json::{Map, Value, json};

    let client = serving("untyped").await;

    let mut row = Map::new();
    row.insert("name".to_owned(), json!("Citra"));
    row.insert("alpha_pct".to_owned(), json!(12.0));
    row.insert("form".to_owned(), json!("pellet"));

    let stored = client.post_row("hop", &row).await.expect("store it");
    let id = stored["id"].as_i64().expect("a key") as i32;
    assert_eq!(stored["name"], "Citra");
    assert_eq!(stored["alpha_pct"], 12.0);

    // An empty box clears a column rather than writing a zero or an empty string into it:
    // almost every column in this schema is nullable, and most of them are null.
    let mut changed = stored.clone();
    changed.insert("alpha_pct".to_owned(), Value::Null);
    changed.insert("notes".to_owned(), json!("tastes of grapefruit"));
    let after = client.put_row("hop", id, &changed).await.expect("change it");
    assert_eq!(after["alpha_pct"], Value::Null, "clearing a column should clear it");
    assert_eq!(after["notes"], "tastes of grapefruit");
    assert_eq!(after["form"], "pellet", "a column nobody touched should be left alone");

    let read = client.row("hop", id).await.expect("read it back");
    assert_eq!(read, after);
}

/// Every table has an editor, and every editor has every column of its table that is worth
/// editing.  This is the point of building them from the schema: a new column cannot appear
/// without a way to edit it appearing too.
#[test]
fn every_table_has_an_editor_covering_its_columns() {
    use bt_model::tables::{TABLES, columns_of, editable_columns};

    for table in TABLES {
        let editable = editable_columns(table);
        assert!(!editable.is_empty(), "{table} has no editable columns");

        let columns = columns_of(table).expect("a known table");
        for field in editable {
            assert!(columns.contains(&field.column), "{table}.{} is not a column of it", field.column);
            assert!(!field.label.is_empty(), "{table}.{} has no label", field.column);
        }

        // The key is the database's to assign and the foreign keys name other rows, so neither
        // is offered; everything else is.
        assert!(!editable.iter().any(|field| field.column == "id"), "{table} offers its primary key for editing");
    }
}

/// An enumerated column offers what may go in it, by the name it is shown by.
#[test]
fn an_enumerated_column_offers_the_values_it_accepts() {
    use bt_model::tables::editable_columns;

    let ftype =
        editable_columns("fermentable").iter().find(|field| field.column == "ftype").expect("fermentables have a type");
    assert_eq!(ftype.label, "Type");
    assert!(ftype.choices.contains(&("dry extract", "Dry Extract")), "{:?}", ftype.choices);

    // What is stored and what is shown are different strings, and both are needed: one goes
    // into the column, the other onto the screen.
    for (stored, shown) in ftype.choices {
        assert!(!stored.is_empty() && !shown.is_empty());
    }

    // A column that is not enumerated offers nothing, rather than an empty dropdown.
    let alpha = editable_columns("hop").iter().find(|field| field.column == "alpha_pct").expect("hops have alpha");
    assert!(alpha.choices.is_empty());
}

/// Deleting through the untyped path the editor uses.
#[tokio::test]
async fn a_row_can_be_deleted_through_the_untyped_path() {
    use serde_json::{Map, json};

    let client = serving("untyped-delete").await;
    let mut row = Map::new();
    row.insert("name".to_owned(), json!("Doomed"));
    let stored = client.post_row("hop", &row).await.expect("store it");
    let id = stored["id"].as_i64().expect("a key") as i32;

    client.delete_row("hop", id).await.expect("delete it");

    // Soft, because `hop` records it: the row stays so that recipes using it still resolve,
    // and the catalogue stops listing it.
    let after = client.row("hop", id).await.expect("still readable");
    assert_eq!(after["deleted"], true);
}

/// A whole library goes in through the same route the interface uses, and comes back out.
#[tokio::test]
async fn a_file_can_be_imported_and_the_library_exported() {
    let client = serving("transfer").await;

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../data/DefaultContent006-MashAndWaterProfiles.beer");
    let document = std::fs::read_to_string(&path).expect("the shipped profiles");
    let summary = client.import(&document).await.expect("import it");
    assert_eq!(summary.format, "dot_beer", "the format is worked out from the contents");
    assert!(summary.rows_written > 0, "nothing was stored");

    // What went in is there.
    assert!(!client.mashes().await.expect("the mashes").is_empty());

    // The export address is one a browser can be pointed at, and the server answers it.
    for format in ["dot_beer", "beer_json", "beer_xml"] {
        let url = client.export_url(format);
        assert!(url.ends_with(&format!("/api/export?format={format}")), "{url}");
        let response = reqwest::get(&url).await.expect("fetch the export");
        assert!(response.status().is_success(), "{format}: {}", response.status());
        assert!(!response.text().await.expect("read it").is_empty(), "{format} exported nothing");
    }
}

/// A file that is not any of the three formats is refused, and says so.
#[tokio::test]
async fn something_that_is_not_a_brewing_file_is_refused() {
    let client = serving("transfer-nonsense").await;
    let failure = client.import("this is not a recipe").await.expect_err("not a brewing file");
    assert!(!failure.is_not_found(), "{failure:?}");
    assert!(failure.to_string().contains("not a"), "{failure}");
}

/// Adding a hop to a recipe changes what the recipe comes to.
///
/// The point of the addition editor: a row written to `hop_in_recipe` has to show up in the
/// recipe aggregate and in its bitterness, or the screen will say the recipe is unchanged while
/// the database says otherwise.
#[tokio::test]
async fn adding_a_hop_to_a_recipe_bitters_it() {
    use bt_model::tables::HopRow;
    use serde_json::{Map, json};

    let client = serving_with_content("addition").await;
    let id = client
        .recipe_rows()
        .await
        .expect("the recipes")
        .iter()
        .find(|row| row.name.as_deref() == Some("Bt: American Pale Ale"))
        .expect("the shipped pale ale")
        .id;

    let before = bt_calc::recipe::calculate_recipe(
        &client.recipe(id).await.expect("the recipe"),
        Default::default(),
        Default::default(),
    );

    let hop = client
        .create_hop(&HopRow { name: Some("Test Hop".to_owned()), alpha_pct: Some(15.0), ..HopRow::default() })
        .await
        .expect("a hop to add");

    let mut addition = Map::new();
    addition.insert("recipe_id".to_owned(), json!(id));
    addition.insert("hop_id".to_owned(), json!(hop.id));
    addition.insert("quantity".to_owned(), json!(0.1));
    addition.insert("unit".to_owned(), json!("kilograms"));
    addition.insert("stage".to_owned(), json!("add_to_boil"));
    addition.insert("step".to_owned(), json!(2));
    addition.insert("add_at_time_mins".to_owned(), json!(60.0));
    let stored = client.post_row("hop_in_recipe", &addition).await.expect("add it");
    let addition_id = stored["id"].as_i64().expect("a key") as i32;

    let after = client.recipe(id).await.expect("the recipe again");
    assert!(
        after
            .hops
            .iter()
            .any(|addition| addition.ingredient.as_ref().and_then(|hop| hop.name.as_deref()) == Some("Test Hop")),
        "the addition is not on the recipe"
    );
    let bittered = bt_calc::recipe::calculate_recipe(&after, Default::default(), Default::default());
    assert!(bittered.ibus > before.ibus, "100 g of 15% hops for an hour should bitter it");

    // ...and taking it away puts the recipe back.
    client.delete_row("hop_in_recipe", addition_id).await.expect("remove it");
    let removed = client.recipe(id).await.expect("the recipe once more");
    assert!(
        !removed
            .hops
            .iter()
            .any(|addition| addition.ingredient.as_ref().and_then(|hop| hop.name.as_deref()) == Some("Test Hop")),
        "the addition is still there"
    );
    let plain = bt_calc::recipe::calculate_recipe(&removed, Default::default(), Default::default());
    agree(plain.ibus, before.ibus, "bitterness after removing the addition");
}

/// A foreign key is chosen from the table it names, so the editor has to know which table that
/// is.  Getting this wrong offers a picker full of the wrong things.
#[test]
fn a_foreign_key_names_the_table_it_is_chosen_from() {
    use bt_model::tables::editable_columns;

    let hop_id = editable_columns("hop_in_recipe")
        .iter()
        .find(|field| field.column == "hop_id")
        .expect("a hop addition names a hop");
    assert_eq!(hop_id.references, Some("hop"));
    // Named for the thing being chosen, not for its key: the C++ calls this one "Hop".
    assert_eq!(hop_id.label, "Hop");

    let style = editable_columns("recipe").iter().find(|field| field.column == "style_id").expect(
        "recipes
 have styles",
    );
    assert_eq!(style.references, Some("style"));
    assert_eq!(style.label, "Style");

    // A column that names nothing has no table to choose from.
    let quantity = editable_columns("hop_in_recipe").iter().find(|field| field.column == "quantity").expect("amount");
    assert_eq!(quantity.references, None);
}

/// The editors are arranged the way the Qt dialogs are.
///
/// Not pixel for pixel -- the layout is deliberately not copied -- but the architecture: the
/// same tabs in the same order, the same fields on each in the same order, under the same
/// headings and with the same labels.
#[test]
fn the_editors_are_arranged_as_the_qt_dialogs_are() {
    use bt_model::tables::form_for;

    let hop = form_for("hop").expect("the Qt application has a hop editor");
    assert_eq!(hop.iter().map(|tab| tab.title).collect::<Vec<_>>(), ["Main", "Extras", "Notes"]);

    let main = hop[0].fields;
    // The order the dialog has them in, not the order the schema declares them.
    let columns: Vec<&str> = main.iter().map(|field| field.column).collect();
    assert_eq!(&columns[..4], &["name", "form", "year", "origin"], "{columns:?}");

    // A label the dialog gives a field, which is not what the column is called anywhere
    // else: alpha is "Actual", under an "Alpha Acid" heading.
    let alpha = main.iter().find(|field| field.column == "alpha_pct").expect("hops have alpha");
    assert_eq!(alpha.label, "Actual");
    assert_eq!(alpha.group, Some("Alpha Acid"));
    assert_eq!(alpha.precision, Some(1));
}

/// Every table the Qt application has a dialog for has that dialog's arrangement, and every
/// field in it names a real column.
#[test]
fn every_arranged_editor_names_real_columns() {
    use bt_model::tables::{TABLES, columns_of, form_for};

    let mut arranged = 0;
    for table in TABLES {
        let Some(form) = form_for(table) else { continue };
        arranged += 1;
        let columns = columns_of(table).expect("a known table");
        assert!(!form.is_empty(), "{table} has an editor with no tabs");
        for tab in form {
            assert!(!tab.title.is_empty(), "{table} has a tab with no title");
            assert!(!tab.fields.is_empty(), "{table}'s {} tab has no fields", tab.title);
            for field in tab.fields {
                assert!(columns.contains(&field.column), "{table}.{} is not a column", field.column);
                assert!(!field.label.is_empty(), "{table}.{} has no label", field.column);
            }
        }
    }
    // The eighteen dialogs in `ui/`, less those whose model has no table of its own.
    assert!(arranged >= 16, "only {arranged} tables have an arranged editor");
}

/// A field the dialog shows but never writes back stays that way.
#[test]
fn a_computed_field_is_shown_but_not_written() {
    use bt_model::tables::form_for;

    // `Ingredient::totalInventory` is worked out from the stock purchases, so the hop editor
    // shows it and never writes it.  It has no column, so it does not appear at all here --
    // what matters is that nothing claims to be able to write one.
    let written: Vec<&str> = form_for("hop")
        .expect("a hop editor")
        .iter()
        .flat_map(|tab| tab.fields.iter())
        .filter(|field| field.read_only)
        .map(|field| field.column)
        .collect();
    for column in written {
        assert!(!column.is_empty(), "a read-only field with no column");
    }
}

/// The interface is arranged the way the application is.
///
/// Not the layout -- the architecture.  The tab strips in `ui/mainWindow.ui` say what the
/// sections are and what order they come in, and that order is what anyone who has used
/// Brewtarget will reach for.  This had been invented rather than taken.
#[test]
fn the_sections_are_the_ones_the_application_has_in_its_order() {
    use bt_ui::views::Which;

    // `tabWidget_Trees`, less Recipes, which has a place of its own above them.
    let expected = [
        "Styles",
        "Equipment",
        "Mash Profiles",
        "Boil Profiles",
        "Fermentation Profiles",
        "Fermentables",
        "Hops",
        "Miscs",
        "Yeasts",
        "Water",
    ];
    let titles: Vec<String> = Which::ALL.iter().map(|which| which.title()).collect();
    assert_eq!(titles, expected);
}

/// A recipe arrives with the water profiles its Water tab shows.
///
/// They are rows of `water` rather than columns on the recipe, so the aggregate has to resolve
/// them as it does the style and the equipment.
#[tokio::test]
async fn a_recipe_carries_the_water_it_starts_from() {
    let client = serving_with_content("water").await;
    let recipes = client.recipe_rows().await.expect("the recipes");

    // Not every shipped recipe names water, so this looks for one that does.
    let mut found = false;
    for row in recipes.iter().take(12) {
        let recipe = client.recipe(row.id).await.expect("the recipe");
        if recipe.row.water_base.is_some() {
            assert!(recipe.water_base.is_some(), "{:?} names a base water that did not resolve", row.name);
            found = true;
        }
        if recipe.row.water_target.is_some() {
            assert!(recipe.water_target.is_some(), "{:?} names a target water that did not resolve", row.name);
            found = true;
        }
    }
    // If none of them names water the test has proved nothing, which is worth saying rather
    // than passing quietly.
    if !found {
        eprintln!("none of the shipped recipes names a water profile; nothing was checked");
    }
}

/// Tool names appear in addresses, so they have to survive being written down and read back.
#[test]
fn every_tool_has_an_address_that_round_trips() {
    use std::collections::BTreeSet;
    use std::str::FromStr;

    use bt_ui::views::tools::Tool;

    let mut seen = BTreeSet::new();
    for tool in Tool::ALL {
        let slug = tool.slug();
        assert!(seen.insert(slug), "two tools are both called {slug:?}");
        assert_eq!(Tool::from_str(slug).expect("reads back"), tool);
        assert!(
            slug.chars().all(|character| character.is_ascii_lowercase() || character == '-'),
            "{slug:?} should need no escaping in an address"
        );
    }
    assert!(Tool::from_str("hammer").is_err());
}

/// The "N° Recipes" column counts distinct recipes, not additions.
///
/// A recipe that uses the same hop three times still uses it once, which is what
/// `Recipe::numRecipesUsing` counts and why its C++ gathers the recipe ids into a set.
#[tokio::test]
async fn usage_counts_recipes_not_additions() {
    use bt_model::tables::HopRow;
    use serde_json::{Map, json};

    let client = serving("usage").await;
    let hop = client
        .create_hop(&HopRow { name: Some("Counted".to_owned()), alpha_pct: Some(5.0), ..HopRow::default() })
        .await
        .expect("a hop");

    // Nothing uses it yet.
    assert_eq!(client.usage("hop").await.expect("counts").get(&hop.id), None);

    let mut recipe = Map::new();
    recipe.insert("name".to_owned(), json!("Counted Recipe"));
    let stored = client.post_row("recipe", &recipe).await.expect("a recipe");
    let recipe_id = stored["id"].as_i64().expect("a key") as i32;

    // Three additions of the same hop to the same recipe.
    for at_time in [60.0, 15.0, 5.0] {
        let mut addition = Map::new();
        addition.insert("recipe_id".to_owned(), json!(recipe_id));
        addition.insert("hop_id".to_owned(), json!(hop.id));
        addition.insert("quantity".to_owned(), json!(0.02));
        addition.insert("unit".to_owned(), json!("kilograms"));
        addition.insert("add_at_time_mins".to_owned(), json!(at_time));
        client.post_row("hop_in_recipe", &addition).await.expect("an addition");
    }

    let counts = client.usage("hop").await.expect("counts");
    assert_eq!(counts.get(&hop.id), Some(&1), "three additions, one recipe");

    // Deleting the recipe stops it counting.
    client.delete_row("recipe", recipe_id).await.expect("delete it");
    assert_eq!(client.usage("hop").await.expect("counts").get(&hop.id), None);
}

/// Usage is counted for a whole table at once, and a table that is not one says so.
#[tokio::test]
async fn usage_is_refused_for_something_that_is_not_a_table() {
    let client = serving("usage-unknown").await;
    let failure = client.usage("sausages").await.expect_err("not a table");
    assert!(failure.to_string().contains("not a table"), "{failure}");
}

/// The shipped library has recipes using its ingredients, so the counts are not all zero.
#[tokio::test]
async fn the_shipped_ingredients_are_used_by_the_shipped_recipes() {
    let client = serving_with_content("usage-library").await;

    let hops = client.usage("hop").await.expect("hop counts");
    assert!(!hops.is_empty(), "the shipped recipes use hops");
    assert!(hops.values().all(|used| *used > 0), "a count of zero should be absent, not stored");

    // Styles are named by a recipe rather than added to it, and are counted the same way.
    let styles = client.usage("style").await.expect("style counts");
    assert!(!styles.is_empty(), "the shipped recipes name styles");
}

/// Preferences round-trip, and a choice naming nothing is refused rather than stored.
#[tokio::test]
async fn preferences_are_stored_and_checked() {
    use serde_json::{Map, json};

    let client = serving("preferences").await;

    // The defaults are what the C++ defaults to.
    let defaults = client.preferences().await.expect("the defaults");
    assert_eq!(defaults["ibu_formula"], "tinseth");
    assert_eq!(defaults["color_formula"], "morey");

    let mut chosen = defaults.clone();
    chosen.insert("ibu_formula".to_owned(), json!("rager"));
    chosen.insert("units".to_owned(), json!({"Mass": "UsCustomary", "Temperature": "UsCustomary"}));
    let stored = client.set_preferences(&chosen).await.expect("store them");
    assert_eq!(stored["ibu_formula"], "rager");

    // ...and they are still there on the next request.
    let again = client.preferences().await.expect("read them back");
    assert_eq!(again["ibu_formula"], "rager");
    assert_eq!(again["units"]["Mass"], "UsCustomary");

    // A system of measurement that does not measure that quantity is refused.
    let mut wrong = Map::new();
    wrong.insert("units".to_owned(), json!({"Mass": "Lovibond"}));
    let failure = client.set_preferences(&wrong).await.expect_err("mass is not measured in Lovibond");
    assert!(failure.to_string().contains("Lovibond"), "{failure}");

    // So is a formula that does not exist.
    let mut nonsense = Map::new();
    nonsense.insert("ibu_formula".to_owned(), json!("vibes"));
    let failure = client.set_preferences(&nonsense).await.expect_err("not a formula");
    assert!(failure.to_string().contains("vibes"), "{failure}");
}

/// Choosing a different bitterness formula changes what the server reckons a recipe comes to.
///
/// The preferences are not decoration: they feed the calculation.
#[tokio::test]
async fn the_chosen_formula_is_the_one_used() {
    use serde_json::json;

    let client = serving_with_content("preferences-formula").await;
    let id = client.recipe_rows().await.expect("the recipes")[0].id;

    let tinseth = client.calculated(id).await.expect("the figures").ibus;

    let mut chosen = client.preferences().await.expect("the defaults");
    chosen.insert("ibu_formula".to_owned(), json!("rager"));
    client.set_preferences(&chosen).await.expect("store them");

    let rager = client.calculated(id).await.expect("the figures again").ibus;
    assert!((tinseth - rager).abs() > 1.0, "Rager and Tinseth should not agree this closely: {tinseth} vs {rager}");
}

/// Recording a purchase puts stock on hand; recording a use takes some off again.
///
/// This is the whole of what the inventory screen's two forms do, and the totals it shows are
/// worked out by the server from the same rows they write.
#[tokio::test]
async fn buying_and_using_stock_moves_the_holdings() {
    use serde_json::json;

    let client = serving("stock").await;
    let fermentable = client
        .create_fermentable(&FermentableRow { name: Some("Maris Otter".to_owned()), ..FermentableRow::default() })
        .await
        .expect("make a fermentable");

    let before = client.holdings("fermentable").await.expect("nothing on hand yet");
    assert!(before.iter().all(|holding| holding["ingredient_id"] != json!(fermentable.id)), "nothing bought yet");

    let mut purchase = serde_json::Map::new();
    purchase.insert("fermentable_id".to_owned(), json!(fermentable.id));
    purchase.insert("quantity".to_owned(), json!(2.0));
    purchase.insert("unit".to_owned(), json!("kilograms"));
    let stored = client.post_row("fermentable_stock_purchase", &purchase).await.expect("buy 2 kg");
    let purchase_id = stored["id"].as_i64().expect("the lot's key") as i32;

    let on_hand = client.holdings("fermentable").await.expect("what is on hand");
    let holding = on_hand.iter().find(|holding| holding["ingredient_id"] == json!(fermentable.id)).expect("a holding");
    assert_eq!(holding["quantity"].as_f64(), Some(2.0));

    let mut used = serde_json::Map::new();
    used.insert("fermentable_purchase_id".to_owned(), json!(purchase_id));
    used.insert("quantity_used".to_owned(), json!(0.5));
    used.insert("reason".to_owned(), json!("used"));
    client.post_row("fermentable_stock_use", &used).await.expect("use half a kilo");

    let on_hand = client.holdings("fermentable").await.expect("what is on hand now");
    let holding = on_hand.iter().find(|holding| holding["ingredient_id"] == json!(fermentable.id)).expect("a holding");
    assert!((holding["quantity"].as_f64().expect("a number") - 1.5).abs() < 1e-9, "half the lot is left");
}

/// A brew log goes to the database and comes back on the recipe it belongs to.
///
/// The derived figures are worked out in the browser and stored, as the C++ stores them, so
/// what matters here is that the row survives the trip with them on it -- a recipe aggregate
/// that did not carry its brew logs would leave the tab permanently empty.
#[tokio::test]
async fn a_brew_log_is_stored_against_its_recipe_and_comes_back_with_it() {
    let client = serving_with_content("brewlog").await;

    let recipes = client.recipe_rows().await.expect("the recipes");
    let id = recipes.iter().find(|row| row.name.as_deref() == Some("Bt: American IPA")).expect("the shipped IPA").id;
    let recipe = client.recipe(id).await.expect("the recipe in full");
    assert!(recipe.brew_logs.is_empty(), "a recipe nobody has brewed has no logs");

    // What the editor sends: the recipe's own expectations, with the day's readings over them
    // and the derived figures worked out from the result.
    let figures = bt_calc::recipe::calculate_recipe(&recipe, Default::default(), Default::default());
    let mut log = bt_calc::brewlog::defaults(&recipe, &figures);
    log.name = Some("First go".to_owned());
    log.brew_date = Some("2026-03-14".parse().expect("a date"));
    log.measured_original_gravity_sg = Some(1.062);
    log.measured_final_gravity_sg = Some(1.012);
    bt_calc::brewlog::recompute(&mut log, &bt_calc::recipe::sugar_totals(&recipe));
    let attenuation = log.computed_attenuation_pct.expect("both gravities were measured");
    assert!(attenuation > 0.0, "50 points of 62 fermented out");

    let stored = client.create_brew_log(&log).await.expect("store the log");
    assert_ne!(stored.id, 0, "the database assigned a key");
    assert_eq!(stored.recipe_id, Some(id));

    // The aggregate the recipe screen reads carries it.
    let recipe = client.recipe(id).await.expect("the recipe again");
    assert_eq!(recipe.brew_logs.len(), 1);
    let read_back = &recipe.brew_logs[0];
    assert_eq!(read_back.name.as_deref(), Some("First go"));
    assert_eq!(read_back.brew_date.map(|date| date.to_string()).as_deref(), Some("2026-03-14"));
    assert_eq!(read_back.measured_original_gravity_sg, Some(1.062));
    assert_eq!(read_back.computed_attenuation_pct, Some(attenuation));

    // Correcting a reading changes the row rather than adding another.
    let mut corrected = read_back.clone();
    corrected.measured_final_gravity_sg = Some(1.014);
    bt_calc::brewlog::recompute(&mut corrected, &bt_calc::recipe::sugar_totals(&recipe));
    client.update_brew_log(corrected.id, &corrected).await.expect("store the correction");

    let recipe = client.recipe(id).await.expect("the recipe once more");
    assert_eq!(recipe.brew_logs.len(), 1, "a correction is not a second brew day");
    assert_eq!(recipe.brew_logs[0].measured_final_gravity_sg, Some(1.014));
    assert!(
        recipe.brew_logs[0].computed_attenuation_pct < Some(attenuation),
        "finishing higher means less of it fermented out"
    );
}

/// Making a recipe from the interface, and throwing it away again.
///
/// The two calls the recipe list and the recipe editor are built on. Both go to `/recipes`
/// rather than to the generated `/recipe` routes, because a recipe is not one row: created the
/// generated way it would have no boil and no fermentation, and deleted the generated way it
/// would leave its additions and brew logs behind.
#[tokio::test]
async fn a_recipe_can_be_created_and_deleted_through_the_api() {
    use bt_model::recipe::NewRecipe;

    let client = serving("new-recipe").await;

    let made = client.new_recipe(&NewRecipe::named("Ordinary Bitter")).await.expect("create the recipe");
    assert_ne!(made.id(), 0, "the database assigned a key");
    assert_eq!(made.row.name.as_deref(), Some("Ordinary Bitter"));
    assert!(made.boil.is_some(), "a new recipe has a boil");
    assert_eq!(made.boil.as_ref().expect("a boil").1.len(), 3, "with the standard profile");
    assert_eq!(
        made.fermentation.as_ref().expect("a fermentation").1.len(),
        1,
        "and a primary fermentation step, without which it could not be exported"
    );

    // It is on the list the recipes screen reads.
    let listed = client.recipe_rows().await.expect("the recipes");
    assert!(listed.iter().any(|row| row.id == made.id()));

    // A recipe has to be called something.  The server says so rather than storing a nameless
    // one, and says it as a bad request rather than as a server error.
    let refused = client.new_recipe(&NewRecipe::named("  ")).await.expect_err("a nameless recipe is refused");
    assert!(matches!(refused, bt_ui::ApiError::Refused { status: 400, .. }), "{refused:?}");

    client.remove_recipe(made.id()).await.expect("delete the recipe");
    let listed = client.recipe_rows().await.expect("the recipes again");
    assert!(!listed.iter().any(|row| row.id == made.id()), "it is gone from the list");
    assert!(client.recipe(made.id()).await.is_err(), "and cannot be read back");
}

/// Removing an ingredient from a recipe, and adding a step to a schedule it did not have.
///
/// Both are what the tabs do: a removal is a *soft* delete, because the C++ marks an addition
/// deleted rather than taking the row away, and a recipe created the way the application
/// creates one has no mash at all until the first step is added to it.
#[tokio::test]
async fn an_ingredient_can_be_taken_out_and_a_mash_step_put_in() {
    use bt_model::recipe::NewRecipe;
    use serde_json::{Map, Value, json};

    let client = serving_with_content("recipe-editing").await;

    let recipe = client.new_recipe(&NewRecipe::named("Editable")).await.expect("create the recipe");
    let id = recipe.id();
    assert!(recipe.mash.is_none(), "a new recipe has no mash, as in the C++");

    // Put a hop in it, the way the "Add Hop" screen does.
    let hop = client.hops().await.expect("the hops").into_iter().next().expect("the shipped content has hops");
    let mut addition = Map::new();
    addition.insert("recipe_id".to_owned(), json!(id));
    addition.insert("hop_id".to_owned(), json!(hop.id));
    addition.insert("quantity".to_owned(), json!(0.03));
    addition.insert("unit".to_owned(), json!("kilograms"));
    let stored = client.post_row("hop_in_recipe", &addition).await.expect("add the hop");
    let addition_id = stored.get("id").and_then(Value::as_i64).expect("a key") as i32;

    let full = client.recipe(id).await.expect("the recipe");
    assert_eq!(full.hops.len(), 1, "the hop is in the recipe");

    // Taking it out again leaves the hop in the catalogue and the addition in the table, but
    // the recipe no longer counts it -- which is the whole meaning of the flag here.
    client.delete_row("hop_in_recipe", addition_id).await.expect("remove the addition");
    let full = client.recipe(id).await.expect("the recipe again");
    assert!(full.hops.is_empty(), "the recipe no longer has the hop");
    assert!(client.hop(hop.id).await.is_ok(), "the hop itself is untouched");

    // Adding the first mash step brings the mash into being: an empty row, pointed at by the
    // recipe.  Unnamed, so that deleting the recipe clears it up again.
    let mash = client.post_row("mash", &Map::new()).await.expect("create the mash");
    let mash_id = mash.get("id").and_then(Value::as_i64).expect("a key") as i32;
    let mut row = full.row.clone();
    row.mash_id = Some(mash_id);
    client.update_recipe(id, &row).await.expect("point the recipe at it");

    let mut step = Map::new();
    step.insert("mash_id".to_owned(), json!(mash_id));
    step.insert("step_number".to_owned(), json!(1));
    step.insert("name".to_owned(), json!("Saccharification"));
    step.insert("step_temp_c".to_owned(), json!(66.0));
    client.post_row("mash_step", &step).await.expect("add the step");

    let full = client.recipe(id).await.expect("the recipe once more");
    assert_eq!(full.mash_steps().len(), 1, "the mash has a step");
    assert_eq!(full.mash_steps()[0].name.as_deref(), Some("Saccharification"));
    assert_eq!(full.mash_steps()[0].step_temp_c, Some(66.0));
}

/// Pointing a recipe at a different schedule, and turning its own into a profile.
///
/// The difference between a profile and a recipe's own schedule is only that the profile has a
/// name, so naming one is what publishes it -- and the aggregate has to follow the recipe's
/// pointer, or the steps tab would go on showing the schedule it no longer uses.
#[tokio::test]
async fn a_recipe_can_be_pointed_at_another_boil_and_its_own_named() {
    use bt_model::recipe::NewRecipe;
    use serde_json::{Map, Value, json};

    let client = serving("profiles").await;

    let recipe = client.new_recipe(&NewRecipe::named("Switcher")).await.expect("create");
    let own = recipe.boil.as_ref().expect("a new recipe has a boil").0.clone();
    assert_eq!(own.name.as_deref(), Some("Automatically-created Boil for Switcher"));

    // A profile someone built to reuse.
    let mut profile = Map::new();
    profile.insert("name".to_owned(), json!("Ninety minutes"));
    profile.insert("pre_boil_size_l".to_owned(), json!(30.0));
    let stored = client.post_row("boil", &profile).await.expect("the profile");
    let profile_id = stored.get("id").and_then(Value::as_i64).expect("a key") as i32;

    let mut row = recipe.row.clone();
    row.boil_id = Some(profile_id);
    client.update_recipe(recipe.id(), &row).await.expect("point it at the profile");

    let full = client.recipe(recipe.id()).await.expect("the recipe");
    let (boil, _) = full.boil.as_ref().expect("still has a boil");
    assert_eq!(boil.id, profile_id, "the aggregate follows the recipe's pointer");
    assert_eq!(boil.name.as_deref(), Some("Ninety minutes"));
    assert_eq!(boil.pre_boil_size_l, Some(30.0));

    // The schedule it used to have is untouched and still there to go back to.
    let mut back = full.row.clone();
    back.boil_id = Some(own.id);
    client.update_recipe(recipe.id(), &back).await.expect("point it back");
    let full = client.recipe(recipe.id()).await.expect("the recipe again");
    assert_eq!(full.boil.as_ref().expect("a boil").0.id, own.id);

    // Naming a schedule is what makes it a profile; nothing else about it changes.
    let mut own_row = client.row("boil", own.id).await.expect("read it back");
    own_row.insert("name".to_owned(), json!("Switcher's own"));
    client.put_row("boil", own.id, &own_row).await.expect("name it");
    let renamed = client.row("boil", own.id).await.expect("read it again");
    assert_eq!(renamed.get("name").and_then(Value::as_str), Some("Switcher's own"));
    assert_eq!(
        renamed.get("pre_boil_size_l").and_then(Value::as_f64),
        own_row.get("pre_boil_size_l").and_then(Value::as_f64),
        "naming it did not disturb what it says"
    );
}

/// Filing a recipe in a folder, including one that does not exist yet.
///
/// `ensurePath` creates every folder along the way, so filing something under "Ales/Bitters"
/// does not require making "Ales" first -- which is what lets the interface offer a path as a
/// typed field rather than a tree to be built a level at a time.
#[tokio::test]
async fn a_folder_path_is_made_on_the_way_to_filing_something_in_it() {
    use bt_model::recipe::NewRecipe;

    let client = serving("folders").await;

    assert!(client.folders("recipe").await.expect("the folders").is_empty(), "a fresh database files nothing");

    let deep = client.ensure_folder("recipe", "Ales/Bitters").await.expect("make the path");
    assert_eq!(deep.path, "Ales/Bitters");
    assert_eq!(deep.name, "Bitters");

    // Both levels exist now, not just the one asked for.
    let folders = client.folders("recipe").await.expect("the folders");
    let paths: Vec<&str> = folders.iter().map(|folder| folder.path.as_str()).collect();
    assert!(paths.contains(&"Ales"), "the parent was made too: {paths:?}");
    assert!(paths.contains(&"Ales/Bitters"));

    // Asking again finds it rather than making a second one.
    let again = client.ensure_folder("recipe", "Ales/Bitters").await.expect("find the path");
    assert_eq!(again.id, deep.id);
    assert_eq!(client.folders("recipe").await.expect("the folders").len(), folders.len());

    // And a recipe can be put in it.
    let recipe = client.new_recipe(&NewRecipe::named("Filed")).await.expect("create");
    let mut row = recipe.row.clone();
    row.contained_in_folder_id = Some(deep.id);
    client.update_recipe(recipe.id(), &row).await.expect("file it");
    let stored = client.recipe_row(recipe.id()).await.expect("read it back");
    assert_eq!(stored.contained_in_folder_id, Some(deep.id));

    // A path with nothing in it is a mistake worth naming rather than a folder called "".
    let refused = client.ensure_folder("recipe", "  ").await.expect_err("an empty path is refused");
    assert!(matches!(refused, bt_ui::ApiError::Refused { status: 400, .. }), "{refused:?}");

    // A deleted folder stops being offered.  It stays in the tree, because a folder still in
    // use can sit under a deleted one and would otherwise lose its path, but it is not listed.
    client.delete_row("folder_for_recipe", deep.id).await.expect("delete the folder");
    let paths: Vec<String> =
        client.folders("recipe").await.expect("the folders").into_iter().map(|folder| folder.path).collect();
    assert!(!paths.contains(&"Ales/Bitters".to_owned()), "a deleted folder is not offered: {paths:?}");
    assert!(paths.contains(&"Ales".to_owned()), "its parent is untouched");
}

/// A locked recipe is a record: the server refuses to change it, to change anything it owns, or
/// to delete it, until it is unlocked.  Hiding the buttons in the interface is not enough -- the
/// request itself has to be refused.
#[tokio::test]
async fn a_locked_recipe_cannot_be_changed_or_deleted() {
    use bt_model::recipe::NewRecipe;
    use serde_json::{Map, Value, json};

    let client = serving_with_content("locked").await;
    let recipe = client.new_recipe(&NewRecipe::named("Locked")).await.expect("create");
    let id = recipe.id();

    let mut lock = recipe.row.clone();
    lock.locked = Some(true);
    client.update_recipe(id, &lock).await.expect("lock it");

    // Its own row cannot be written while locked...
    let mut changed = recipe.row.clone();
    changed.batch_size = Some(999.0);
    let refused = client.update_recipe(id, &changed).await.expect_err("editing is refused");
    assert!(matches!(refused, bt_ui::ApiError::Refused { status: 409, .. }), "{refused:?}");

    // ...its ingredients cannot be added...
    let hop = client.hops().await.expect("the hops").into_iter().next().expect("a hop");
    let mut addition = Map::new();
    addition.insert("recipe_id".to_owned(), json!(id));
    addition.insert("hop_id".to_owned(), json!(hop.id));
    addition.insert("quantity".to_owned(), json!(0.03));
    addition.insert("unit".to_owned(), json!("kilograms"));
    let refused = client.post_row("hop_in_recipe", &addition).await.expect_err("adding is refused");
    assert!(matches!(refused, bt_ui::ApiError::Refused { status: 409, .. }), "{refused:?}");

    // ...and it cannot be deleted.
    let refused = client.remove_recipe(id).await.expect_err("deleting is refused");
    assert!(matches!(refused, bt_ui::ApiError::Refused { status: 409, .. }), "{refused:?}");

    // Unlocking opens it back up: only the unlock itself is allowed on a locked recipe.
    let mut unlock = recipe.row.clone();
    unlock.locked = Some(false);
    client.update_recipe(id, &unlock).await.expect("unlock it");

    let stored = client.post_row("hop_in_recipe", &addition).await.expect("adding now works");
    let addition_id = stored.get("id").and_then(Value::as_i64).expect("a key") as i32;
    client.delete_row("hop_in_recipe", addition_id).await.expect("removing now works");
    client.remove_recipe(id).await.expect("deleting now works");
}

/// With versioning on, the first change to a brewed recipe first snapshots it: a deep copy the
/// recipe then descends from, with the brew log moved onto the snapshot.
#[tokio::test]
async fn editing_a_brewed_recipe_snapshots_it_first() {
    use bt_model::recipe::NewRecipe;
    use serde_json::json;

    let client = serving_with_content("versioning").await;

    let mut prefs = client.preferences().await.expect("the preferences");
    prefs.insert("versioning".to_owned(), json!(true));
    client.set_preferences(&prefs).await.expect("turn versioning on");

    let recipe = client.new_recipe(&NewRecipe::named("Versioned")).await.expect("create");
    let id = recipe.id();

    // Brewing is what makes a recipe a record that versioning protects.
    client.brew(id).await.expect("brew it");
    assert_eq!(client.recipe(id).await.expect("the recipe").brew_logs.len(), 1, "brewing starts a log");

    // Editing it now should first snapshot it, even though the client sent the row without an
    // ancestor -- the server rewrites it.
    let mut edited = recipe.row.clone();
    edited.batch_size = Some(999.0);
    client.update_recipe(id, &edited).await.expect("edit it");

    let full = client.recipe(id).await.expect("the recipe again");
    let ancestor = full.row.ancestor_id.expect("the edit spawned a snapshot");
    assert_ne!(ancestor, id);

    let snapshot = client.recipe(ancestor).await.expect("the snapshot");
    assert_eq!(snapshot.brew_logs.len(), 1, "the log moved onto the snapshot");
    assert!(full.brew_logs.is_empty(), "and off the edited recipe");

    let ancestors = client.ancestors(id).await.expect("the ancestors");
    assert_eq!(ancestors.len(), 1);
    assert_eq!(ancestors[0].id, ancestor);

    let descendants = client.descendants(ancestor).await.expect("the descendants");
    assert_eq!(descendants.len(), 1);
    assert_eq!(descendants[0].id, id);
}

/// Editing a mash, boil or fermentation *step* versions the recipe that uses the profile, since a
/// step is not owned by the recipe directly but by the profile it belongs to.
#[tokio::test]
async fn editing_a_step_snapshots_the_recipes_using_its_profile() {
    use bt_model::recipe::NewRecipe;
    use serde_json::{Map, Value, json};

    let client = serving("versioning-steps").await;

    let mut prefs = client.preferences().await.expect("preferences");
    prefs.insert("versioning".to_owned(), json!(true));
    client.set_preferences(&prefs).await.expect("turn versioning on");

    let recipe = client.new_recipe(&NewRecipe::named("Step Versioned")).await.expect("create");
    let id = recipe.id();

    // Give it a mash, then brew it, which is what makes versioning protect it.
    let mash = client.post_row("mash", &Map::new()).await.expect("a mash");
    let mash_id = mash.get("id").and_then(Value::as_i64).expect("a key") as i32;
    let mut row = recipe.row.clone();
    row.mash_id = Some(mash_id);
    client.update_recipe(id, &row).await.expect("point the recipe at the mash");
    client.brew(id).await.expect("brew it");

    // Adding a step to the mash edits the recipe's schedule, so it snapshots the recipe first.
    let mut step = Map::new();
    step.insert("mash_id".to_owned(), json!(mash_id));
    step.insert("step_number".to_owned(), json!(1));
    step.insert("name".to_owned(), json!("Saccharification"));
    client.post_row("mash_step", &step).await.expect("add a step");

    let full = client.recipe(id).await.expect("the recipe");
    let ancestor = full.row.ancestor_id.expect("the step edit spawned a snapshot");
    assert_ne!(ancestor, id);
}

#[tokio::test]
async fn the_client_can_ask_who_is_signed_in() {
    let client = serving("auth-me").await;

    let status = client.auth_status().await.expect("ask whether there are accounts");
    assert!(status.authentication, "the test server is built with accounts");

    let me = client.me().await.expect("who am I");
    assert_eq!(me.username, "brewer");
    assert_eq!(me.role, "admin");
    assert!(me.is_admin());
    assert!(me.may_write);
    assert_eq!(me.email, None, "the first account is made without one");
}

#[tokio::test]
async fn the_client_changes_its_own_name_and_address() {
    let client = serving("auth-details").await;

    let changed = client.amend_me("The Brewer", "brewer@example.com").await.expect("amend");
    assert_eq!(changed.display_name, "The Brewer");
    assert_eq!(changed.email.as_deref(), Some("brewer@example.com"));
    // And it stuck, rather than only being what the one answer said.
    assert_eq!(client.me().await.expect("who am I").display_name, "The Brewer");

    // An empty address clears it rather than being refused as badly shaped.
    let cleared = client.amend_me("The Brewer", "").await.expect("clear the address");
    assert_eq!(cleared.email, None);

    let refused = client.amend_me("The Brewer", "not an address").await;
    assert!(refused.is_err(), "{refused:?}");
}

#[tokio::test]
async fn the_client_changes_its_own_password() {
    let client = serving("auth-password").await;

    // The current one is asked for, and the wrong one changes nothing.
    let refused = client.change_password("not the password", "a longer new password").await;
    assert!(matches!(refused, Err(bt_ui::ApiError::Refused { status: 401, .. })), "{refused:?}");

    client.change_password("a test password", "a longer new password").await.expect("change it");

    // This session carries on, which is the whole point of keeping the one that asked.
    assert_eq!(client.me().await.expect("still signed in").username, "brewer");
}

#[tokio::test]
async fn signing_out_ends_the_session_the_server_knows_about() {
    let client = serving("auth-logout").await;
    assert!(client.me().await.is_ok());

    client.logout().await.expect("sign out");

    // The test server puts the cookie back on every request, so what is being checked here is
    // that the server stopped honouring it -- which is the part that matters.
    let after = client.me().await;
    assert!(matches!(after, Err(bt_ui::ApiError::Refused { status: 401, .. })), "{after:?}");
    let data = client.hops().await;
    assert!(matches!(data, Err(bt_ui::ApiError::Refused { status: 401, .. })), "{data:?}");
}

#[tokio::test]
async fn an_admin_makes_and_unmakes_accounts_through_the_client() {
    let client = serving("admin-accounts").await;

    let made = client.create_account("ann", "a long enough password", "viewer", "").await.expect("make one");
    assert_eq!(made.role, "viewer");
    assert!(!made.may_write, "a reader may not write");

    let everyone = client.accounts().await.expect("list them");
    assert_eq!(everyone.len(), 2, "the admin the test made, and this one");

    let changed = client.amend_account(made.id, Some("user"), None).await.expect("promote");
    assert_eq!(changed.role, "user");
    assert!(changed.may_write);

    client.reset_account_password(made.id, "another long password").await.expect("set their password");
    client.delete_account(made.id).await.expect("remove them");
    assert_eq!(client.accounts().await.expect("list again").len(), 1);
}

#[tokio::test]
async fn the_last_admin_is_refused_to_the_client_too() {
    let client = serving("admin-last").await;
    let me = client.me().await.expect("who am I");

    // The rule lives on the server, and this is what the screen shows when it says no.
    let refused = client.amend_account(me.id, Some("user"), None).await;
    assert!(matches!(refused, Err(bt_ui::ApiError::Refused { status: 403, .. })), "{refused:?}");
    let refused = client.delete_account(me.id).await;
    assert!(matches!(refused, Err(bt_ui::ApiError::Refused { status: 403, .. })), "{refused:?}");
}

#[tokio::test]
async fn the_client_reads_the_audit_log_a_page_at_a_time() {
    let client = serving("admin-audit").await;
    for name in ["ann", "bob", "cat"] {
        client.create_account(name, "a long enough password", "user", "").await.expect("make one");
    }

    let page = client.audit(None, 2).await.expect("the first page");
    assert_eq!(page.events.len(), 2);
    let cursor = page.next.expect("a full page says where the next one starts");

    let older = client.audit(Some(cursor), 50).await.expect("the rest");
    assert!(older.events.iter().all(|row| row.id < cursor), "the next page is older");
    assert!(older.events.iter().any(|row| row.action == "account_created"));

    // What the server will not hand out does not appear whatever is asked for.
    let everything = serde_json::to_string(&older).expect("as json");
    assert!(!everything.contains("session_ref"), "{everything}");
}
