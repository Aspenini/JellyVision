//! Which picture to fetch next.
//!
//! The newest request goes first, because it is what the user is looking at now, and requests
//! that scrolled past while still waiting are dropped rather than downloaded.

use jellyvision_api::ImageRef;
use std::collections::VecDeque;

/// More than fit on a television-sized page of posters.
const WAITING: usize = 160;

#[derive(Default)]
pub(crate) struct Queue {
    /// Newest last.
    visible: VecDeque<ImageRef>,
    /// Asked for ahead of time; only served when nothing visible waits.
    ahead: VecDeque<ImageRef>,
}

impl Queue {
    /// Returns what had to be dropped to make room, for the UI to ask for again if it still
    /// matters.
    pub fn push(&mut self, image: ImageRef, ahead: bool) -> Option<ImageRef> {
        if ahead {
            if !self.visible.contains(&image) && !self.ahead.contains(&image) {
                self.ahead.push_back(image);
            }
            return if self.ahead.len() > WAITING { self.ahead.pop_front() } else { None };
        }
        self.ahead.retain(|i| *i != image);
        self.visible.retain(|i| *i != image);
        self.visible.push_back(image);
        if self.visible.len() > WAITING { self.visible.pop_front() } else { None }
    }

    pub fn pop(&mut self) -> Option<ImageRef> {
        self.visible.pop_back().or_else(|| self.ahead.pop_front())
    }

    pub fn clear(&mut self) {
        self.visible.clear();
        self.ahead.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jellyvision_api::ImageKind;

    fn image(n: usize) -> ImageRef {
        ImageRef { item: n.to_string(), kind: ImageKind::Primary, tag: String::new(), width: 1 }
    }

    #[test]
    fn what_is_on_screen_comes_before_what_scrolled_past_and_what_may_come() {
        let mut q = Queue::default();
        q.push(image(100), true);
        q.push(image(1), false);
        q.push(image(2), false);
        q.push(image(1), false);
        let order: Vec<_> = std::iter::from_fn(|| q.pop()).map(|i| i.item).collect();
        assert_eq!(order, ["1", "2", "100"]);
    }

    #[test]
    fn a_long_fling_does_not_queue_everything_it_passed() {
        let mut q = Queue::default();
        let dropped = (0..1000).filter_map(|n| q.push(image(n), false)).count();
        assert_eq!(dropped, 1000 - WAITING);
        assert_eq!(q.pop().unwrap().item, "999");
    }
}
