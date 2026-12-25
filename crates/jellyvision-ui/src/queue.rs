//! What plays one after another: a playlist, a collection, a series.

use crate::state::Ui;
use crate::together::resume;
use jellyvision_core::Item;
use jellyvision_core::api::{Ask, Repeating};
use rune::Tx;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Repeat {
    #[default]
    Off,
    All,
    One,
}

impl Repeat {
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }
}

impl Repeat {
    pub fn for_server(self) -> Repeating {
        match self {
            Self::Off => Repeating::None,
            Self::All => Repeating::All,
            Self::One => Repeating::One,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Queue {
    pub items: Vec<Item>,
    /// The one playing.
    pub at: usize,
    pub repeat: Repeat,
    /// The order from before shuffling, by id. What was removed since is simply no longer found.
    before: Option<Vec<String>>,
}

impl Queue {
    pub fn new(items: Vec<Item>, at: usize) -> Self {
        Self { at: at.min(items.len().saturating_sub(1)), items, ..Self::default() }
    }

    /// The server keeps the order from before shuffling to itself.
    pub fn of_group(items: Vec<Item>, at: usize, shuffled: bool) -> Self {
        Self { before: shuffled.then(Vec::new), ..Self::new(items, at) }
    }

    pub fn current(&self) -> Option<&Item> {
        self.items.get(self.at)
    }

    pub fn is_shuffled(&self) -> bool {
        self.before.is_some()
    }

    /// What follows when somebody asks for the next one. Repeating one only counts for an end
    /// nobody asked for.
    pub fn after(&self) -> Option<usize> {
        let next = self.at + 1;
        if next < self.items.len() {
            Some(next)
        } else {
            (self.repeat != Repeat::Off && !self.items.is_empty()).then_some(0)
        }
    }

    pub fn before(&self) -> Option<usize> {
        self.at.checked_sub(1).or((self.repeat != Repeat::Off).then(|| self.items.len().checked_sub(1)).flatten())
    }

    /// Mixes everything after the present one, which stays first; or puts the old order back.
    pub fn shuffle(&mut self, on: bool, seed: u64) {
        let playing = self.current().map(|i| i.id.clone());
        if on {
            self.before = Some(self.items.iter().map(|i| i.id.clone()).collect());
            if self.at < self.items.len() {
                self.items.swap(0, self.at);
            }
            mix(self.items.get_mut(1..).unwrap_or_default(), seed);
        } else if let Some(before) = self.before.take() {
            // Those added since go last, as they would have.
            self.items.sort_by_key(|i| before.iter().position(|b| *b == i.id).unwrap_or(usize::MAX));
        }
        self.at = playing.and_then(|id| self.items.iter().position(|i| i.id == id)).unwrap_or(0);
    }

    /// Takes one out, unless it is playing.
    pub fn remove(&mut self, n: usize) {
        if n != self.at && n < self.items.len() {
            self.items.remove(n);
            if n < self.at {
                self.at -= 1;
            }
        }
    }
}

/// Fisher and Yates, with a small generator that is good enough for an evening's order.
pub(crate) fn mix<T>(items: &mut [T], seed: u64) {
    let mut x = seed | 1;
    for n in (1..items.len()).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        items.swap(n, (x % (n as u64 + 1)) as usize);
    }
}

/// Different every time.
pub(crate) fn seed() -> u64 {
    use std::hash::BuildHasher;
    std::hash::RandomState::new().hash_one(0)
}

impl Ui {
    /// Plays `items` one after another, from number `at`.
    pub(crate) fn play_all(&mut self, items: Vec<Item>, at: usize, shuffle: bool, tx: &mut Tx) {
        let mut queue = Queue::new(items, at);
        if shuffle {
            // Which one comes first is up to chance as well.
            queue.at = (seed() % queue.items.len().max(1) as u64) as usize;
            queue.shuffle(true, seed());
        }
        let Some(first) = queue.current().cloned() else { return };
        if self.share(&queue.items, queue.at, resume(&first, false)) {
            return;
        }
        self.start(&first, false, tx);
        self.queue = Some(queue);
    }

    pub(crate) fn jump_to(&mut self, n: usize, from_start: bool, tx: &mut Tx) {
        if let Some(entry) = self.group_entry(n) {
            return self.ask(Ask::Jump(entry));
        }
        let Some(item) = self.queue.as_ref().and_then(|q| q.items.get(n)).cloned() else { return };
        if let Some(q) = &mut self.queue {
            q.at = n;
        }
        self.start(&item, from_start, tx);
    }

    /// What plays after this: the queue's next, or for an episode on its own the one after it.
    pub(crate) fn next_item(&self) -> Option<&Item> {
        match &self.queue {
            Some(q) => q.items.get(q.after()?),
            None => self.watching.as_ref()?.playback.as_ref()?.next.as_ref(),
        }
    }

    /// The next one, once this one is as good as over.
    pub(crate) fn up_next(&self) -> Option<&Item> {
        let over = self.watching.as_ref()?.is_nearly_over();
        self.next_item().filter(|_| over && self.queue.as_ref().is_none_or(|q| q.repeat != Repeat::One))
    }

    pub(crate) fn play_next(&mut self, tx: &mut Tx) {
        if self.group_next() {
            return;
        }
        match &self.queue {
            Some(q) => {
                if let Some(n) = q.after() {
                    self.jump_to(n, true, tx);
                }
            }
            None => {
                if let Some(next) = self.next_item().cloned() {
                    self.start(&next, true, tx);
                }
            }
        }
    }

    /// Back to the start of this one first, unless that was just now.
    pub(crate) fn play_previous(&mut self, tx: &mut Tx) {
        let early = self.watching.as_ref().is_some_and(|w| w.live || w.status.time < 5.0);
        match self.queue.as_ref().and_then(Queue::before).filter(|_| early) {
            Some(_) if self.group_previous() => {}
            Some(n) => self.jump_to(n, true, tx),
            None => self.seek(0.0, true),
        }
    }

    pub(crate) fn toggle_shuffle(&mut self) {
        if self.is_shared() {
            return self.ask(Ask::Shuffle(!self.queue.as_ref().is_some_and(Queue::is_shuffled)));
        }
        if let Some(q) = &mut self.queue {
            q.shuffle(!q.is_shuffled(), seed());
        }
    }

    pub(crate) fn cycle_repeat(&mut self) {
        let next = self.queue.as_ref().map(|q| q.repeat.next());
        self.set_repeat(next.unwrap_or_default());
    }

    pub(crate) fn set_repeat(&mut self, how: Repeat) {
        if self.is_shared() {
            self.ask(Ask::Repeat(how.for_server()));
        } else if let Some(q) = &mut self.queue {
            q.repeat = how;
        }
    }

    pub(crate) fn take_out(&mut self, n: usize) {
        if let Some(entry) = self.group_entry(n) {
            self.ask(Ask::Remove(entry));
        } else if let Some(q) = &mut self.queue {
            q.remove(n);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue(n: usize, at: usize) -> Queue {
        Queue::new((0..n).map(|n| Item { id: n.to_string(), ..Item::default() }).collect(), at)
    }

    fn ids(q: &Queue) -> String {
        q.items.iter().map(|i| i.id.as_str()).collect()
    }

    #[test]
    fn it_ends_or_goes_round() {
        let mut q = queue(3, 2);
        assert_eq!((q.after(), q.before()), (None, Some(1)));
        q.repeat = Repeat::All;
        assert_eq!(q.after(), Some(0));
        q.at = 0;
        assert_eq!((q.after(), q.before()), (Some(1), Some(2)));
        assert_eq!((queue(0, 5).after(), queue(0, 5).before()), (None, None));
    }

    #[test]
    fn shuffling_keeps_what_plays_and_can_be_undone() {
        let mut q = queue(9, 4);
        q.shuffle(true, 77);
        assert_eq!((q.at, &*q.current().unwrap().id), (0, "4"));
        let mut all: Vec<_> = ids(&q).chars().collect();
        assert_ne!(ids(&q), "401235678");
        all.sort_unstable();
        assert_eq!(all.iter().collect::<String>(), "012345678", "nothing lost");
        q.shuffle(false, 0);
        assert_eq!((&*ids(&q), q.at), ("012345678", 4));
    }

    #[test]
    fn changing_the_queue_leaves_what_plays_alone() {
        let mut q = queue(4, 2);
        q.remove(0);
        q.remove(1);
        assert_eq!((&*ids(&q), &*q.current().unwrap().id), ("123", "2"), "not even by asking for it");
    }
}
