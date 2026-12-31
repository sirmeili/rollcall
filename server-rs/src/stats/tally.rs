//! Adding up grams and what they cost.

use std::collections::HashMap;
use std::hash::Hash;

use serde::Serialize;

/// Some grams added up. Rounding waits until all are added, or the parts of a total would not
/// add up to it.
#[derive(Clone, Default)]
pub struct Tally {
    pub grams: f64,
    /// Some of it is on a spool that isn't empty yet, so it may still change (ADR-0029).
    pub provisional: bool,
    /// What the grams with a known price cost, in the currency's smallest unit.
    known_minor: f64,
    unpriced_grams: f64,
}

impl Tally {
    /// Grams on a spool that costs `per_gram`, if that is known.
    pub fn of(grams: f64, per_gram: Option<f64>, provisional: bool) -> Self {
        Self {
            grams,
            provisional,
            known_minor: per_gram.map_or(0.0, |per_gram| grams * per_gram),
            unpriced_grams: if per_gram.is_none() { grams } else { 0.0 },
        }
    }

    pub fn add(&mut self, other: &Self) {
        self.grams += other.grams;
        self.provisional |= other.provisional;
        self.known_minor += other.known_minor;
        self.unpriced_grams += other.unpriced_grams;
    }

    /// What the grams with a known price cost.
    pub fn known_minor(&self) -> f64 {
        self.known_minor
    }

    /// Whether some of the grams are on a spool whose price nobody knows.
    pub fn has_unpriced_grams(&self) -> bool {
        self.unpriced_grams > 0.0
    }

    pub fn shown(&self) -> Use {
        Use {
            grams_used: Grams {
                grams: rounded(self.grams),
                provisional: self.provisional,
            },
            filament_cost: self.cost(),
        }
    }

    pub fn cost(&self) -> Cost {
        Cost {
            known_minor: rounded(self.known_minor),
            unpriced_grams: rounded(self.unpriced_grams),
            provisional: self.provisional,
        }
    }
}

/// To the nearest whole number, and a half to the even one, as Python rounds.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a number too large for the type becomes the largest there is"
)]
pub fn rounded(number: f64) -> i64 {
    number.round_ties_even() as i64
}

/// A tally as the API shows it.
#[derive(Serialize)]
pub struct Use {
    grams_used: Grams,
    filament_cost: Cost,
}

#[derive(Serialize)]
struct Grams {
    grams: i64,
    provisional: bool,
}

#[derive(Serialize)]
pub struct Cost {
    known_minor: i64,
    /// These grams aren't free: nobody knows what they cost.
    unpriced_grams: i64,
    provisional: bool,
}

/// A tally for each of several things, in the order they first came up. The order matters where
/// two have used as much.
pub struct Tallies<K> {
    tallies: Vec<(K, Tally)>,
    places: HashMap<K, usize>,
}

impl<K> Default for Tallies<K> {
    fn default() -> Self {
        Self {
            tallies: Vec::new(),
            places: HashMap::new(),
        }
    }
}

impl<K: Clone + Eq + Hash> Tallies<K> {
    pub fn add(&mut self, key: K, amount: &Tally) {
        let place = *self.places.entry(key.clone()).or_insert_with(|| {
            self.tallies.push((key, Tally::default()));
            self.tallies.len() - 1
        });
        self.tallies[place].1.add(amount);
    }

    pub fn iter(&self) -> impl Iterator<Item = &(K, Tally)> {
        self.tallies.iter()
    }

    /// The most used first, and of two with as much, by name.
    pub fn most_used_first(self, name: impl Fn(&K) -> String) -> Vec<(K, Tally)> {
        let mut tallies = self.tallies;
        tallies.sort_by(|(one, one_used), (other, other_used)| {
            other_used
                .grams
                .total_cmp(&one_used.grams)
                .then_with(|| name(one).cmp(&name(other)))
        });
        tallies
    }
}
