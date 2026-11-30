// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/rulers.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from src/RangedSlider.cpp, src/IbuGuSlider.cpp, src/StyleRangeWidget.cpp and the
// slider setup in src/MainWindow.cpp @ 17ac625c56c7a6fd9686737b724332f1e33f0335

//! The style rulers: each figure a recipe has, as a marker against the range its style allows.
//!
//! The Qt application draws these with a hand-painted widget (`RangedSlider`).  A browser already
//! has a painter: this lays the same pieces out as CSS.  The recipe's value is a marker line, the
//! style's acceptable range a band behind it, and the number sits to the right.

use bt_calc::color::srm_to_display_color;
use bt_calc::recipe::Calculated;
use bt_model::recipe::Recipe;
use dioxus::prelude::*;

use crate::t;

/// Everything a ruler needs, already worked out in display terms.
#[derive(Clone, PartialEq)]
struct Ruler {
    label: &'static str,
    value_text: String,
    /// Where the marker sits, 0..1 across the track.
    marker: f64,
    /// Where the style's range sits, as (left, right) fractions.
    band: Option<(f64, f64)>,
    /// Primary tick positions, 0..1.
    ticks: Vec<f64>,
    /// A gradient painted over the track instead of the plain green.
    background: Option<String>,
    /// A word to show under the value, where the C++ floats one over the marker.
    caption: Option<String>,
    /// Whether the style's range is drawn as a window rather than as a filled band.
    ///
    /// `MainWindow` gives the colour slider a transparent brush and a thick black pen
    /// (`setPreferredRangeBrush(QColor(0,0,0,0))`, `setPreferredRangePen`), so the range reads as
    /// a pane of glass held over the beer colours rather than a block painted on top of them.
    /// The other sliders keep `StyleRangeWidget`'s filled dark green.
    window: bool,
}

/// Where a value lies across a range, clamped so an out-of-range value sits on the edge.
fn frac(value: f64, min: f64, max: f64) -> f64 {
    if max <= min { 0.0 } else { ((value - min) / (max - min)).clamp(0.0, 1.0) }
}

/// The style's acceptable range as fractions, or nothing when the style does not record one.
fn band(min: Option<f64>, max: Option<f64>, scale_min: f64, scale_max: f64) -> Option<(f64, f64)> {
    let (min, max) = (min?, max?);
    // A style with no range is stored as 0..0, which is nothing to draw.
    if min >= max {
        return None;
    }
    Some((frac(min, scale_min, scale_max), frac(max, scale_min, scale_max)))
}

/// Primary tick positions across a range.
fn ticks(min: f64, max: f64, interval: f64) -> Vec<f64> {
    if interval <= 0.0 || max <= min {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut tick = min + interval;
    // The C++ stops before the last tick so the edge of the track is not doubled.
    while max - tick > interval - 1e-6 {
        out.push((tick - min) / (max - min));
        tick += interval;
    }
    out
}

/// The beer-colour gradient the Color ruler paints, SRM 0 to 50.
fn color_gradient() -> String {
    let stops: Vec<String> = (0..=50)
        .map(|srm| {
            let [red, green, blue] = srm_to_display_color(srm as f64);
            format!("rgb({red},{green},{blue}) {:.3}%", srm as f64 / 50.0 * 100.0)
        })
        .collect();
    format!("linear-gradient(to right, {})", stops.join(", "))
}

/// The malt-to-hops gradient the IBU/GU ruler paints, from `IbuGuSlider`.  The white ends are
/// commented out in the C++ but are plainly the intent, so they are kept.
fn ibu_gu_gradient() -> String {
    "linear-gradient(to right, rgb(255,255,255) 0%, rgb(252,144,48) 32%, rgb(252,204,4) 40%, \
     rgb(243,252,4) 48.5%, rgb(185,240,120) 58.5%, rgb(121,201,121) 74.5%, rgb(255,255,255) 100%)"
        .to_owned()
}

/// What the balance of bitterness to gravity is called, from `IbuGuSlider::setValue`.
fn ibu_gu_caption(value: f64) -> String {
    if value < 0.28 {
        t!("rulers-cloying")
    } else if value < 0.36 {
        t!("rulers-extra-malty")
    } else if value < 0.44 {
        t!("rulers-slightly-malty")
    } else if value < 0.53 {
        t!("rulers-balanced")
    } else if value < 0.64 {
        t!("rulers-slightly-hoppy")
    } else if value < 0.85 {
        t!("rulers-extra-hoppy")
    } else {
        t!("rulers-way-hoppy")
    }
}

/// The six rulers, in the order the Qt pane lists them.
fn specs(recipe: &Recipe, figures: &Calculated) -> Vec<Ruler> {
    let style = recipe.style.as_ref();

    // A gravity near 1.000 would make GU near zero and IBU/GU meaningless, so the C++ floors it.
    let gravity_units = ((figures.og - 1.0) * 1000.0).max(1.0);
    let ibu_gu = figures.ibus / gravity_units;

    vec![
        Ruler {
            label: "rulers-og",
            value_text: super::format::decimal(figures.og, 3),
            marker: frac(figures.og, 1.000, 1.120),
            band: band(style.and_then(|style| style.og_min), style.and_then(|style| style.og_max), 1.000, 1.120),
            ticks: ticks(1.000, 1.120, 0.010),
            background: None,
            caption: None,
            window: false,
        },
        Ruler {
            label: "rulers-fg",
            value_text: super::format::decimal(figures.fg, 3),
            marker: frac(figures.fg, 1.000, 1.030),
            band: band(style.and_then(|style| style.fg_min), style.and_then(|style| style.fg_max), 1.000, 1.030),
            ticks: ticks(1.000, 1.030, 0.010),
            background: None,
            caption: None,
            window: false,
        },
        Ruler {
            label: "figure-abv",
            value_text: format!("{}%", super::format::decimal(figures.abv_pct, 1)),
            marker: frac(figures.abv_pct, 0.0, 15.0),
            band: band(style.and_then(|style| style.abv_min), style.and_then(|style| style.abv_max), 0.0, 15.0),
            ticks: ticks(0.0, 15.0, 1.0),
            background: None,
            caption: None,
            window: false,
        },
        Ruler {
            label: "rulers-bitterness-ibu",
            value_text: super::format::decimal(figures.ibus, 1),
            marker: frac(figures.ibus, 0.0, 120.0),
            band: band(style.and_then(|style| style.ibu_min), style.and_then(|style| style.ibu_max), 0.0, 120.0),
            ticks: ticks(0.0, 120.0, 10.0),
            background: None,
            caption: None,
            window: false,
        },
        Ruler {
            label: "figure-color",
            value_text: super::format::decimal(figures.color_srm, 1),
            marker: frac(figures.color_srm, 0.0, 50.0),
            band: band(style.and_then(|style| style.color_min), style.and_then(|style| style.color_max), 0.0, 50.0),
            ticks: ticks(0.0, 50.0, 10.0),
            background: Some(color_gradient()),
            caption: None,
            window: true,
        },
        Ruler {
            label: "rulers-ibu-gu",
            value_text: super::format::decimal(ibu_gu, 2),
            marker: frac(ibu_gu, 0.0, 1.0),
            band: None,
            ticks: Vec::new(),
            background: Some(ibu_gu_gradient()),
            caption: Some(ibu_gu_caption(ibu_gu)),
            window: false,
        },
    ]
}

/// The recipe's figures, drawn as rulers against the range its style allows.
#[component]
pub fn Rulers(recipe: Recipe, figures: Calculated) -> Element {
    let rulers = specs(&recipe, &figures);

    rsx! {
        div { class: "bt-rulers",
            for ruler in rulers {
                RulerRow { ruler }
            }
        }
    }
}

#[component]
fn RulerRow(ruler: Ruler) -> Element {
    let marker = format!("{:.3}%", ruler.marker * 100.0);

    rsx! {
        div { class: "bt-ruler",
            span { class: "bt-ruler-label", {crate::i18n::message(ruler.label)} }
            // Painted in the order `RangedSlider::paintEvent` paints them: the background, then
            // the style's range, the marker, the glassy sheen, and the ticks on top of the lot.
            div {
                class: "bt-ruler-track",
                style: "background: {ruler.background.as_deref().unwrap_or_default()}",
                if let Some((left, right)) = ruler.band {
                    div {
                        class: if ruler.window { "bt-ruler-band bt-window" } else { "bt-ruler-band" },
                        style: "left: {left * 100.0:.3}%; width: {(right - left) * 100.0:.3}%",
                    }
                }
                div {
                    class: if ruler.window { "bt-ruler-marker bt-half" } else { "bt-ruler-marker" },
                    style: "left: {marker}",
                }
                div { class: "bt-ruler-glass" }
                for tick in ruler.ticks.iter() {
                    div {
                        key: "{tick:.5}",
                        class: "bt-ruler-tick",
                        style: "left: {tick * 100.0:.3}%",
                    }
                }
            }
            div { class: "bt-ruler-value",
                span { class: "bt-ruler-number", "{ruler.value_text}" }
                if let Some(caption) = ruler.caption {
                    span { class: "bt-ruler-caption", "{caption}" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The seven words `IbuGuSlider::setValue` picks, at each boundary.  The thresholds are
    /// magic numbers in the C++, so they are pinned here rather than re-derived.
    #[test]
    fn the_balance_of_bitterness_to_gravity_is_named_by_the_c_plus_plus_thresholds() {
        assert_eq!(ibu_gu_caption(0.27), "Cloying");
        assert_eq!(ibu_gu_caption(0.28), "Extra Malty");
        assert_eq!(ibu_gu_caption(0.36), "Slightly Malty");
        assert_eq!(ibu_gu_caption(0.44), "Balanced");
        assert_eq!(ibu_gu_caption(0.53), "Slightly Hoppy");
        assert_eq!(ibu_gu_caption(0.64), "Extra Hoppy");
        assert_eq!(ibu_gu_caption(0.85), "Way Hoppy");
    }

    /// A value outside the range sits on the edge rather than off the track.
    #[test]
    fn a_marker_is_clamped_to_the_track() {
        assert_eq!(frac(0.5, 0.0, 1.0), 0.5);
        assert_eq!(frac(-1.0, 0.0, 1.0), 0.0);
        assert_eq!(frac(2.0, 0.0, 1.0), 1.0);
        assert_eq!(frac(1.0, 5.0, 5.0), 0.0, "a zero-width range is not drawn");
    }

    /// A style that records no range -- the C++ stores it as 0..0 -- draws no band.
    #[test]
    fn a_style_with_no_range_draws_no_band() {
        assert_eq!(band(Some(0.0), Some(0.0), 0.0, 1.0), None);
        assert_eq!(band(None, Some(0.5), 0.0, 1.0), None);
        assert_eq!(band(Some(0.2), Some(0.6), 0.0, 1.0), Some((0.2, 0.6)));
    }

    /// Ticks are placed at the primary interval, never on the ends of the track.
    #[test]
    fn ticks_are_placed_at_the_interval_and_not_on_the_edges() {
        assert_eq!(ticks(0.0, 10.0, 1.0), (1..10).map(|tick| tick as f64 / 10.0).collect::<Vec<_>>());
        assert!(ticks(0.0, 10.0, 0.0).is_empty());
        assert!(ticks(5.0, 5.0, 1.0).is_empty());
    }
}
