// SPDX-License-Identifier: MIT
//! What is worth keeping from one picture to the next.

use std::collections::btree_map::{BTreeMap, Entry};
use std::sync::Arc;

/// Most things that are kept, however little they weigh.
const MOST_KEPT: usize = 20_000;

/// Things worked out before, by what they were worked out from. Those not used for longest leave
/// when there are too many.
pub(crate) struct Kept<T> {
    known: BTreeMap<u64, (Option<Arc<T>>, u64)>,
    /// What each weighs and all of them do.
    weigh: fn(&T) -> usize,
    weight: usize,
    most: usize,
    clock: u64,
}

impl<T> Kept<T> {
    /// Keeps things until they weigh more than `most` together, each as `weigh` says.
    pub(crate) const fn new(weigh: fn(&T) -> usize, most: usize) -> Kept<T> {
        Kept {
            known: BTreeMap::new(),
            weigh,
            weight: 0,
            most,
            clock: 0,
        }
    }

    /// What goes with `key`, made with `make` unless it was before.
    pub(crate) fn get(&mut self, key: u64, make: impl FnOnce() -> Option<T>) -> Option<Arc<T>> {
        self.clock += 1;
        let clock = self.clock;
        if let Entry::Occupied(mut found) = self.known.entry(key) {
            found.get_mut().1 = clock;
            return found.get().0.clone();
        }
        let made = make().map(Arc::new);
        self.weight += made.as_deref().map_or(0, self.weigh);
        self.known.insert(key, (made.clone(), clock));
        if self.weight > self.most || self.known.len() > MOST_KEPT {
            let mut used: Vec<u64> = self.known.values().map(|(_, used)| *used).collect();
            used.sort_unstable();
            let old = used.get(used.len() / 2).copied().unwrap_or(0);
            let (mut weight, weigh) = (0, self.weigh);
            self.known.retain(|_, (made, used)| {
                let stays = *used > old;
                if stays {
                    weight += made.as_deref().map_or(0, weigh);
                }
                stays
            });
            self.weight = weight;
        }
        made
    }
}
