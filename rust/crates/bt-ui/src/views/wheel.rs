// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-ui/src/views/wheel.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from src/RadarChart.cpp and src/widgets/RecipeWaterWidget.cpp

//! The water wheel: base, target and actual water on one set of spokes.
//!
//! `RadarChart` paints six spokes, one per mineral ion, and joins each profile's figures into a
//! closed shape, so that the water you have, the water you want and the water you will end up
//! with can be compared at a glance rather than read off three columns of numbers.  Qt paints it
//! with a `QPainter`; a browser has SVG, which is the same picture described rather than drawn.
//!
//! Everything here is `RadarChart`'s own arithmetic: spokes start at twelve o'clock and advance
//! anticlockwise (`StartingAngleInRadians` is a quarter turn, and the y axis is flipped on the
//! way to screen coordinates), the rings are every 50 ppm, and the outermost ring is the
//! smallest multiple of 50 that covers the largest figure on the chart.

use bt_calc::water::{Ion, Profile};
use dioxus::prelude::*;

use crate::t;

/// The spokes, in `RecipeWaterWidget`'s order rather than the order the Actual group lists them.
const SPOKES: [Ion; 6] = [Ion::Calcium, Ion::Bicarbonate, Ion::Sulfate, Ion::Chloride, Ion::Sodium, Ion::Magnesium];

/// How far apart the rings are, in ppm.  `radarChart->init(tr("PPM"), 50, ...)`.
const RING_PPM: f64 = 50.0;

/// One water on the wheel.
#[derive(Clone, PartialEq)]
pub struct Series {
    pub name: String,
    pub profile: Profile,
    /// `colorForBase` is light slate grey, `colorForTarget` dodger blue, `colorForActual` green.
    pub colour: &'static str,
    /// The actual water is dashed, the two profiles solid -- `styleForActual` is `Qt::DashLine`.
    pub dashed: bool,
}

/// Where a figure sits on its spoke, in the chart's own coordinates.
///
/// `polarToQtCartesian`: x is `r·cos θ` and y is `−r·sin θ`, which is what turns a rising angle
/// into an anticlockwise sweep once the screen's y axis is pointing down.
fn point(index: usize, fraction: f64, radius: f64) -> (f64, f64) {
    let angle = std::f64::consts::FRAC_PI_2 + (index as f64) * std::f64::consts::TAU / SPOKES.len() as f64;
    let reach = fraction * radius;
    (reach * angle.cos(), -reach * angle.sin())
}

/// The outermost ring: the smallest multiple of the interval that covers everything drawn, and
/// never less than one interval, so an empty chart still has a scale.
fn outermost(series: &[Series]) -> f64 {
    let largest =
        series.iter().flat_map(|series| SPOKES.iter().map(|ion| series.profile.ppm(*ion))).fold(0.0_f64, f64::max);
    ((largest / RING_PPM).ceil() * RING_PPM).max(RING_PPM)
}

/// One profile's closed shape.
fn shape(series: &Series, top: f64, radius: f64) -> String {
    SPOKES
        .iter()
        .enumerate()
        .map(|(index, ion)| {
            let (x, y) = point(index, series.profile.ppm(*ion) / top, radius);
            format!("{x:.2},{y:.2}")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[component]
pub fn Wheel(series: Vec<Series>) -> Element {
    // Drawn around an origin at the middle, so the arithmetic reads as the polar maths it is.
    const RADIUS: f64 = 100.0;
    const MARGIN: f64 = 46.0;
    let size = 2.0 * (RADIUS + MARGIN);

    let top = outermost(&series);
    let rings = (top / RING_PPM).round() as usize;

    rsx! {
        div { class: "bt-wheel",
            svg {
                class: "bt-wheel-chart",
                view_box: "{-(RADIUS + MARGIN)} {-(RADIUS + MARGIN)} {size} {size}",
                role: "img",

                // SVG says what it is with a title of its own rather than with an attribute.
                title { {t!("wheel-water-profiles-by-mineral-ion-in-parts-per-million")} }

                // The rings, every 50 ppm, with the outermost one labelled as the scale.
                for ring in 1..=rings {
                    circle {
                        key: "ring-{ring}",
                        class: "bt-wheel-ring",
                        cx: "0",
                        cy: "0",
                        r: "{RADIUS * ring as f64 / rings as f64:.2}",
                    }
                }

                // The spokes, and the ion each one stands for.
                for (index, ion) in SPOKES.iter().enumerate() {
                    {
                        let (x, y) = point(index, 1.0, RADIUS);
                        let (label_x, label_y) = point(index, 1.0, RADIUS + 16.0);
                        rsx! {
                            g { key: "spoke-{index}",
                                line {
                                    class: "bt-wheel-spoke",
                                    x1: "0",
                                    y1: "0",
                                    x2: "{x:.2}",
                                    y2: "{y:.2}",
                                }
                                text {
                                    class: "bt-wheel-name",
                                    x: "{label_x:.2}",
                                    y: "{label_y:.2}",
                                    text_anchor: "middle",
                                    dominant_baseline: "middle",
                                    "{ion_name(*ion)}"
                                }
                            }
                        }
                    }
                }

                // The scale, written up the first spoke as `RadarChart` writes it.
                text {
                    class: "bt-wheel-scale",
                    x: "4",
                    y: "{-RADIUS + 4.0:.2}",
                    dominant_baseline: "hanging",
                    "{top:.0} PPM"
                }

                for water in series.iter() {
                    polygon {
                        key: "{water.name}",
                        class: if water.dashed { "bt-wheel-series bt-wheel-dashed" } else { "bt-wheel-series" },
                        points: "{shape(water, top, RADIUS)}",
                        stroke: "{water.colour}",
                        fill: "{water.colour}",
                    }
                }
            }

            ul { class: "bt-wheel-key",
                for water in series.iter() {
                    li { key: "{water.name}",
                        span { class: "bt-wheel-swatch", style: "background: {water.colour}" }
                        "{water.name}"
                    }
                }
            }
        }
    }
}

/// What each ion is called on the chart.  `Water::ionDisplayNames` gives the long names; the
/// spokes have room for the symbols, which is what the Qt chart's axis labels show.
fn ion_name(ion: Ion) -> &'static str {
    match ion {
        Ion::Calcium => "Ca",
        Ion::Magnesium => "Mg",
        Ion::Sodium => "Na",
        Ion::Chloride => "Cl",
        Ion::Sulfate => "SO₄",
        Ion::Bicarbonate => "HCO₃",
        Ion::Carbonate => "CO₃",
    }
}
