# bt-ui

The Brewtarget interface. Replaces the Qt widgets in `src/` and `ui/`.

The components here are written once and rendered by [Dioxus](https://dioxuslabs.com/) to a
browser, a desktop window or a phone, so there is one description of what the application
looks like rather than one per platform. Only the browser target is built today; the desktop
one needs a system WebView and is not wired up yet.

## The one rule

**Nothing in this crate touches a database or parses a file.** It asks `bt-api` over HTTP.

That is not tidiness. It is the Stage 2 boundary — when authentication and per-user isolation
arrive, they land in one place on the server because the interface already cannot reach the
data — and it is what keeps this crate compiling for `wasm32-unknown-unknown`, since both
`bt-store` and `bt-format` pull in `getrandom`, which refuses to build for that target.

What it *does* share with the server is `bt-model` and `bt-calc`. A recipe's figures are
worked out in the browser, by the same code the server would run, so they move as you type
without a round trip and without the arithmetic existing twice.

```sh
cargo check -p bt-ui --target wasm32-unknown-unknown
```

Run that before believing a change is finished. Compiling natively proves nothing, and the
dependency that breaks the browser build is usually one you did not add directly.

## Layout

```
src/
  lib.rs            the application, and the one Client every screen asks for
  route.rs          every address the interface answers to
  client.rs         the HTTP client: one method per thing the server can be asked
  theme.rs          theme, palette mode, scale and language, applied live and persisted
  i18n.rs           the message catalogue and the t! macro
  generated/        the translated catalogues, from tools/import-translations.py
  views/            one module per screen
assets/
  brewtarget.css    all of the styling
  i18n/*.ftl        the message catalogues, English first
  icons/            SVG and PNG, carried over from the Qt resources
```

`views/` has about thirty-five modules. The ones worth knowing before reading the rest:

| Module | What it holds |
| --- | --- |
| `recipe.rs` | The recipe screen: its six tabs, and the working copy every field edits. |
| `live.rs` | Fields and table cells that save as you leave them. The editing context. |
| `table.rs` | The table widget, its columns, sorting and search. |
| `tree.rs` | The folder tree, as `BtTreeView` has it. |
| `classic.rs` | The classic frame: menu bar, tool bar, tree pane. |
| `brewday.rs` | The brew day sheet, written from the recipe or edited by hand. |
| `recipe_format.rs` | A recipe written out as text or BBCode, for sharing. |
| `editor.rs` | The ingredient editors, built from `schema/editors.json`. |

## Styling

Plain CSS, one file, in `assets/brewtarget.css`. A utility framework would mean a Node
toolchain, which is the thing this design avoids.

Two themes — `modern` and `classic`, the latter emulating the Qt window — and three palette
modes: `light`, `dark`, or following the system. Both are attributes on the document root
(`data-theme`, `data-mode`) over a set of CSS custom properties, so a theme is a palette
swap rather than a second stylesheet. The classic frame also honours a `scale`, because the
Qt application's sizes were fixed to the desktop it was written for and a browser is shown on
anything from a laptop to a television.

Printing is the browser's, not a dialog of its own. The print rules force the light palette:
the dark one is legible on a screen and invisible on paper.

## Translations

Every word on screen comes from a [Fluent](https://projectfluent.org/) catalogue. No string
is written into the markup.

```rust
t!("recipe-tab-water")                     // a message
t!("table-search", what = "hops")          // one with a value in it
```

`assets/i18n/en.ftl` is the source catalogue, grouped by the screen each message belongs to.
The other twenty-eight are carried across from the Qt `translations/*.ts` files by
`tools/import-translations.py` and compiled in — all of them together are about twenty
kilobytes, so fetching one would be more machinery than the bytes are worth.

Three things follow from how it is built:

- **A key is named for where it is shown, not for what it says**, so rewording a label does
  not rename its key and lose every translation of it.
- **An untranslated message reads in English**, because English is loaded underneath the
  chosen language rather than beside it.
- **A message can be read with no interface running.** `Which::title()` is ordinary Rust and
  a test calls it with no Dioxus runtime around it, so the lookup falls back to the
  compiled-in English rather than panicking on a signal read.

Coverage varies a great deal. **Brazilian Portuguese is complete**, having been finished by
hand. The rest are what the Qt corpus could supply: Danish is the best of them at a little
under half, most of the major languages sit near a third, and several are in single figures —
because half of the catalogue is wording written for this interface that has no Qt original.
The selector says so against each language rather than leaving a brewer to discover it.

A catalogue is safe to edit by hand. `import-translations.py` fills gaps and leaves what is
already there alone, so finishing a language is a matter of writing the missing messages into
its `.ftl` and running the importer to re-sort them.

`tools/check-i18n.py` fails if the catalogue and the call sites disagree, and counts any
string still written into the markup. That count is currently zero and is meant to stay there.

## Testing

```sh
cd rust
cargo test -p bt-ui                                   # unit tests, and the client against a real server
cargo check -p bt-ui --target wasm32-unknown-unknown

cd ..
python3 tools/check-i18n.py                           # the catalogue and the call sites agree
```

`tests/client.rs` runs against a real `bt-api` rather than a stand-in. The risk worth covering
is the two disagreeing, and a stand-in would agree with whatever it was told.

Unit tests live beside the code they cover and mirror the C++ tests where there were any —
`views/rulers.rs` keeps the IBU/GU thresholds from `IbuGuSlider`, `views/format.rs` the
number formatting from the Qt table models.

### Looking at it

A rendered screen is the only way to catch some faults, and two classes have come up often
enough to be worth naming: a **message key printed instead of its message**, which looks like
nothing else on a page and can be scanned for directly, and a **missing context**, which does
not merely misbehave but brings the whole page down. Neither shows up in a diff.

```sh
dx serve --package bt-web     # against a running bt-server
```
