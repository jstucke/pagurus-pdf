//! The sidebar's Pages tab: a thumbnail (see the glossary) for every page, in a grid that flows
//! from one centred column into more as the sidebar widens.
//!
//! The thumbnails are one focus stop, which a click on one focuses. It keeps the keys it uses
//! until Esc leaves it (after leaving one page of several selected): the arrows move the
//! selection, jumping to its page, Shift+arrows extend it, Ctrl+A selects every page, and
//! Delete or Backspace deletes the selected pages; the rest go on to the window.
//!
//! A click on a thumbnail selects its page and jumps there; Shift+click selects a range from the
//! last page clicked, Ctrl+click adds or drops a page (and jumps to it too, to inspect it). A
//! selection of one page follows the page the reader is on as they scroll; one of several stays
//! until a plain click or Esc, which leaves the page the reader is on.
//!
//! The action strip above the thumbnails rotates or deletes the selected pages (or the page the
//! reader is on when none are); a right-click on a thumbnail opens a context menu with the same
//! actions, for the selection if the thumbnail is in it, else for its page alone (see `edit`).
//!
//! Each thumbnail is a fixed-size cell: the page's image fits a square box, with the page number
//! below. So the grid's rows are all one height, and its view builds only the rows near
//! its scroll position (`crate::view::pages`).

use std::collections::BTreeSet;
use std::ops::Range;

use rune::tok::space;
use rune::{Key, KeyEvent, Mods, PointerPress, Tx};

use crate::history::same_place;
use crate::position::Position;
use crate::sidebar::SidebarTab;
use crate::state::State;

/// The thumbnails' list: its element's key.
pub(crate) const LIST: &str = "thumbnails";
/// The scroll area its rows are brought into view in.
pub(crate) const SCROLL: &str = "thumbnails-scroll";

/// Rows of thumbnails past the ones in view that render ahead; twice as many, kept.
const ROWS_AHEAD: usize = 1;

/// The thumbnails' grid as it shows: the rows in view, and how many columns it has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ThumbsInView {
    pub(crate) rows: Range<usize>,
    pub(crate) cols: usize,
}

impl ThumbsInView {
    /// The pages of `n` whose thumbnails to render, most urgent first: those in view, then a
    /// row past them below, then above.
    pub(crate) fn wanted(&self, n: usize) -> Vec<usize> {
        let pages = |rows: Range<usize>| (rows.start * self.cols).min(n)..(rows.end * self.cols).min(n);
        let below = self.rows.end..self.rows.end + ROWS_AHEAD;
        let above = self.rows.start.saturating_sub(ROWS_AHEAD)..self.rows.start;
        pages(self.rows.clone()).chain(pages(below)).chain(pages(above)).collect()
    }

    /// The pages whose thumbnails to keep: twice as far.
    pub(crate) fn kept(&self) -> Range<usize> {
        self.rows.start.saturating_sub(2 * ROWS_AHEAD) * self.cols..(self.rows.end + 2 * ROWS_AHEAD) * self.cols
    }
}

/// A context menu open on a thumbnail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ThumbMenu {
    /// The thumbnail's page.
    pub(crate) page: usize,
    /// Where it opened, in window points.
    pub(crate) at: PointerPress,
}

/// The pages selected among the thumbnails (not to be confused with the selection of text).
#[derive(Debug, Default)]
pub(crate) struct SelectedPages {
    selected: BTreeSet<usize>,
    /// Where a Shift+click's or Shift+arrow's range starts: the last page clicked (or
    /// followed, or moved to without Shift).
    anchor: usize,
    /// The page the arrows move from: the last one clicked or moved to.
    cursor: usize,
    /// The page the reader was on, as the selection last saw it.
    pub(crate) on: usize,
    /// Where a jump from a thumbnail landed: while the view is there, a single selection
    /// doesn't follow the page the reader is on, which near the end of the document can be an
    /// earlier one than the page jumped to.
    pub(crate) landed: Option<Position>,
}

impl SelectedPages {
    /// Just page `page`, as when a document opens on it.
    pub(crate) fn only(page: usize) -> SelectedPages {
        SelectedPages { selected: BTreeSet::from([page]), anchor: page, cursor: page, on: page, landed: None }
    }

    /// Pages `pages` (not empty), the reader on page `on`.
    pub(crate) fn of(pages: &[usize], on: usize) -> SelectedPages {
        let first = pages[0];
        SelectedPages { selected: pages.iter().copied().collect(), anchor: first, cursor: first, on, landed: None }
    }

    /// The selected pages, in order.
    pub(crate) fn pages(&self) -> Vec<usize> {
        self.selected.iter().copied().collect()
    }

    pub(crate) fn contains(&self, page: usize) -> bool {
        self.selected.contains(&page)
    }

    /// Are several pages selected?
    pub(crate) fn is_several(&self) -> bool {
        self.selected.len() > 1
    }

    /// Every page of `n`.
    fn select_all(&mut self, n: usize) {
        self.selected = (0..n).collect();
    }

    /// The page the arrows move from.
    pub(crate) fn cursor(&self) -> usize {
        self.cursor
    }

    /// A click on page `page`'s thumbnail with `mods` held.
    fn click(&mut self, page: usize, mods: Mods) {
        if mods.shift {
            self.extend_to(page);
        } else if mods.primary() {
            if !self.selected.remove(&page) {
                self.selected.insert(page);
            }
            self.anchor = page;
            self.cursor = page;
        } else {
            *self = SelectedPages::only(page);
        }
    }

    /// The pages from the anchor to `page`.
    fn extend_to(&mut self, page: usize) {
        let (a, b) = (self.anchor.min(page), self.anchor.max(page));
        self.selected = (a..=b).collect();
        self.cursor = page;
    }
}

impl State {
    /// Are the thumbnails showing: the sidebar, on Pages?
    pub(crate) fn pages_shown(&self) -> bool {
        self.sidebar_shown() && self.sidebar_tab() == SidebarTab::Pages
    }

    /// A press on page `page`'s thumbnail: selects as the keys held say (see the module's
    /// doc) and jumps there. Assistive technology's press is a plain click.
    pub(crate) fn press_thumbnail(&mut self, page: usize, tx: &mut Tx) {
        let mods = tx.mods();
        self.selected_pages.click(page, mods);
        self.jump_from_thumbnails(page, false, tx);
        tx.focus(LIST, false);
    }

    /// Jumps to page `page` from the thumbnails, as part of a run of key moves if `run` (see
    /// [`State::remember_tree_jump`]); the selected pages stay while the view stays there.
    fn jump_from_thumbnails(&mut self, page: usize, run: bool, tx: &mut Tx) {
        let go = |s: &mut State, tx: &mut Tx| s.go_to_page(page, tx);
        if run {
            self.remember_tree_jump(tx, go)
        } else {
            self.remember_jump(tx, go)
        }
        self.selected_pages.on = self.page;
        self.selected_pages.landed = self.here();
    }

    /// The reader is on page `page`: a single selection follows it there from another page, or
    /// once the view leaves where a thumbnail's jump landed, but not while it's still there.
    /// True if the selected pages changed.
    pub(crate) fn follow_page(&mut self, page: usize) -> bool {
        let moved = page != self.selected_pages.on;
        self.selected_pages.on = page;
        let left_landing = match self.selected_pages.landed {
            Some(landed) if self.here().is_some_and(|here| same_place(landed, here)) => return false,
            // The page jumped to may not be the one the view says the reader is on.
            Some(_) => {
                self.selected_pages.landed = None;
                true
            }
            None => false,
        };
        let sel = &self.selected_pages;
        if !(moved || left_landing) || sel.is_several() || sel.contains(page) {
            return false;
        }
        self.selected_pages = SelectedPages::only(page);
        true
    }

    /// A key in the thumbnails' list, which has the focus. True if the list used it; the rest go
    /// on to the window's keys.
    pub(crate) fn pages_key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        let n = self.page_count();
        if n == 0 {
            return false;
        }
        if e.is_command('a') {
            self.selected_pages.select_all(n);
            return true;
        }
        let plain = !e.mods.alt && !e.mods.primary();
        let cols = self.thumbs_in_view.cols.max(1) as isize;
        let step = match e.key {
            // Esc closes the comment card before it does anything else.
            Key::Escape if e.mods == Mods::default() && self.card.is_some() => {
                self.close_card();
                return true;
            }
            Key::Escape if e.mods == Mods::default() => {
                if !self.clear_selected_pages() {
                    tx.blur();
                }
                return true;
            }
            Key::Delete | Key::Backspace if e.mods == Mods::default() => {
                self.delete_pages(self.pages_to_act_on(), tx);
                return true;
            }
            Key::Left if plain => -1,
            Key::Right if plain => 1,
            Key::Up if plain => -cols,
            Key::Down if plain => cols,
            _ => return false,
        };
        let to = self.selected_pages.cursor as isize + step;
        if !(0..n as isize).contains(&to) {
            return true;
        }
        let to = to as usize;
        if e.mods.shift {
            self.selected_pages.extend_to(to);
        } else {
            self.selected_pages = SelectedPages::only(to);
        }
        tx.scroll_into_view_in(SCROLL, row_key(cols as usize, to / cols as usize));
        self.jump_from_thumbnails(to, true, tx);
        true
    }

    /// A right-click on page `page`'s thumbnail, at window point `at`: opens its context menu.
    pub(crate) fn open_thumb_menu(&mut self, page: usize, at: PointerPress) {
        self.thumb_menu = Some(ThumbMenu { page, at });
    }

    /// The pages the open context menu acts on: the selection if its thumbnail is in it, else
    /// its page alone.
    pub(crate) fn thumb_menu_pages(&self) -> Vec<usize> {
        match self.thumb_menu {
            Some(m) if self.selected_pages.contains(m.page) => self.selected_pages.pages(),
            Some(m) => vec![m.page],
            None => Vec::new(),
        }
    }

    /// Esc on several selected pages: leaves just the page the reader is on. True if there
    /// were several.
    pub(crate) fn clear_selected_pages(&mut self) -> bool {
        let several = self.selected_pages.is_several();
        if several {
            self.selected_pages = SelectedPages::only(self.page);
        }
        several
    }
}

/// The square box a page's image fits in, in points.
pub(crate) const THUMB: f32 = 120.0;
/// Room around the image inside its cell, where the selected pages' highlight shows.
pub(crate) const CELL_PAD: f32 = 8.0;
/// Between the image and the page number under it.
pub(crate) const NUMBER_GAP: f32 = space::S1;
/// The page number's line under the image.
pub(crate) const NUMBER_H: f32 = 16.0;
/// A cell: the box, the number below it, and the room around them.
pub(crate) const CELL_W: f32 = THUMB + 2.0 * CELL_PAD;
pub(crate) const CELL_H: f32 = CELL_PAD + THUMB + NUMBER_GAP + NUMBER_H + CELL_PAD / 2.0;
/// Between cells, both ways.
pub(crate) const CELL_GAP: f32 = 8.0;
/// A row of the grid: its cells and the gap under them.
pub(crate) const ROW_H: f32 = CELL_H + CELL_GAP;

/// The key of row `r` of the grid in `cols` columns. The columns are in it so that a grid
/// that changes its columns but not its row count has new rows, which report themselves in view
/// again (see [`ThumbsInView`]).
pub(crate) fn row_key(cols: usize, r: usize) -> String {
    format!("thumbrow{cols}-{r}")
}

/// How many columns of cells fit `width` points (at least one).
pub(crate) fn columns(width: f32) -> usize {
    (((width + CELL_GAP) / (CELL_W + CELL_GAP)).floor() as usize).max(1)
}

/// Thumbnail points per page point for a page `size` points big: its image fits the square box.
pub(crate) fn thumb_scale(size: [f32; 2]) -> f32 {
    THUMB / size[0].max(size[1]).max(1.0)
}

/// The size a page `size` points big shows at in its thumbnail.
pub(crate) fn thumb_size(size: [f32; 2]) -> [f32; 2] {
    size.map(|side| side * thumb_scale(size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_column_up_to_280_points_and_one_more_for_each_cell_that_fits() {
        // The room in a sidebar 280 and 300 points wide (less its padding and grip).
        assert_eq!(columns(270.0), 1);
        assert_eq!(columns(290.0), 2);
        assert_eq!(columns(630.0), 4);
        assert_eq!(columns(10.0), 1, "never none");
    }

    #[test]
    fn thumbnails_in_view_come_first_then_a_row_below_then_above() {
        let view = ThumbsInView { rows: 2..4, cols: 2 };
        assert_eq!(view.wanted(20), [4, 5, 6, 7, 8, 9, 2, 3]);
        assert_eq!(view.wanted(7), [4, 5, 6, 2, 3], "no further than the last page");
        assert_eq!(view.kept(), 0..12);
    }

    #[test]
    fn a_thumbnail_fits_the_box_keeping_the_pages_shape() {
        assert_eq!(thumb_size([612.0, 792.0]).map(f32::round), [93.0, 120.0]);
        assert_eq!(thumb_size([792.0, 612.0]).map(f32::round), [120.0, 93.0]);
    }
}
