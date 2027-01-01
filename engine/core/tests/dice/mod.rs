//! Made-up values for a test of a rule that always holds. The same test always
//! gets the same ones. The small ones come first, so the first that breaks the
//! rule is easy to read.
//!
//! ```
//! cases(500, |dice| {
//!     let words = dice.some(6, |dice| dice.text("ab é", 4));
//!     assert_eq!(read(&write(&words)), words);
//! });
//! ```
//!
//! For a part with states, throw the next step: `match dice.roll(3) { .. }`, do
//! the same to a simple model, and compare after each one.
//!
//! Other crates take it with `#[cfg(test)] #[path = ".."] mod dice;`.

// No crate needs all of it.
#![allow(dead_code)]

pub struct Dice {
    state: u64,
    /// So long are the lists and texts of this case at most.
    size: usize,
}

/// Run a test with so many sets of made-up values. A failure says which.
pub fn cases(count: u64, test: impl Fn(&mut Dice)) {
    struct Case(u64);
    impl Drop for Case {
        fn drop(&mut self) {
            if std::thread::panicking() {
                eprintln!("It was the made-up case {}", self.0);
            }
        }
    }
    for case in 0..count {
        let _case = Case(case);
        test(&mut Dice::new(case, 1 + case as usize / 4));
    }
}

impl Dice {
    pub fn new(seed: u64, size: usize) -> Self {
        Self { state: seed, size }
    }

    /// Less than `sides`.
    pub fn roll(&mut self, sides: usize) -> usize {
        // SplitMix64
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % sides as u64) as usize
    }

    pub fn coin(&mut self) -> bool {
        self.roll(2) == 0
    }

    pub fn pick<'a, T>(&mut self, all: &'a [T]) -> &'a T {
        &all[self.roll(all.len())]
    }

    /// Up to `most` of them, and none at times.
    pub fn some<T>(&mut self, most: usize, mut make: impl FnMut(&mut Self) -> T) -> Vec<T> {
        let count = self.roll(most.min(self.size) + 1);
        (0..count).map(|_| make(self)).collect()
    }

    pub fn text(&mut self, letters: &str, most: usize) -> String {
        let letters = letters.chars().collect::<Vec<_>>();
        self.some(most, |dice| *dice.pick(&letters)).into_iter().collect()
    }
}
