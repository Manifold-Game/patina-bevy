//! The plugin's seeded draws: the numbers `random(in: 1..6)` and its kin take
//! (`guest.random`).

/// The seeded draws a game's scripts take their numbers from: each draw mixes the
/// seed, how many draws came before it, the call's site (a hash of its place in the
/// mod's code) and the entity it is about. The same seed, and the same runs in the
/// same order, draw the same numbers.
///
/// A run undone (one that fails) keeps its draws drawn: the numbers after it are
/// not the ones it saw again.
#[derive(Clone, Debug, Default)]
pub(crate) struct Dice {
    seed: u64,
    draws: u64,
}

impl Dice {
    /// Draws from `seed`, none drawn yet.
    pub(crate) fn new(seed: u64) -> Dice {
        Dice { seed, draws: 0 }
    }

    /// A whole number from `low` to `high`, both in, for the call at `site` about
    /// the entity `subject`: `low` when `high` is below it.
    pub(crate) fn draw(&mut self, site: u64, subject: u64, low: i64, high: i64) -> i64 {
        if high <= low {
            return low;
        }
        self.draws += 1;
        let x = mix(mix(mix(self.seed ^ mix(self.draws)) ^ site) ^ subject);
        // `x` scaled onto the span (at most 2^64 numbers), by its high bits.
        let span = (i128::from(high) - i128::from(low) + 1) as u128;
        let offset = (u128::from(x) * span) >> 64;
        (i128::from(low) + offset as i128) as i64
    }
}

/// SplitMix64's finalizer: every bit of `z` stirred into every bit of the result.
fn mix(z: u64) -> u64 {
    let z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}
