//! The signature list (see the glossary: Signature, Document timestamp) on the sidebar's
//! Signatures tab: the open document's signatures and document timestamps, oldest first, each
//! checked (see `pdfcore::Signature`); then its empty signature fields (see `empty_fields`), in
//! the order of its form.
//!
//! The check runs in the background (see `worker`) as a document opens, against its bytes as
//! opened, and again after each save, against the bytes saved: the file on disk is what the
//! reader now has. Edits not saved yet change nothing. As the reader trusts another certificate, or
//! one no longer (see `settings_dialog` and `trust_signer`), the same bytes are checked again. Until the check is done the tab says so;
//! an older check's result, of another document or from before the last save, is dropped.
//!
//! Choosing a row (a click on it, or a key) selects it, and the selected row shows its details:
//! one at a time, so the narrow sidebar has room for them; an empty field's, a "Sign…" button.
//! Enter or a double-click jumps to the signature's spot on its page, where it has a visible one
//! (none in the form view), as the comment list does, a run of such jumps being one place in the
//! history; a double-click on an empty field's row too, but Enter signs in it. The spot is where
//! its field is in the document as it is now: read, without a check, as it opens and after every
//! edit (see `edit`), so a page moved, turned or deleted since the check is followed. Empty
//! fields are read with the spots, so their rows show whatever the check has to say.
//!
//! A row that expands moves the rows under it, and the one that closes for it those above, so the
//! second click of a double-click may fall on another row, a button or under the rows:
//! it belongs to the row the first one was on all the same (see [`State::second_click_of`]).
//!
//! The details of an intact signature whose signer isn't verified end with "Trust this
//! certificate…", if that would verify them (see `trust_signer`).
//!
//! The list is one focus stop, as the comment list, but for the selected row's button, which Tab
//! reaches after it: a click on a row or the button gives the list the keys; Up and
//! Down choose the previous or next row (from nothing, the first), Home and End the first and
//! last; Esc closes a comment card, else goes back to the document.
//!
//! Whether an intact signature's signer is verified depends on the reader's trusted certificates
//! (see `trusted`). Green check marks are for a signature that [`holds_up`] alone: intact, by a
//! verified signer, and with nothing changed after it (see [`Symbol`]).

use std::time::SystemTime;

use pdfcore::{
    BrokenReason, Bytes, ClockTime, Document, EmptySignatureField, LocalTime, Signature, SignatureKind,
    SignatureOutcome, SignatureSpot, SigningTime, TimeSource, TrustedThrough, Verification,
};
use rune::{Key, KeyEvent, Mods, PointerEvent, Tx};

use crate::sidebar::list_move;
use crate::state::State;
use crate::trusted;
use crate::worker::{SignatureCheck, SignaturesDone};

/// The list's key.
pub(crate) const LIST: &str = "signatures";
/// The key of the list's scroll viewport.
pub(crate) const SCROLL: &str = "signatures-scroll";

/// What a signature after which the document changed says, besides its results.
pub(crate) const CHANGED_AFTER: &str = "The document was changed after this signature.";

/// The symbol beside a statement about a signature: an icon in a color of its own (see
/// `view::signatures`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Symbol {
    /// A green check mark: the statement is good, and so is all there is to say of the signature
    /// (or in the bar, of them all).
    Good,
    /// A check mark in the text's color: the statement is good, something else isn't.
    Check,
    /// A caution sign: the reader should know, though nothing is broken.
    Caution,
    /// The signature is broken.
    Broken,
    /// A question mark: the signature can't be checked.
    Question,
}

/// One thing the app says about a signature, with the symbol beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Statement {
    pub(crate) text: String,
    pub(crate) symbol: Option<Symbol>,
}

impl Statement {
    pub(crate) fn new(text: impl Into<String>, symbol: Option<Symbol>) -> Statement {
        Statement { text: text.into(), symbol }
    }
}

/// `first`, then each of `statements`, in one line of text, for where no symbols show.
pub(crate) fn in_one_line(first: &str, statements: &[Statement]) -> String {
    statements.iter().fold(first.to_string(), |line, s| format!("{line} · {}", lowercase_first(&s.text)))
}

/// What an intact signature or document timestamp says about the content it signed.
fn unchanged(kind: SignatureKind) -> &'static str {
    match kind {
        SignatureKind::Signature => "Unchanged since signing",
        SignatureKind::DocumentTimestamp => "Unchanged since timestamping",
    }
}

/// What an intact signature or document timestamp says whose signer or service isn't verified.
pub(crate) fn not_verified(kind: SignatureKind) -> Statement {
    let text = match kind {
        SignatureKind::Signature => "Signer not verified",
        SignatureKind::DocumentTimestamp => "Service not verified",
    };
    Statement::new(text, Some(Symbol::Caution))
}

/// Does a trusted certificate verify the signer of `s`?
pub(crate) fn is_verified(s: &Signature) -> bool {
    matches!(s.verification, Some(Verification::Verified { .. }))
}

/// Is `s` good in every way: intact, by a verified signer, the document not changed after it?
pub(crate) fn holds_up(s: &Signature) -> bool {
    s.outcome == SignatureOutcome::Intact && is_verified(s) && !s.changed_after
}

/// A row of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowId {
    /// The checked signature or document timestamp at this place among them, oldest first.
    Signature(usize),
    /// The empty signature field at this place among them (see `empty_fields`).
    EmptyField(usize),
}

/// The key of row `id` in the list.
pub(crate) fn row_key(id: RowId) -> String {
    match id {
        RowId::Signature(i) => format!("signature{i}"),
        RowId::EmptyField(i) => format!("empty-field{i}"),
    }
}

/// One signature or document timestamp of the list.
pub(crate) struct Row {
    pub(crate) signature: Signature,
    /// What its row says.
    pub(crate) texts: RowTexts,
}

/// What the signature list knows of the open document's signatures.
#[derive(Default)]
pub(crate) enum CheckState {
    /// The check isn't done yet.
    #[default]
    Checking,
    /// It's done: the rows, oldest first.
    Done(Vec<Row>),
    /// It failed: the document didn't open for it, or reading its signatures failed.
    Failed,
}

/// The signature fields of a document as it is now, edits and all, read without a check.
#[derive(Default)]
pub(crate) struct SignatureFields {
    /// Where the signed ones are.
    signed: Vec<SignatureSpot>,
    /// The empty ones, in its form's order.
    empty: Vec<EmptySignatureField>,
}

impl SignatureFields {
    /// Those of `document`.
    pub(crate) fn read(document: &Document) -> SignatureFields {
        SignatureFields { signed: document.signature_spots(), empty: document.empty_signature_fields() }
    }
}

/// How long after a click on a row, in seconds, and how far from it, in points either way, a
/// second one makes it a double-click: Rune's slop, and its interval where the system has none.
const DOUBLE_CLICK_SECS: f64 = 0.5;
const CLICK_SLOP: f32 = 4.0;

/// A click on a row that a second one may make a double-click.
struct FirstClick {
    row: RowId,
    /// When, as [`State::now`].
    at: f64,
    /// Where, in window points.
    point: [f32; 2],
}

/// The open document's signatures and empty signature fields, as the Signatures tab lists them.
#[derive(Default)]
pub(crate) struct SignatureList {
    /// The number of the check it waits for or shows (see [`State::last_signature_check`]).
    check: u64,
    checked: CheckState,
    /// What it checked, to check it again; None if there's no signature in it.
    bytes: Option<Bytes>,
    /// The selected row, whose details show; None while none is.
    selected: Option<RowId>,
    /// The last click on a row, until another click.
    first_click: Option<FirstClick>,
    /// The document's signature fields.
    fields: SignatureFields,
    /// The reader closed the signature bar (see `signature_bar`) since opening the document.
    bar_closed: bool,
}

impl SignatureList {
    /// The list of a document that opens with signature fields `fields`, whose signatures are to be
    /// checked (see [`State::check_signatures`]).
    pub(crate) fn new(fields: SignatureFields) -> SignatureList {
        SignatureList { fields, ..SignatureList::default() }
    }

    /// What it knows.
    pub(crate) fn checked(&self) -> &CheckState {
        &self.checked
    }

    /// The signatures' rows, oldest first; none until the check is done.
    pub(crate) fn rows(&self) -> &[Row] {
        match &self.checked {
            CheckState::Done(rows) => rows,
            _ => &[],
        }
    }

    /// The empty signature fields, whose rows go after the signatures'.
    pub(crate) fn empty_fields(&self) -> &[EmptySignatureField] {
        &self.fields.empty
    }

    /// Every row, in order.
    pub(crate) fn row_ids(&self) -> impl Iterator<Item = RowId> + use<> {
        (0..self.rows().len()).map(RowId::Signature).chain((0..self.fields.empty.len()).map(RowId::EmptyField))
    }

    /// The selected row, if one is.
    pub(crate) fn selected(&self) -> Option<RowId> {
        self.selected
    }

    /// Does the document have a signature or document timestamp, as found without a check?
    pub(crate) fn has_spots(&self) -> bool {
        !self.fields.signed.is_empty()
    }

    /// Did the reader close the signature bar since opening the document?
    pub(crate) fn bar_closed(&self) -> bool {
        self.bar_closed
    }

    /// The reader closed the signature bar: it stays closed until the document is opened again.
    pub(crate) fn close_bar(&mut self) {
        self.bar_closed = true;
    }

    /// Forgets the last click on a row: the next is a first one. For whatever moves the rows but
    /// a click on one.
    pub(crate) fn forget_click(&mut self) {
        self.first_click = None;
    }

    /// The document's signature fields are `fields` now, after an edit. The row of an
    /// empty field stays selected if it's still the same field's.
    pub(crate) fn set_fields(&mut self, fields: SignatureFields) {
        if let Some(RowId::EmptyField(i)) = self.selected {
            let name = |fields: &SignatureFields| fields.empty.get(i).map(|f| f.spot.field.clone());
            self.selected = self.selected.filter(|_| name(&self.fields) == name(&fields));
        }
        self.fields = fields;
        self.forget_click();
    }

    /// Where the field of row `id` is now, if the document still has it.
    pub(crate) fn spot(&self, id: RowId) -> Option<&SignatureSpot> {
        match id {
            RowId::Signature(i) => self.signature_spot(i),
            RowId::EmptyField(i) => self.fields.empty.get(i).map(|f| &f.spot),
        }
    }

    /// Where the field of the signature at `i` is now, if the document still has it: the
    /// field of its name, or among several of that name (or none), the one at its place among
    /// them. Edits take no signature fields away, but a field of another name could go.
    fn signature_spot(&self, i: usize) -> Option<&SignatureSpot> {
        let s = &self.rows().get(i)?.signature;
        let same_name = |field: &str| field == s.field;
        let before =
            self.rows().iter().filter(|r| same_name(&r.signature.field) && r.signature.field_order < s.field_order);
        self.fields.signed.iter().filter(|p| same_name(&p.field)).nth(before.count())
    }

    /// Accepts check `done` if it's the one it waits for. True if it was.
    fn accept(&mut self, done: SignaturesDone) -> bool {
        if done.check != self.check {
            return false;
        }
        if done.signatures.as_ref().is_some_and(Vec::is_empty) {
            self.bytes = None;
        }
        self.checked = match done.signatures {
            Some(signatures) => CheckState::Done(
                signatures.into_iter().map(|signature| Row { texts: row_texts(&signature), signature }).collect(),
            ),
            None => CheckState::Failed,
        };
        // The same signatures, after a save: the row stays selected.
        self.selected = self.selected.filter(|&id| self.row_ids().any(|r| r == id));
        self.forget_click();
        true
    }
}

impl State {
    /// Checks the signatures of `bytes`, the open document's as opened or as saved, in the
    /// background: the tab says it's checking until the result comes ([`State::apply_signatures`]).
    /// Without workers yet (the document opened before the window did), `setup` asks again.
    pub(crate) fn check_signatures(&mut self, bytes: Bytes) {
        self.last_signature_check += 1;
        let list = &mut self.per_doc.signature_list;
        list.check = self.last_signature_check;
        list.checked = CheckState::Checking;
        list.bytes = Some(bytes.clone());
        list.forget_click();
        if let (Some(w), Some(doc)) = (&self.workers, &self.doc) {
            let trusted = self.settings_file.as_deref().map(trusted::folder);
            let password = doc.password.clone();
            w.check_signatures(SignatureCheck { number: list.check, bytes, password, trusted });
        }
    }

    /// Checks the signatures again, if there are any: the reader's trusted certificates changed.
    pub(crate) fn recheck_signatures(&mut self) {
        if let Some(bytes) = self.per_doc.signature_list.bytes.clone() {
            self.check_signatures(bytes);
        }
    }

    /// Takes the signature check the workers finished, if it's the one the list waits for. True
    /// when the view must re-run.
    pub(crate) fn apply_signatures(&mut self) -> bool {
        let Some(w) = &self.workers else { return false };
        let mut changed = false;
        for done in w.take_signatures() {
            changed |= self.per_doc.signature_list.accept(done);
        }
        changed
    }

    /// The row whose double-click a press now completes, though the rows moved since its first
    /// click: None without a click on one just before and just there, or if they moved for
    /// another reason since. Assistive technology's presses and the keys' are no clicks. Forgets
    /// that click.
    fn second_click_of(&mut self, tx: &Tx) -> Option<RowId> {
        let first = self.per_doc.signature_list.first_click.take()?;
        let p = tx.press_point()?;
        let near =
            (p.window_x - first.point[0]).abs() <= CLICK_SLOP && (p.window_y - first.point[1]).abs() <= CLICK_SLOP;
        (near && self.now - first.at <= DOUBLE_CLICK_SECS).then_some(first.row)
    }

    /// A press on row `id`: chooses it, unless it completes a double-click on another row, which
    /// jumps to that one's field. One on the same row Rune tells itself.
    pub(crate) fn press_signature_row(&mut self, id: RowId, tx: &mut Tx) {
        match self.second_click_of(tx) {
            Some(first) if first != id => self.jump_to_signature_row(first, tx),
            Some(_) => self.choose_signature_row(id, tx),
            None => {
                let click = |p: PointerEvent| FirstClick { row: id, at: self.now, point: [p.window_x, p.window_y] };
                self.per_doc.signature_list.first_click = tx.press_point().map(click);
                self.choose_signature_row(id, tx);
            }
        }
    }

    /// A press in the list but on no row: jumps to the field of the row whose double-click it
    /// completes, if any.
    pub(crate) fn press_beside_signature_rows(&mut self, tx: &mut Tx) {
        if let Some(first) = self.second_click_of(tx) {
            self.jump_to_signature_row(first, tx);
        }
    }

    /// A press on the "Sign…" button of the empty field at `i`: signs in it, unless the button
    /// only came under the pointer between the clicks of a double-click, which jumps. Either way
    /// the list has the keys after it, as after a click on a row, not the button.
    pub(crate) fn press_sign_button(&mut self, i: usize, tx: &mut Tx) {
        match self.second_click_of(tx) {
            Some(first) => self.jump_to_signature_row(first, tx),
            None => {
                self.focus_list(LIST, false, tx);
                self.sign_in_field(i, tx);
            }
        }
    }

    /// A press on "Trust this certificate…" of the signature at `i`: asks about its signer's, unless
    /// it completes a double-click on a row, as [`State::press_sign_button`] has it.
    pub(crate) fn press_trust_button(&mut self, i: usize, tx: &mut Tx) {
        if let Some(first) = self.second_click_of(tx) {
            return self.jump_to_signature_row(first, tx);
        }
        self.focus_list(LIST, tx.by_keys(), tx);
        let certificate = self.per_doc.signature_list.rows().get(i).and_then(|r| r.signature.to_trust.clone());
        if let Some(certificate) = certificate {
            self.ask_to_trust_signer(certificate, tx);
        }
    }

    /// A key on that button, which has the focus: Enter presses it, once while it's held. True if
    /// it was that; the rest go on to the list.
    pub(crate) fn trust_button_key(&mut self, i: usize, e: &KeyEvent, tx: &mut Tx) -> bool {
        let enter = e.key == Key::Enter && e.mods == Mods::default();
        if enter && !tx.key_repeat() {
            self.press_trust_button(i, tx);
        }
        enter
    }

    /// Selects row `id`, showing its details, and gives the list the keys.
    pub(crate) fn choose_signature_row(&mut self, id: RowId, tx: &mut Tx) {
        if self.per_doc.signature_list.row_ids().any(|r| r == id) {
            self.per_doc.signature_list.selected = Some(id);
            tx.scroll_into_view_in(LIST, row_key(id));
        }
        self.focus_list(LIST, false, tx);
    }

    /// Enter on a signature's row, or a double-click on any, `id`: selects it and jumps to its
    /// field's spot on its page, where that is now, if it has a visible one and pages show.
    pub(crate) fn jump_to_signature_row(&mut self, id: RowId, tx: &mut Tx) {
        self.choose_signature_row(id, tx);
        let Some(spot) = self.per_doc.signature_list.spot(id) else { return };
        let (Some(page), Some(rect)) = (spot.page, spot.rect) else { return };
        if self.no_pages() || page >= self.page_count() {
            return;
        }
        self.remember_tree_jump(tx, |s, tx| s.show_area(page, rect, rect, tx));
    }

    /// A key in the list, which has the focus. True if the list used it; the rest go on to the
    /// window's keys.
    pub(crate) fn signature_list_key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        self.per_doc.signature_list.forget_click();
        if e.mods != Mods::default() {
            return false;
        }
        if self.escape_in_list(e, tx, |_, tx| tx.blur()) {
            return true;
        }
        match e.key {
            Key::Enter => match self.per_doc.signature_list.selected {
                Some(id @ RowId::Signature(_)) => self.jump_to_signature_row(id, tx),
                // A held Enter's repeats don't ask to sign again.
                Some(RowId::EmptyField(i)) if !tx.key_repeat() => self.sign_in_field(i, tx),
                _ => {}
            },
            _ => {
                let rows: Vec<RowId> = self.per_doc.signature_list.row_ids().collect();
                let selected = self.per_doc.signature_list.selected;
                let at = rows.iter().position(|&r| Some(r) == selected);
                let Some(to) = list_move(&e.key, at, rows.len()) else { return false };
                // A selected signature has no row while a check runs: it stays selected for after.
                if let Some(to) = to
                    && at.is_some() == selected.is_some()
                {
                    self.choose_signature_row(rows[to], tx);
                }
            }
        }
        true
    }
}

/// What a signature's row says.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct RowTexts {
    /// Its signer ("Unknown signer" without one), or for a document timestamp "Document
    /// timestamp".
    pub(crate) title: String,
    /// A document timestamp's service, if it names one.
    pub(crate) service: Option<String>,
    /// When it was signed, as its clock says ("16 Jul 2009 16:47").
    pub(crate) time: Option<String>,
    /// Its result: for an intact one that its content is unchanged, and whether its signer is
    /// verified; else the one that says what's wrong.
    pub(crate) results: Vec<Statement>,
    /// That the document changed after it, if it did.
    pub(crate) changed_after: Option<Statement>,
    /// Its details, each a line, as the selected row shows them under its statements: how its
    /// signer was verified or why not, what the signer entered, its time and whose clock it is, its
    /// certificate, its format, its field and page.
    pub(crate) details: Vec<String>,
    /// What assistive technology reads as its name: its title, and a document timestamp's
    /// service.
    pub(crate) name: String,
    /// And then: whether it certifies, its time, its statements and its details, each on a line.
    pub(crate) description: String,
}

impl RowTexts {
    /// What it says about the signature: its results, then whether the document changed after it.
    pub(crate) fn statements(&self) -> impl Iterator<Item = &Statement> {
        self.results.iter().chain(&self.changed_after)
    }
}

/// What the row of `s` says.
pub(crate) fn row_texts(s: &Signature) -> RowTexts {
    let (title, service) = match s.kind {
        SignatureKind::Signature => (s.signer.clone().unwrap_or_else(|| "Unknown signer".into()), None),
        SignatureKind::DocumentTimestamp => ("Document timestamp".into(), s.signer.clone()),
    };
    let time = s.time.map(|t| date_time(t.at));
    let results = results(s);
    let changed_after = s.changed_after.then(|| Statement::new(CHANGED_AFTER, Some(Symbol::Caution)));
    let mut details = verification_lines(s);
    for (label, entered) in [("Reason", &s.reason), ("Location", &s.location), ("Contact", &s.contact)] {
        if let Some(entered) = entered {
            details.push(format!("{label}: {entered}"));
        }
    }
    details.push(s.time.map_or_else(|| "No signing time".into(), clock_line));
    if let Some(c) = &s.certificate {
        details.push(format!("Subject: {}", c.subject));
        details.push(format!("Issuer: {}", c.issuer));
        details.push(format!("Valid from {} to {}", utc_date(c.valid_from), utc_date(c.valid_to)));
        details.push(format!("Serial number: {}", c.serial_number));
    }
    let format: Vec<&str> =
        [Some(s.format.sub_filter.as_str()).filter(|f| !f.is_empty()), s.format.digest, s.format.key.as_deref()]
            .into_iter()
            .flatten()
            .collect();
    if !format.is_empty() {
        details.push(format!("Format: {}", format.join(", ")));
    }
    let field = if s.field.is_empty() { "Field without a name".to_string() } else { format!("Field: {}", s.field) };
    details.push(match s.page {
        Some(page) => format!("{field}, page {}", page + 1),
        None => field,
    });
    let name = match &service {
        Some(service) => format!("{title}, {service}"),
        None => title.clone(),
    };
    let description: Vec<&str> = [s.certifying.then_some("Certifying"), time.as_deref()]
        .into_iter()
        .flatten()
        .chain(results.iter().chain(&changed_after).map(|s| s.text.as_str()))
        .chain(details.iter().map(String::as_str))
        .collect();
    let description = description.join("\n");
    RowTexts { title, service, time, results, changed_after, details, name, description }
}

/// How the signer of `s` was verified, or why not, each a line; none for a document timestamp, or
/// one that isn't intact.
fn verification_lines(s: &Signature) -> Vec<String> {
    match &s.verification {
        Some(Verification::Verified { through }) => {
            let through = match through {
                TrustedThrough::Signer => "the signer's own certificate",
                TrustedThrough::Issuer(name) => name,
            };
            vec![format!("Trusted through {through}"), "Revocation not checked".into()]
        }
        Some(Verification::NotVerified { reason }) => vec![reason.to_string()],
        None => Vec::new(),
    }
}

/// The results of `s`, a signature or document timestamp; a document timestamp's speak of
/// timestamping, not of signing. "Unchanged since signing" gets no check mark if the document
/// changed after it, so as not to suggest that it is as it was signed.
fn results(s: &Signature) -> Vec<Statement> {
    let timestamp = s.kind == SignatureKind::DocumentTimestamp;
    let broken = |text: String| vec![Statement::new(text, Some(Symbol::Broken))];
    match &s.outcome {
        SignatureOutcome::Intact => {
            let check = if holds_up(s) { Symbol::Good } else { Symbol::Check };
            let signer =
                if is_verified(s) { Statement::new("Signer verified", Some(check)) } else { not_verified(s.kind) };
            vec![Statement::new(unchanged(s.kind), (!s.changed_after).then_some(check)), signer]
        }
        SignatureOutcome::Broken { reason: BrokenReason::ByteRange } if timestamp => {
            broken("The timestamp doesn't cover its whole revision".into())
        }
        SignatureOutcome::Broken { .. } if timestamp => broken("Changed or damaged since timestamping".into()),
        SignatureOutcome::Broken { reason } => broken(reason.to_string()),
        SignatureOutcome::CantCheck { reason } => {
            let text = format!("Can't be checked: {}", lowercase_first(&reason.to_string()));
            vec![Statement::new(text, Some(Symbol::Question))]
        }
    }
}

/// `text` with its first letter in lowercase, to go on after something else.
pub(crate) fn lowercase_first(text: &str) -> String {
    let mut chars = text.chars();
    let first = chars.next().map(|c| c.to_lowercase().collect::<String>()).unwrap_or_default();
    format!("{first}{}", chars.as_str())
}

/// Who made `s`: "Signed by NAME" ("Certified by" for a certifying signature, "an unknown
/// signer" without a name), or "Timestamped by SERVICE" ("Timestamped" without one).
pub(crate) fn signed_by(s: &Signature) -> String {
    match s.kind {
        SignatureKind::Signature => {
            let verb = if s.certifying { "Certified" } else { "Signed" };
            format!("{verb} by {}", s.signer.as_deref().unwrap_or("an unknown signer"))
        }
        SignatureKind::DocumentTimestamp => match &s.signer {
            Some(service) => format!("Timestamped by {service}"),
            None => "Timestamped".into(),
        },
    }
}

/// When `t` was signed and whose clock says so.
fn clock_line(t: SigningTime) -> String {
    match t.source {
        TimeSource::SignerComputer => format!("Signed {}, by the signer's computer's clock", date_time(t.at)),
        TimeSource::TimestampService => format!("Timestamped {}, by the timestamp service's clock", date_time(t.at)),
    }
}

/// `at` as its time zone's clocks showed it, naming the zone: `16 Jul 2009 16:47 UTC+02:00`, or
/// `UTC` in UTC itself (as a CMS signing time or a timestamp's always is; `/M` is in the
/// signer's). Shown as written, not in the reader's zone, as a signer's clock proves nothing
/// anyway. An offset of a day or more, which no time zone has, is UTC, as [`LocalTime::clock`]
/// reads it.
fn date_time(at: LocalTime) -> String {
    let c = at.clock();
    let zone = match at.utc_offset_minutes {
        o if o == 0 || o.unsigned_abs() >= 24 * 60 => "UTC".to_string(),
        o => format!("UTC{}{:02}:{:02}", if o < 0 { '-' } else { '+' }, o.unsigned_abs() / 60, o.unsigned_abs() % 60),
    };
    format!("{} {:02}:{:02} {zone}", date(c), c.hour, c.minute)
}

/// The date of `at` in UTC, as a certificate gives its dates: `16 Jul 2009`.
pub(crate) fn utc_date(at: SystemTime) -> String {
    date(LocalTime { time: at, utc_offset_minutes: 0 }.clock())
}

/// The date of `c`: `16 Jul 2009`.
fn date(c: ClockTime) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let month = MONTHS.get(usize::from(c.month).wrapping_sub(1)).copied().unwrap_or("?");
    format!("{} {month} {}", c.day, c.year)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use pdfcore::{BrokenReason, CantCheckReason, NotVerifiedReason, SignatureFormat, SignerCertificate};

    use super::*;

    /// 16 Jul 2009 14:47:00 UTC.
    const SIGNED: u64 = 1_247_755_620;

    fn at(secs: u64, utc_offset_minutes: i32) -> LocalTime {
        LocalTime { time: UNIX_EPOCH + Duration::from_secs(secs), utc_offset_minutes }
    }

    /// An intact signature by "Anna", with nothing but its field.
    pub(crate) fn bare() -> Signature {
        Signature {
            kind: SignatureKind::Signature,
            certifying: false,
            outcome: SignatureOutcome::Intact,
            changed_after: false,
            signer: Some("Anna".into()),
            verification: Some(Verification::NotVerified { reason: NotVerifiedReason::SelfSigned }),
            to_trust: None,
            time: None,
            reason: None,
            location: None,
            contact: None,
            certificate: None,
            format: SignatureFormat { sub_filter: String::new(), digest: None, key: None },
            field: "Signature1".into(),
            field_order: 0,
            page: None,
            rect: None,
        }
    }

    #[test]
    fn a_check_of_the_document_open_before_isnt_taken_for_the_open_ones() {
        let mut s = crate::state::new_state(true);
        let signed = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-signed.pdf"));
        s.open(signed, None);
        let before = s.per_doc.signature_list.check;
        s.open(signed, None);
        let done = |check| SignaturesDone { check, signatures: Some(vec![bare()]) };
        assert!(!s.per_doc.signature_list.accept(done(before)));
        let check = s.per_doc.signature_list.check;
        assert!(s.per_doc.signature_list.accept(done(check)));
    }

    #[test]
    fn fields_of_the_same_name_or_of_none_find_their_own_spots() {
        let mut list = SignatureList::default();
        let unnamed = |field_order| Signature { field: String::new(), field_order, ..bare() };
        // Oldest first isn't the field tree's order.
        assert!(list.accept(SignaturesDone { check: 0, signatures: Some(vec![unnamed(1), unnamed(0)]) }));
        let spot = |field_order, page| SignatureSpot {
            field: String::new(),
            field_order,
            page: Some(page),
            rect: None,
            order: None,
        };
        list.set_fields(SignatureFields { signed: vec![spot(0, 3), spot(1, 5)], empty: Vec::new() });
        assert_eq!(list.spot(RowId::Signature(0)).and_then(|s| s.page), Some(5));
        assert_eq!(list.spot(RowId::Signature(1)).and_then(|s| s.page), Some(3));
    }

    #[test]
    fn a_signatures_row_names_its_signer_its_time_by_its_clock_and_its_details() {
        let s = Signature {
            certifying: true,
            changed_after: true,
            time: Some(SigningTime { at: at(SIGNED, 120), source: TimeSource::SignerComputer }),
            reason: Some("I agree".into()),
            location: Some("Bonn".into()),
            contact: Some("anna@example.com".into()),
            certificate: Some(SignerCertificate {
                subject: "CN=Anna,O=Example".into(),
                issuer: "CN=Example CA".into(),
                valid_from: UNIX_EPOCH + Duration::from_secs(1_767_225_600),
                valid_to: UNIX_EPOCH + Duration::from_secs(2_082_758_399),
                serial_number: "0A1B".into(),
            }),
            format: SignatureFormat {
                sub_filter: "adbe.pkcs7.detached".into(),
                digest: Some("SHA-256"),
                key: Some("RSA 2048".into()),
            },
            page: Some(1),
            ..bare()
        };
        let texts = row_texts(&s);
        assert_eq!(
            texts,
            RowTexts {
                title: "Anna".into(),
                service: None,
                time: Some("16 Jul 2009 16:47 UTC+02:00".into()),
                results: vec![
                    Statement::new("Unchanged since signing", None),
                    Statement::new("Signer not verified", Some(Symbol::Caution)),
                ],
                changed_after: Some(Statement::new(
                    "The document was changed after this signature.",
                    Some(Symbol::Caution)
                )),
                details: vec![
                    "The certificate is self-signed and isn't trusted".into(),
                    "Reason: I agree".into(),
                    "Location: Bonn".into(),
                    "Contact: anna@example.com".into(),
                    "Signed 16 Jul 2009 16:47 UTC+02:00, by the signer's computer's clock".into(),
                    "Subject: CN=Anna,O=Example".into(),
                    "Issuer: CN=Example CA".into(),
                    "Valid from 1 Jan 2026 to 31 Dec 2035".into(),
                    "Serial number: 0A1B".into(),
                    "Format: adbe.pkcs7.detached, SHA-256, RSA 2048".into(),
                    "Field: Signature1, page 2".into(),
                ],
                name: "Anna".into(),
                description: [
                    "Certifying",
                    "16 Jul 2009 16:47 UTC+02:00",
                    "Unchanged since signing",
                    "Signer not verified",
                    "The document was changed after this signature.",
                    "The certificate is self-signed and isn't trusted",
                    "Reason: I agree",
                    "Location: Bonn",
                    "Contact: anna@example.com",
                    "Signed 16 Jul 2009 16:47 UTC+02:00, by the signer's computer's clock",
                    "Subject: CN=Anna,O=Example",
                    "Issuer: CN=Example CA",
                    "Valid from 1 Jan 2026 to 31 Dec 2035",
                    "Serial number: 0A1B",
                    "Format: adbe.pkcs7.detached, SHA-256, RSA 2048",
                    "Field: Signature1, page 2",
                ]
                .join("\n"),
            }
        );
    }

    #[test]
    fn unchanged_since_signing_gets_its_check_mark_only_if_nothing_came_after() {
        let unchanged = |changed_after| row_texts(&Signature { changed_after, ..bare() });
        assert_eq!(unchanged(false).results[0], Statement::new("Unchanged since signing", Some(Symbol::Check)));
        assert_eq!(unchanged(false).changed_after, None);
        assert_eq!(unchanged(true).results[0], Statement::new("Unchanged since signing", None));
    }

    #[test]
    fn a_verified_signer_says_through_whom_green_only_if_nothing_came_after() {
        let verified = |through, changed_after| {
            let verification = Some(Verification::Verified { through });
            row_texts(&Signature { verification, changed_after, ..bare() })
        };
        let issuer = TrustedThrough::Issuer("Example Root".into());
        let texts = verified(issuer.clone(), false);
        let says = |content, signer| {
            [Statement::new("Unchanged since signing", content), Statement::new("Signer verified", Some(signer))]
        };
        assert_eq!(texts.results, says(Some(Symbol::Good), Symbol::Good));
        assert_eq!(texts.details[..2], ["Trusted through Example Root", "Revocation not checked"]);
        assert_eq!(verified(issuer, true).results, says(None, Symbol::Check));
        let own = verified(TrustedThrough::Signer, false);
        assert_eq!(own.details[0], "Trusted through the signer's own certificate");
    }

    #[test]
    fn a_document_timestamps_row_names_its_service_and_its_clock() {
        let s = Signature {
            kind: SignatureKind::DocumentTimestamp,
            signer: Some("Example TSA".into()),
            verification: None,
            time: Some(SigningTime { at: at(SIGNED, 0), source: TimeSource::TimestampService }),
            ..bare()
        };
        let texts = row_texts(&s);
        assert_eq!((texts.title.as_str(), texts.service.as_deref()), ("Document timestamp", Some("Example TSA")));
        assert_eq!(texts.name, "Document timestamp, Example TSA");
        assert_eq!(
            texts.results,
            [
                Statement::new("Unchanged since timestamping", Some(Symbol::Check)),
                Statement::new("Service not verified", Some(Symbol::Caution)),
            ],
            "no signer to verify"
        );
        let broken = |reason| {
            let s = Signature {
                outcome: SignatureOutcome::Broken { reason },
                kind: SignatureKind::DocumentTimestamp,
                ..bare()
            };
            row_texts(&s).results
        };
        let says = |text| [Statement::new(text, Some(Symbol::Broken))];
        assert_eq!(broken(BrokenReason::Changed), says("Changed or damaged since timestamping"));
        assert_eq!(broken(BrokenReason::SignatureMismatch), says("Changed or damaged since timestamping"));
        assert_eq!(broken(BrokenReason::ByteRange), says("The timestamp doesn't cover its whole revision"));
        assert_eq!(texts.details[0], "Timestamped 16 Jul 2009 14:47 UTC, by the timestamp service's clock");
    }

    #[test]
    fn a_time_names_its_zone() {
        assert_eq!(date_time(at(SIGNED, -330)), "16 Jul 2009 09:17 UTC-05:30");
        assert_eq!(date_time(at(SIGNED, 0)), "16 Jul 2009 14:47 UTC");
        assert_eq!(date_time(at(SIGNED, 24 * 60)), "16 Jul 2009 14:47 UTC", "no such zone");
    }

    #[test]
    fn a_broken_signature_or_one_that_cant_be_checked_says_why() {
        let results = |outcome| row_texts(&Signature { outcome, ..bare() }).results;
        let broken = |reason| results(SignatureOutcome::Broken { reason });
        let says = |text| [Statement::new(text, Some(Symbol::Broken))];
        assert_eq!(broken(BrokenReason::Changed), says("Changed or damaged since signing"));
        assert_eq!(broken(BrokenReason::ByteRange), says("The signature doesn't cover its whole revision"));
        let cant = |reason| results(SignatureOutcome::CantCheck { reason });
        let says = |text| [Statement::new(text, Some(Symbol::Question))];
        assert_eq!(
            cant(CantCheckReason::UnsupportedFormat("adbe.x509.rsa_sha1".into())),
            says("Can't be checked: its format (adbe.x509.rsa_sha1) isn't supported")
        );
        assert_eq!(cant(CantCheckReason::Malformed), says("Can't be checked: its signature data is damaged"));
    }

    #[test]
    fn a_signature_without_a_signer_time_format_or_field_name_says_so() {
        let s = Signature { signer: None, field: String::new(), ..bare() };
        let texts = row_texts(&s);
        assert_eq!(texts.title, "Unknown signer");
        assert_eq!(texts.time, None);
        let self_signed = "The certificate is self-signed and isn't trusted";
        assert_eq!(texts.details, [self_signed, "No signing time", "Field without a name"]);
    }
}
