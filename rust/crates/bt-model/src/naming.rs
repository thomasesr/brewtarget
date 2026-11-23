// SPDX-License-Identifier: GPL-3.0-or-later
//
// bt-model/src/naming.rs is part of Brewtarget, and is copyright the following authors 2026:
//   • The Brewtarget contributors
//
// Brewtarget is free software: you can redistribute it and/or modify it under the terms of the GNU General Public
// License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later
// version.  See <http://www.gnu.org/licenses/>.
//
// Ported from src/model/NamedEntity.cpp

//! Telling two things of the same name apart.
//!
//! Ported from `NamedEntity::modifyClashingName`.  Copying a recipe called "Best Bitter" gives
//! "Best Bitter (1)", copying that gives "Best Bitter (2)", and so on -- the number is read off
//! the end of the name and raised, rather than another bracket being added each time.

/// Turn a name into the next name in its series.
///
/// The C++ matches `(n)` at the end of the name, with or without spaces before the bracket.
/// Where there is one, it is replaced by `(n + 1)`; where there is not, ` (1)` is added.
pub fn modify_clashing_name(name: &str) -> String {
    let trimmed = name.trim_end();
    if let Some(opened) = trimmed.strip_suffix(')') {
        let digits_end = opened.len();
        let digits_start = opened.trim_end_matches(|character: char| character.is_ascii_digit()).len();
        if digits_start < digits_end
            && let Some(before) = opened[..digits_start].strip_suffix('(')
            && let Ok(number) = opened[digits_start..].parse::<u32>()
        {
            return format!("{} ({})", before.trim_end(), number + 1);
        }
    }
    format!("{trimmed} (1)")
}

/// The first name in the series that nothing is using yet.
pub fn unused_name(name: &str, taken: &[String]) -> String {
    let mut candidate = modify_clashing_name(name);
    while taken.iter().any(|used| used == &candidate) {
        candidate = modify_clashing_name(&candidate);
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_gains_a_number_and_then_counts_up() {
        assert_eq!(modify_clashing_name("Best Bitter"), "Best Bitter (1)");
        assert_eq!(modify_clashing_name("Best Bitter (1)"), "Best Bitter (2)");
        assert_eq!(modify_clashing_name("Best Bitter (9)"), "Best Bitter (10)");
        // "with or without space(s) preceding the left bracket"
        assert_eq!(modify_clashing_name("Best Bitter(3)"), "Best Bitter (4)");
    }

    #[test]
    fn brackets_that_are_not_a_number_are_left_alone() {
        assert_eq!(modify_clashing_name("Best Bitter (old)"), "Best Bitter (old) (1)");
        assert_eq!(modify_clashing_name("Best Bitter ()"), "Best Bitter () (1)");
    }

    #[test]
    fn a_name_in_use_is_passed_over() {
        let taken = vec!["Stout (1)".to_owned(), "Stout (2)".to_owned()];
        assert_eq!(unused_name("Stout", &taken), "Stout (3)");
    }
}
