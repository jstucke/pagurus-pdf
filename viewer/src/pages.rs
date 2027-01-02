//! The sidebar's Pages tab: a thumbnail (see the glossary) for every page, in a grid that flows
//! from one centered column into more as the sidebar widens.
//!
//! The thumbnails are one focus stop, which a click on one focuses. It keeps the keys it uses
//! until Esc leaves it (after closing a comment card, then leaving one page of several selected):
//! the arrows move the selection, jumping to its page, Shift+arrows extend it, Ctrl+Shift+arrows reorder the selected
//! pages (gathering a scattered selection into one block in its original relative order before
//! stepping it by one slot or row), Ctrl+A selects every page, and Delete or Backspace deletes
//! the selected pages; the rest go on to the window. Dragging a thumbnail moves the selection (if
//! it's in it, else just that page) to the drop slot inside the thumbnail list, showing an
//! insertion indicator between thumbnails; releasing outside the list does nothing.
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

use rune::drag_out::DRAG_THRESHOLD;
use rune::tok::space;
use rune::{Drag, Key, KeyEvent, Mods, Phase, PointerButton, PointerPress, Tx};

use crate::comments::MenuFrom;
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

/// Where a thumbnail drag would drop its pages: before `slot` (`0..=page_count`), drawn on
/// `row` (the hovered row in both single-column and multi-column layouts; in one column the bar
/// sits at `row`'s top edge when `slot == row` and in its bottom gap when `slot == row + 1`, and
/// in several columns at column edge `col`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DropTarget {
    pub(crate) slot: usize,
    pub(crate) row: usize,
    pub(crate) col: usize,
}

/// Where a pointer gesture that started on a thumbnail has got to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ThumbGesture {
    /// Pressed on thumbnail `page`, not moved past Rune's drag threshold yet.
    Pressed { page: usize },
    /// Dragging `moving` (the selection if the pressed thumbnail was in it, else just that
    /// thumbnail); `target` is `None` while the pointer is outside the thumbnail viewport.
    Dragging { moving: Vec<usize>, target: Option<DropTarget> },
    /// Moved past the drag threshold when reordering isn't possible (e.g. every page is selected
    /// or the document has one page): shows no indicator and suppresses the click on release.
    Ignored,
    /// Released inside the thumbnail, which Rune presses next: that press does nothing, as the
    /// release already handled the click or drop. Cleared each frame in `poll` so a boundary
    /// mismatch can never linger.
    Released,
}

/// The pages selected among the thumbnails (not to be confused with the selection of text).
#[derive(Clone, Debug, Default)]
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

    /// The pages moved: remaps the selected pages, anchor, and cursor to their new indices.
    pub(crate) fn remap(&mut self, moved: &dyn Fn(usize) -> Option<usize>, fallback: usize) {
        self.selected = self.selected.iter().filter_map(|&p| moved(p)).collect();
        if self.selected.is_empty() {
            self.selected.insert(fallback);
        }
        let first = *self.selected.first().unwrap();
        self.anchor = moved(self.anchor).unwrap_or(first);
        self.cursor = moved(self.cursor).unwrap_or(first);
    }
}

impl State {
    /// Are the thumbnails showing: the sidebar, on Pages?
    pub(crate) fn pages_shown(&self) -> bool {
        self.sidebar_shown() && self.sidebar_tab() == SidebarTab::Pages
    }

    /// Clears transient sidebar interaction state: the thumbnails', the attached files' and the
    /// comment list's context menus, the switcher's dropdown menu and the thumbnails' pointer
    /// gesture.
    pub(crate) fn clear_sidebar_transient(&mut self) {
        self.overlays.thumb_menu = None;
        self.overlays.file_menu = None;
        if self.overlays.comment_menu.is_some_and(|m| m.from == MenuFrom::List) {
            self.overlays.comment_menu = None;
        }
        self.overlays.sidebar_menu = false;
        self.per_doc.thumb_gesture = None;
        self.per_doc.file_drop = None;
        self.per_doc.signature_list.forget_click();
    }

    /// Drops any leftover `ThumbGesture::Released` marker after a frame's press queue has drained.
    pub(crate) fn clear_released_thumb_gesture(&mut self) {
        if matches!(self.per_doc.thumb_gesture, Some(ThumbGesture::Released)) {
            self.per_doc.thumb_gesture = None;
        }
    }

    /// Pages `moving`, dragged by page `page`'s thumbnail, dropped where they make `new_order`:
    /// they're the selected ones then if `page` wasn't.
    fn drop_pages(&mut self, page: usize, moving: Vec<usize>, new_order: Vec<usize>, tx: &mut Tx) {
        let again = (moving.clone(), new_order.clone());
        if self.asks_to_repair(move |s, tx| s.drop_pages(page, again.0, again.1, tx)) {
            return;
        }
        let prev_sel = (!self.per_doc.selected_pages.contains(page)).then(|| {
            let prev = self.per_doc.selected_pages.clone();
            self.per_doc.selected_pages = SelectedPages::of(&moving, self.per_doc.page);
            prev
        });
        if !self.reorder_pages(new_order, tx)
            && let Some(prev) = prev_sel
        {
            self.per_doc.selected_pages = prev;
        }
    }

    /// A press on page `page`'s thumbnail from `on_press`: from assistive technology, or
    /// right after a pointer release that [`State::on_thumb_drag`] has already handled.
    pub(crate) fn on_thumb_press(&mut self, page: usize, tx: &mut Tx) {
        if matches!(self.per_doc.thumb_gesture, Some(ThumbGesture::Released)) {
            self.per_doc.thumb_gesture = None;
            return;
        }
        // Only a pointer press has a point; assistive technology's is a plain click, whatever keys
        // are held.
        let mods = if tx.press_point().is_some() { tx.mods() } else { Mods::default() };
        self.press_thumbnail(page, mods, tx);
    }

    /// A pointer gesture on page `page`'s thumbnail: a short primary press clicks it; moving past
    /// Rune's drag threshold drags the selection (if `page` is in it, else `page` alone) to
    /// reorder. Releasing outside the thumbnail viewport cancels the drop.
    pub(crate) fn on_thumb_drag(&mut self, page: usize, d: &mut Drag, tx: &mut Tx) {
        if tx.button() != PointerButton::Primary {
            return;
        }
        let [wx, wy] = d.window_point();
        let in_view = self.in_thumb_viewport(wx, wy);
        let inside = (0.0..=d.w).contains(&d.x) && (0.0..=d.h).contains(&d.y) && in_view;
        match d.phase {
            Phase::Down => {
                self.per_doc.thumb_gesture = Some(ThumbGesture::Pressed { page });
            }
            Phase::Move => match self.per_doc.thumb_gesture.clone() {
                Some(ThumbGesture::Pressed { page }) => {
                    if d.dx.hypot(d.dy) < DRAG_THRESHOLD {
                        return;
                    }
                    let moving = if self.per_doc.selected_pages.contains(page) {
                        self.per_doc.selected_pages.pages()
                    } else {
                        vec![page]
                    };
                    if self.page_edits_blocked().is_some() || moving.len() >= self.page_count() {
                        self.per_doc.thumb_gesture = Some(ThumbGesture::Ignored);
                        return;
                    }
                    let target = in_view.then(|| self.drop_target_at(wx, wy));
                    tx.instant();
                    self.per_doc.thumb_gesture = Some(ThumbGesture::Dragging { moving, target });
                }
                Some(ThumbGesture::Dragging { moving, target: prev }) => {
                    let target = in_view.then(|| self.drop_target_at(wx, wy));
                    if target != prev {
                        tx.instant();
                        self.per_doc.thumb_gesture = Some(ThumbGesture::Dragging { moving, target });
                    }
                }
                _ => {}
            },
            Phase::Up => {
                let gesture = self.per_doc.thumb_gesture.take();
                let released = inside && !d.cancelled();
                match gesture {
                    Some(ThumbGesture::Pressed { page }) if released => self.press_thumbnail(page, tx.mods(), tx),
                    // Commit the last shown target (always `None` when outside the viewport).
                    Some(ThumbGesture::Dragging { moving, target: Some(target) }) if !d.cancelled() => {
                        if let Some(new_order) = reorder_to_slot(self.page_count(), &moving, target.slot) {
                            self.drop_pages(page, moving, new_order, tx);
                            self.focus_list(LIST, false, tx);
                        }
                    }
                    _ => {}
                }
                // Set after any rebuild (which clears `thumb_gesture`) so Rune's queued press
                // right behind this release is still consumed.
                if released {
                    self.per_doc.thumb_gesture = Some(ThumbGesture::Released);
                }
            }
        }
    }

    /// The active thumbnail drag's moving pages and current drop target (if the pointer is over
    /// the thumbnail viewport).
    pub(crate) fn thumb_drag(&self) -> Option<(&[usize], Option<DropTarget>)> {
        match &self.per_doc.thumb_gesture {
            Some(ThumbGesture::Dragging { moving, target }) => Some((moving, *target)),
            _ => None,
        }
    }

    /// Is window point `(wx, wy)` inside the thumbnail scroll viewport?
    fn in_thumb_viewport(&self, wx: f32, wy: f32) -> bool {
        let [vx, vy, vw, vh] = self.thumb_viewport;
        vw > 0.0 && (vx..=vx + vw).contains(&wx) && (vy..=vy + vh).contains(&wy)
    }

    /// The drop target under window point `(wx, wy)` in the Pages thumbnail grid.
    pub(crate) fn drop_target_at(&self, wx: f32, wy: f32) -> DropTarget {
        let [vx, vy, vw, _] = self.thumb_viewport;
        let [_, sy] = self.thumb_scroll.get();
        let cols = self.thumbs_in_view.cols.max(1);
        drop_target(wx - vx, wy - vy + sy, vw, cols, self.page_count())
    }

    /// A press on page `page`'s thumbnail: selects as the keys held say (see the module's
    /// doc) and jumps there. Assistive technology's press is a plain click.
    pub(crate) fn press_thumbnail(&mut self, page: usize, mods: Mods, tx: &mut Tx) {
        self.per_doc.selected_pages.click(page, mods);
        self.jump_from_thumbnails(page, false, tx);
        self.focus_list(LIST, false, tx);
    }

    /// Jumps to page `page` from the thumbnails, as part of a run of key moves if `run` (see
    /// [`State::remember_tree_jump`]); the selected pages stay while the view stays there.
    pub(crate) fn jump_from_thumbnails(&mut self, page: usize, run: bool, tx: &mut Tx) {
        let go = |s: &mut State, tx: &mut Tx| s.go_to_page(page, tx);
        if run {
            self.remember_tree_jump(tx, go)
        } else {
            self.remember_jump(tx, go)
        }
        self.per_doc.selected_pages.on = self.per_doc.page;
        self.per_doc.selected_pages.landed = self.here();
    }

    /// The reader is on page `page`: a single selection follows it there from another page, or
    /// once the view leaves where a thumbnail's jump landed, but not while it's still there.
    /// True if the selected pages changed.
    pub(crate) fn follow_page(&mut self, page: usize) -> bool {
        let moved = page != self.per_doc.selected_pages.on;
        self.per_doc.selected_pages.on = page;
        let left_landing = match self.per_doc.selected_pages.landed {
            Some(landed) if self.here().is_some_and(|here| same_place(landed, here)) => return false,
            // The page jumped to may not be the one the view says the reader is on.
            Some(_) => {
                self.per_doc.selected_pages.landed = None;
                true
            }
            None => false,
        };
        let sel = &self.per_doc.selected_pages;
        if !(moved || left_landing) || sel.is_several() || sel.contains(page) {
            return false;
        }
        self.per_doc.selected_pages = SelectedPages::only(page);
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
            self.per_doc.selected_pages.select_all(n);
            return true;
        }
        let leave = |s: &mut State, tx: &mut Tx| {
            if !s.clear_selected_pages() {
                tx.blur();
            }
        };
        if self.escape_in_list(e, tx, leave) {
            return true;
        }
        let plain = !e.mods.alt && !e.mods.primary();
        let reorder = e.mods.primary() && e.mods.shift && !e.mods.alt;
        let cols = self.thumbs_in_view.cols.max(1) as isize;
        let step = match e.key {
            Key::Delete | Key::Backspace if e.mods == Mods::default() => {
                self.delete_pages(self.pages_to_act_on(), tx);
                return true;
            }
            Key::Left if plain || reorder => -1,
            Key::Right if plain || reorder => 1,
            Key::Up if plain || reorder => -cols,
            Key::Down if plain || reorder => cols,
            _ => return false,
        };
        if reorder {
            self.reorder_pages_by(step, tx);
            return true;
        }
        let to = self.per_doc.selected_pages.cursor as isize + step;
        if !(0..n as isize).contains(&to) {
            return true;
        }
        let to = to as usize;
        if e.mods.shift {
            self.per_doc.selected_pages.extend_to(to);
        } else {
            self.per_doc.selected_pages = SelectedPages::only(to);
        }
        tx.scroll_into_view_in(SCROLL, row_key(cols as usize, to / cols as usize));
        self.jump_from_thumbnails(to, true, tx);
        true
    }

    /// A right-click on page `page`'s thumbnail, at window point `at`: opens its context menu.
    pub(crate) fn open_thumb_menu(&mut self, page: usize, at: PointerPress) {
        self.per_doc.thumb_gesture = None;
        // The menu doesn't open over "Repair file?", nor late, after it.
        if self.typing_asks_to_repair(State::commit_card_text) {
            return;
        }
        self.overlays.thumb_menu = Some(ThumbMenu { page, at });
    }

    /// The pages the open context menu acts on: the selection if its thumbnail is in it, else
    /// its page alone.
    pub(crate) fn thumb_menu_pages(&self) -> Vec<usize> {
        match self.overlays.thumb_menu {
            Some(m) if self.per_doc.selected_pages.contains(m.page) => self.per_doc.selected_pages.pages(),
            Some(m) => vec![m.page],
            None => Vec::new(),
        }
    }

    /// Moves the selected pages by `step` slots (`-1`, `1`, `-cols`, or `cols`) as one undoable
    /// edit, if the document allows page edits and the pages can move that way.
    fn reorder_pages_by(&mut self, step: isize, tx: &mut Tx) {
        if self.page_edits_blocked().is_some() {
            return;
        }
        let cols = self.thumbs_in_view.cols.max(1);
        let moving = self.pages_to_act_on();
        if let Some(new_order) = reorder_by_step(self.page_count(), &moving, step, cols) {
            self.reorder_pages(new_order, tx);
        }
    }

    /// Esc on several selected pages: leaves just the page the reader is on. True if there
    /// were several.
    pub(crate) fn clear_selected_pages(&mut self) -> bool {
        let several = self.per_doc.selected_pages.is_several();
        if several {
            self.per_doc.selected_pages = SelectedPages::only(self.per_doc.page);
        }
        several
    }
}

/// Splices the pages in `moving` (in ascending order) at offset `before` among the remaining
/// pages of `0..n`. Returns `None` if the resulting order is unchanged.
fn splice_order(n: usize, moving: &BTreeSet<usize>, before: usize) -> Option<Vec<usize>> {
    let rest: Vec<usize> = (0..n).filter(|p| !moving.contains(p)).collect();
    let before = before.min(rest.len());
    let mut new_order = Vec::with_capacity(n);
    new_order.extend_from_slice(&rest[..before]);
    new_order.extend(moving.iter().copied());
    new_order.extend_from_slice(&rest[before..]);
    (!new_order.iter().enumerate().all(|(i, &p)| i == p)).then_some(new_order)
}

/// The new page order when `moving` (pages of `n`) moves by `step` (`-1`, `1`, `-cols`, or `cols`
/// in a `cols`-column grid), keeping its original relative order. None if it can't move further
/// that way or wouldn't change the order.
pub(crate) fn reorder_by_step(n: usize, moving: &[usize], step: isize, cols: usize) -> Option<Vec<usize>> {
    if moving.is_empty() || moving.len() >= n || step == 0 {
        return None;
    }
    let cols = cols.max(1);
    let set: BTreeSet<usize> = moving.iter().copied().collect();
    let first = *set.first()?;
    let last = *set.last()?;
    if step.unsigned_abs() > 1 {
        if step < 0 && last < cols {
            return None;
        }
        if step > 0 && first / cols >= (n - 1) / cols {
            return None;
        }
    }
    let before = if step < 0 {
        let before_first = (0..first).filter(|p| !set.contains(p)).count();
        before_first.saturating_sub(step.unsigned_abs())
    } else {
        let before_last = (0..last).filter(|p| !set.contains(p)).count();
        before_last + step as usize
    };
    splice_order(n, &set, before)
}

/// The new page order when `moving` (pages of `n`) is placed before `slot` (`0..=n`), keeping its
/// original relative order. None if the order wouldn't change.
pub(crate) fn reorder_to_slot(n: usize, moving: &[usize], slot: usize) -> Option<Vec<usize>> {
    if moving.is_empty() || moving.len() >= n {
        return None;
    }
    let slot = slot.min(n);
    let set: BTreeSet<usize> = moving.iter().copied().collect();
    let before = (0..slot).filter(|p| !set.contains(p)).count();
    splice_order(n, &set, before)
}

/// Total width of a `cols`-column thumbnail grid, in points.
pub(crate) fn grid_width(cols: usize) -> f32 {
    cols.max(1) as f32 * (CELL_W + CELL_GAP) - CELL_GAP
}

/// The drop target under content point `(cx, cy)` inside a `width`-point-wide thumbnail grid of
/// `cols` columns and `n` pages.
pub(crate) fn drop_target(cx: f32, cy: f32, width: f32, cols: usize, n: usize) -> DropTarget {
    if n == 0 || cy < 0.0 {
        return DropTarget { slot: 0, row: 0, col: 0 };
    }
    let cols = cols.max(1);
    if cols == 1 {
        let r = (cy / ROW_H).floor() as usize;
        if r >= n {
            return DropTarget { slot: n, row: n - 1, col: 0 };
        }
        let slot = if cy - r as f32 * ROW_H < CELL_H / 2.0 { r } else { r + 1 };
        return DropTarget { slot, row: r, col: 0 };
    }
    let rows_n = n.div_ceil(cols);
    let r = (cy / ROW_H).floor() as usize;
    if r >= rows_n {
        let last_row = rows_n - 1;
        return DropTarget { slot: n, row: last_row, col: n - last_row * cols };
    }
    let row_start = r * cols;
    let row_len = (n - row_start).min(cols);
    let grid_left = ((width - grid_width(cols)) / 2.0).max(0.0);
    let mut col = 0;
    for c in 0..row_len {
        if cx >= grid_left + c as f32 * (CELL_W + CELL_GAP) + CELL_W / 2.0 {
            col = c + 1;
        }
    }
    DropTarget { slot: row_start + col, row: r, col }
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
