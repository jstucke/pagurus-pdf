//! Text marks (see the glossary) made from the selection: a highlight, an underline, a squiggly
//! underline or a strike-out, in one of five colors.
//!
//! The toolbar's Mark button makes the last kind in the last color (Highlight and yellow until
//! the reader picks others, for the session), its tooltip naming them ("Underline in green").
//! Mark options beside it opens the Mark menu: the four kinds, which mark the selection and
//! become the kind Mark makes, and the five colors, which choose the color (the menu stays
//! open). It opens without a selection too, a kind then only choosing, so the kind and color
//! can be set before selecting and Mark is one press after it. The same menu opens on a
//! right-click inside the selection, comments under it included; a right-click elsewhere does
//! nothing. Ctrl+H highlights in the current color.
//!
//! A mark covers exactly the selected words, a quad per line, and one across pages is a mark on
//! each page, made as one edit (one undo step; see `edit`). After it the selection clears, and
//! only the marked pages and their thumbnails are drawn again. The mark's author is the OS
//! account's real name, else its login name; its time is now, in the local time zone.
//!
//! Like a copy, a mark over pages whose text isn't extracted yet (a select-all on a long
//! document) waits for it, and is made from `poll` once it's there; a new selection meanwhile
//! drops it.
//!
//! Without a selection the Mark button is disabled, and the Mark menu opened by a right-click
//! closes when its selection goes. A document whose restrictions forbid
//! comments takes no mark: the buttons and the menu's entries are disabled, saying why
//! ([`State::comment_edits_blocked`]), and Ctrl+H does nothing.

use std::time::SystemTime;

use pdfcore::{Color, Edit, EditRestrictions, LocalTime, Point, TextMark, TextMarkKind};
use rune::{PointerPress, Tx};

use crate::selection::{Selection, page_range};
use crate::state::State;

/// A color of the palette text marks are made in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Swatch {
    /// The color new marks start in.
    Yellow,
    /// Green.
    Green,
    /// Blue.
    Blue,
    /// Pink.
    Pink,
    /// Red.
    Red,
}

impl Swatch {
    /// The palette, in the order the Mark menu offers it.
    pub(crate) const ALL: [Swatch; 5] = [Swatch::Yellow, Swatch::Green, Swatch::Blue, Swatch::Pink, Swatch::Red];

    /// Its name, as the menu and assistive technology say it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Swatch::Yellow => "Yellow",
            Swatch::Green => "Green",
            Swatch::Blue => "Blue",
            Swatch::Pink => "Pink",
            Swatch::Red => "Red",
        }
    }

    /// The color written as a mark's `/C`.
    pub(crate) fn color(self) -> Color {
        let (r, g, b) = match self {
            Swatch::Yellow => (255, 230, 0),
            Swatch::Green => (100, 220, 90),
            Swatch::Blue => (80, 170, 255),
            Swatch::Pink => (255, 120, 200),
            Swatch::Red => (235, 50, 50),
        };
        Color { r, g, b }
    }
}

/// A kind of text mark's name, as the menu and the Mark button's tooltip say it.
pub(crate) fn kind_name(kind: TextMarkKind) -> &'static str {
    match kind {
        TextMarkKind::Highlight => "Highlight",
        TextMarkKind::Underline => "Underline",
        TextMarkKind::Squiggly => "Squiggly",
        TextMarkKind::StrikeOut => "Strike-out",
    }
}

/// Where the Mark menu is open.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum MarkMenu {
    /// Under the toolbar's Mark options button.
    Toolbar,
    /// Where a right-click inside the selection landed, in window points.
    At(PointerPress),
}

/// A mark that waits for the text of the pages it covers: the selection it marks, and how.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PendingMark {
    /// The selection it marks; another one drops it.
    pub(crate) sel: Selection,
    /// The kind of mark, as asked for.
    pub(crate) kind: TextMarkKind,
    /// Its color, as current when it was asked for.
    pub(crate) swatch: Swatch,
}

/// Is point `p` inside quad `q` (corners in order around it, either way)?
fn in_quad(q: &[Point; 4], p: Point) -> bool {
    let sides = (0..4).map(|i| (q[(i + 1) % 4] - q[i]).cross(p - q[i]));
    let (mut pos, mut neg) = (false, false);
    for c in sides {
        pos |= c > 0.0;
        neg |= c < 0.0;
    }
    !(pos && neg)
}

/// Why comments can't change on an encrypted document.
const ENCRYPTED: &str = "Can't add comments to an encrypted PDF yet";
/// Why they can't on a document whose certifying signature forbids comments.
const SIGNED: &str = "The document's signature doesn't allow comments";

/// Who makes comments here: the OS account's real name (its first field, as Unix keeps more in
/// it after commas), else its login name; None if neither is known.
pub(crate) fn os_author() -> Option<String> {
    let real = whoami::realname().ok().map(|n| n.split(',').next().unwrap_or_default().trim().to_string());
    real.filter(|n| !n.is_empty()).or_else(|| whoami::username().ok().filter(|n| !n.trim().is_empty()))
}

/// Now, in the local time zone (UTC if it can't be found).
pub(crate) fn now() -> LocalTime {
    let time = SystemTime::now();
    let offset = jiff::Timestamp::try_from(time).map_or(0, |t| jiff::tz::TimeZone::system().to_offset(t).seconds());
    LocalTime { time, utc_offset_minutes: offset / 60 }
}

impl State {
    /// Why the open document's comments can't change; `None` if they can.
    pub(crate) fn comment_edits_blocked(&self) -> Option<&'static str> {
        if self.doc.as_ref().is_some_and(|d| d.unsupported_form.is_some()) {
            return Some(crate::form::UNSUPPORTED_BLOCKED);
        }
        self.edits_blocked(EditRestrictions::can_edit_comments, ENCRYPTED, SIGNED, crate::form::COMMENTS_BLOCKED)
    }

    /// Can the selection be marked: is there one, on a document that takes comments?
    pub(crate) fn can_mark(&self) -> bool {
        self.sel.is_some_and(|s| !s.is_empty()) && self.comment_edits_blocked().is_none()
    }

    /// The Mark button's tooltip: what it makes ("Underline in green").
    pub(crate) fn mark_tooltip(&self) -> String {
        format!("{} in {}", kind_name(self.mark_kind), self.mark_swatch.name().to_lowercase())
    }

    /// Ctrl+H: highlights the selection in the current color.
    pub(crate) fn highlight(&mut self, tx: &mut Tx) {
        self.mark(TextMarkKind::Highlight, tx);
    }

    /// The Mark button: marks the selection with the last kind, in the current color.
    pub(crate) fn mark_again(&mut self, tx: &mut Tx) {
        self.mark(self.mark_kind, tx);
    }

    /// A kind picked in the Mark menu: closes it, makes it the kind the Mark button makes, and
    /// marks the selection with it, if there's one.
    pub(crate) fn choose_mark_kind(&mut self, kind: TextMarkKind, tx: &mut Tx) {
        self.mark_menu = None;
        if self.comment_edits_blocked().is_some() {
            return;
        }
        self.mark_kind = kind;
        self.mark(kind, tx);
    }

    /// Closes the Mark menu a right-click opened if the selection it was for is gone (a mark or
    /// an edit cleared it); the toolbar's stays, as it chooses without one. True if it did.
    pub(crate) fn close_stale_mark_menu(&mut self) -> bool {
        let stale = matches!(self.mark_menu, Some(MarkMenu::At(_))) && self.sel.is_none_or(|s| s.is_empty());
        if stale {
            self.mark_menu = None;
        }
        stale
    }

    /// A color picked in the Mark menu: the color of the marks to come. The menu stays open.
    pub(crate) fn choose_mark_color(&mut self, swatch: Swatch) {
        if self.comment_edits_blocked().is_none() {
            self.mark_swatch = swatch;
        }
    }

    /// A right-click at doc point (`x`, `y`), window point `at`: opens the Mark menu there if
    /// it's inside the selection, else the menu of a comment there (see `comments`).
    pub(crate) fn open_menu_at(&mut self, x: f32, y: f32, at: PointerPress, tx: &mut Tx) {
        if self.hit(x, y).is_some_and(|(page, p)| self.selection_contains(page, p)) {
            self.mark_menu = Some(MarkMenu::At(at));
        } else {
            self.open_comment_menu_at(x, y, at, tx);
        }
    }

    /// Is page point `p` of page `page` on the selection, as it's drawn (a quad per line)?
    fn selection_contains(&self, page: usize, p: Point) -> bool {
        let (Some(sel), Some(text)) = (self.sel.filter(|s| !s.is_empty()), self.page_text(page)) else {
            return false;
        };
        let (a, b) = sel.ordered();
        (a.page..=b.page).contains(&page)
            && text.quads(page_range(page, a, b, text.len())).iter().any(|q| in_quad(q, p))
    }

    /// Marks the selection with a mark of `kind` in the current color, now if every selected
    /// page's text is there, else once it is (see the module's doc). Nothing without a selection
    /// or on a read-only document.
    fn mark(&mut self, kind: TextMarkKind, tx: &mut Tx) {
        let Some(sel) = self.sel.filter(|_| self.can_mark()) else { return };
        let pending = PendingMark { sel, kind, swatch: self.mark_swatch };
        if self.missing_text().is_empty() {
            self.mark_now(pending, tx);
        } else {
            self.mark_pending = Some(pending);
            self.submitted.clear();
        }
    }

    /// From `poll`: makes the mark that waits for text once the text is there, or drops it if
    /// the selection changed. True if either happened.
    pub(crate) fn poll_mark(&mut self, tx: &mut Tx) -> bool {
        let Some(waiting) = self.mark_pending else { return false };
        if self.sel != Some(waiting.sel) {
            self.mark_pending = None;
        } else if self.missing_text().is_empty() {
            self.mark_now(waiting, tx);
        } else {
            return false;
        }
        true
    }

    /// Makes mark `mark` on every page of its selection whose text is there, as one edit, and
    /// clears the selection.
    fn mark_now(&mut self, mark: PendingMark, tx: &mut Tx) {
        self.mark_pending = None;
        let Some(doc) = &self.doc else { return };
        let sel = mark.sel;
        let (a, b) = sel.ordered();
        let pages: Vec<_> = (a.page..=b.page)
            .filter_map(|page| {
                let text = doc.pages.get(page)?.text.as_ref()?;
                let quads = text.mark_quads(page_range(page, a, b, text.len()));
                (!quads.is_empty()).then_some((page, quads))
            })
            .collect();
        if pages.is_empty() {
            return;
        }
        let mark =
            TextMark { kind: mark.kind, color: mark.swatch.color(), author: self.author.clone(), time: now(), pages };
        if self.edit(Edit::AddTextMark(mark), tx) {
            self.sel = None;
        }
    }
}
