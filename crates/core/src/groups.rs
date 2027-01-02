// SPDX-License-Identifier: MIT
//! Things that belong together because something ties them, directly or through others.

/// Which of a number of things are in one group. Each starts in a group of its own.
#[derive(Clone, Debug)]
pub struct Groups {
    above: Vec<usize>,
}

impl Groups {
    /// `count` things on their own, called 0 to `count - 1`.
    pub fn new(count: usize) -> Groups {
        Groups {
            above: (0..count).collect(),
        }
    }

    /// The thing that stands for the group of `one`; a number that is none of them stands for
    /// itself.
    pub fn of(&mut self, one: usize) -> usize {
        let mut top = one;
        while let Some(&next) = self.above.get(top).filter(|&&next| next != top) {
            top = next;
        }
        // What was on the way is brought closer, so that the next look is short.
        let mut at = one;
        while let Some(slot) = self.above.get_mut(at).filter(|next| **next != top) {
            at = std::mem::replace(slot, top);
        }
        top
    }

    /// Puts the groups of `a` and `b` together.
    pub fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.of(a), self.of(b));
        let (low, high) = (a.min(b), a.max(b));
        if low < self.above.len() {
            if let Some(slot) = self.above.get_mut(high) {
                *slot = low;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_tied_through_others_is_one_group() {
        let mut g = Groups::new(6);
        g.join(4, 1);
        g.join(1, 3);
        g.join(3, 4);
        assert_eq!((g.of(1), g.of(3), g.of(4)), (1, 1, 1));
        assert_eq!((g.of(0), g.of(2), g.of(5)), (0, 2, 5));
        // A number that is none of them changes nothing.
        g.join(2, 9);
        assert_eq!((g.of(2), g.of(9)), (2, 9));
    }

    #[test]
    fn a_long_line_is_followed_to_its_end() {
        let mut g = Groups::new(50_000);
        for i in (1..50_000).rev() {
            g.join(i, i - 1);
        }
        assert_eq!(g.of(49_999), 0);
    }
}
