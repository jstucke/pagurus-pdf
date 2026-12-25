//! The history (see the glossary): the places jumps left, to go Back to, and the places Back
//! left, to go Forward to again, as in a browser. A place is a [`Position`], the page point at
//! the viewport's top-left, so a zoom or a view-mode change in between doesn't move it.
//!
//! Jumps (links, outline entries, comments chosen in the comment list, Home, End) are recorded;
//! scrolling and page turns aren't. A run of jumps from the outline tree (or the comment list),
//! with nothing else moving the view in between, is one jump: only the place before the first
//! is recorded, so one Back undoes a browse through the tree.

use rune::Tx;

use crate::navigation::Direction;
use crate::position::Position;
use crate::state::State;

/// The most places Back can go to; the oldest go first.
const MAX_BACK: usize = 100;

/// Two places closer than this (in page points) are the same place.
const SAME_PLACE: f64 = 0.5;

#[derive(Default, Debug)]
pub(crate) struct History {
    /// Where Back goes, the most recent last.
    back: Vec<Position>,
    /// Where Forward goes, the most recent last.
    forward: Vec<Position>,
    /// Where the last jump from the outline tree landed, while a run of them goes on: the next
    /// tree jump from there records nothing. None when the place before the run wasn't recorded
    /// (that jump stayed where it was), so the next one records it.
    tree_run: Option<Position>,
}

impl History {
    pub(crate) fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub(crate) fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// A jump left `from`: Back goes there next, and the way Forward is dropped.
    fn record(&mut self, from: Position) {
        self.forward.clear();
        self.back.push(from);
        if self.back.len() > MAX_BACK {
            self.back.remove(0);
        }
    }

    /// The pages moved: each place goes with its page (`moved` gives a page's new number), and
    /// places on a page that went are forgotten.
    pub(crate) fn remap(&mut self, moved: impl Fn(usize) -> Option<usize>) {
        for places in [&mut self.back, &mut self.forward] {
            places.retain_mut(|p| moved(p.page).map(|page| p.page = page).is_some());
        }
        self.tree_run = None;
    }

    /// One step `direction` (Back or Forward) from `here`: the place to go to, if there is one;
    /// `here` becomes the place to step the other way to.
    fn take(&mut self, direction: Direction, here: Position) -> Option<Position> {
        let (from, to) = match direction {
            Direction::Back => (&mut self.back, &mut self.forward),
            Direction::Forward => (&mut self.forward, &mut self.back),
        };
        let place = from.pop()?;
        to.push(here);
        Some(place)
    }
}

pub(crate) fn same_place(a: Position, b: Position) -> bool {
    a.page == b.page && (a.point - b.point).hypot() < SAME_PLACE
}

impl State {
    /// Where the view is: the position at the viewport's top-left. None without a document.
    pub(crate) fn here(&self) -> Option<Position> {
        self.position_at([0.0, 0.0])
    }

    /// Jumps as `go` does, and remembers the place it left for Back, unless it landed there
    /// again. A new jump drops the places Forward would have gone to.
    pub(crate) fn remember_jump(&mut self, tx: &mut Tx, go: impl FnOnce(&mut State, &mut Tx)) {
        self.per_doc.history.tree_run = None;
        self.jump_and_record(tx, go);
    }

    /// [`State::remember_jump`]'s jump and record. True if it remembered the place it left.
    fn jump_and_record(&mut self, tx: &mut Tx, go: impl FnOnce(&mut State, &mut Tx)) -> bool {
        let from = self.here();
        go(self, tx);
        if let (Some(from), Some(landed)) = (from, self.here())
            && !same_place(from, landed)
        {
            self.per_doc.history.record(from);
            return true;
        }
        false
    }

    /// A jump from the outline tree (or the comment list, or the thumbnails' keys), as `go`
    /// does: remembered as [`State::remember_jump`] does, unless it carries on a run of tree
    /// jumps (the view is still where the last one landed).
    pub(crate) fn remember_tree_jump(&mut self, tx: &mut Tx, go: impl FnOnce(&mut State, &mut Tx)) {
        let carries_on =
            self.per_doc.history.tree_run.zip(self.here()).is_some_and(|(landed, here)| same_place(landed, here));
        // The run's first place is remembered: by this jump, or by the run's first.
        let first_remembered = if carries_on {
            go(self, tx);
            true
        } else {
            self.jump_and_record(tx, go)
        };
        self.per_doc.history.tree_run = if first_remembered { self.here() } else { None };
    }

    /// Back to the place the last jump left; this place becomes Forward's.
    pub(crate) fn go_back(&mut self, tx: &mut Tx) {
        self.step(Direction::Back, tx);
    }

    /// Forward to the place the last Back left; this place becomes Back's again.
    pub(crate) fn go_forward(&mut self, tx: &mut Tx) {
        self.step(Direction::Forward, tx);
    }

    fn step(&mut self, direction: Direction, tx: &mut Tx) {
        self.per_doc.history.tree_run = None;
        let Some(here) = self.here() else { return };
        if let Some(place) = self.per_doc.history.take(direction, here) {
            self.scroll_to_position(place, [0.0, 0.0], tx);
        }
    }
}
