//! App tests for the sidebar's Comments tab (see the glossary: Comment list): its page headings
//! and rows, top to bottom on each page, what a row says, the empty tab and its hint, the list
//! following edits, and the tab grayed out where no pages show.

use rune::accesskit::Role;

use super::comments::{click_comment, tooltip_at};
use super::edits::{press, undo_key};
use super::read_only::ENCRYPTED;
use super::*;

/// Made by `cargo run -p pdfcore --example make_fixture` (see `comments`).
const COMMENTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-comments.pdf");
const FORM: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-form.pdf");
const UNSUPPORTED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/viewer-test-form-unsupported.pdf");

/// The switcher's Comments segment, between Outline and Files.
const COMMENTS_TAB: &str = "segment2";

/// Opens the sidebar on its Comments tab.
fn open_comments(rt: &mut Runtime<State>) {
    open_sidebar(rt);
    click_on(rt, COMMENTS_TAB);
    settle(rt);
    assert!(comments_shown(rt), "the Comments tab shows");
}

/// Is the Comments tab showing in the sidebar?
fn comments_shown(rt: &Runtime<State>) -> bool {
    overlay(rt, "comments-tab").is_some()
}

/// The list's rows, top to bottom, as assistive technology reads them: name and description.
fn list(rt: &Runtime<State>) -> Vec<(String, String)> {
    let tree = rt.accessibility_tree();
    let node = |id| &tree.nodes.iter().find(|(i, _)| *i == id).unwrap().1;
    let list = tree.nodes.iter().find(|(_, n)| n.role() == Role::List && n.label() == Some("Comments"));
    let mut out = Vec::new();
    let mut todo: Vec<_> = list.map(|(id, _)| *id).into_iter().collect();
    while let Some(id) = todo.pop() {
        let n = node(id);
        match n.role() {
            Role::ListItem => {
                out.push((n.label().unwrap_or_default().to_string(), n.description().unwrap_or_default().to_string()))
            }
            _ => todo.extend(n.children().iter().rev()),
        }
    }
    out
}

/// The rows' names, with "# Page N" before the first row of each page (which a row's
/// description starts with).
fn names(rt: &Runtime<State>) -> Vec<String> {
    let mut out = Vec::new();
    let mut page = None;
    for (name, description) in list(rt) {
        let on = description.lines().next().unwrap_or_default().to_string();
        if page.as_ref() != Some(&on) {
            out.push(format!("# {on}"));
            page = Some(on);
        }
        out.push(name);
    }
    out
}

/// The page headings the list shows, top to bottom.
fn headings(rt: &Runtime<State>) -> Vec<String> {
    let mut shown: Vec<(f32, String)> = rt
        .elements()
        .into_iter()
        .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("comments-page")))
        .filter_map(|e| Some((rt.presented(e.key.as_deref()?)?.0[1], e.text?)))
        .collect();
    shown.sort_by(|a, b| a.0.total_cmp(&b.0));
    shown.into_iter().map(|(_, text)| text).collect()
}

/// The description of the row named `name`.
fn row_description(rt: &Runtime<State>, name: &str) -> String {
    list(rt).into_iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("a row {name}")).1
}

/// The switcher's Comments segment as assistive technology reads it: disabled, and its
/// description.
fn comments_segment(rt: &Runtime<State>) -> (bool, Option<String>) {
    let tree = rt.accessibility_tree();
    let (_, n) = tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::RadioButton && n.label() == Some("Comments"))
        .expect("the Comments segment");
    (n.is_disabled(), n.description().map(str::to_string))
}

/// The tooltip that shows after resting on the middle of the element keyed `key`.
fn tooltip_over(rt: &mut Runtime<State>, key: &str) -> Option<String> {
    let [x, y, w, h] = rt.presented(key).unwrap_or_else(|| panic!("{key} shows")).0;
    tooltip_at(rt, (x + w / 2.0, y + h / 2.0))
}

#[test]
fn the_comments_tab_lists_each_pages_comments_under_its_heading_top_to_bottom_then_left_to_right() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    assert_eq!(overlay_texts(&rt, "comments-heading"), ["Comments"]);
    // Page 1 as it shows, top to bottom; the note by Zoë and the one without an author side by
    // side, as are the text boxes and the attachments. No reply, no hidden note, and the note
    // grouped with a highlight only as the highlight. Pages 3 to 6 have none.
    assert_eq!(
        names(&rt),
        [
            "# Page 1",
            "Note by Anna",
            "Highlight by Ben",
            "Underline by Anna",
            "Strike-out by Ben",
            "Highlight by Anna",
            "Note by Zoë",
            "Note",
            "Highlight by Ben",
            "Highlight by Anna",
            "Text box by Anna",
            "Text box by Ben",
            "Highlight by Anna",
            "Oval by Ben",
            "Freehand drawing by Anna",
            "Rectangle by Ben",
            "Attachment by Anna",
            "Attachment by Ben",
            "Stamp by Ben",
            "Inserted text by Anna",
            "Replaced text by Anna",
            "Line by Ben",
            "# Page 2",
            "Highlight by Anna",
        ]
    );
    assert_eq!(headings(&rt), ["Page 1", "Page 2"]);
}

#[test]
fn a_row_says_when_the_comment_was_written_its_text_its_file_latest_review_state_and_replies() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    assert_eq!(
        row_description(&rt, "Note by Anna"),
        "Page 1\n2026-11-16 14:03\nPlease check this sentence.\nAccepted by Ben\n2 replies"
    );
    assert_eq!(row_description(&rt, "Note"), "Page 1\n2026-11-14\nNobody signed this one.");
    let budget = row_description(&rt, "Attachment by Anna");
    assert!(budget.contains("\nFile: budget.xlsx ("), "names its file: {budget}");
    let notes = row_description(&rt, "Attachment by Ben");
    assert!(notes.ends_with("\nFile: notes.txt"), "{notes}");
}

#[test]
fn a_row_without_text_shows_its_kind() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    // Anna's plain highlight.
    let order = rt.state.doc.as_ref().unwrap().pages[0].comments[4].order;
    let key = crate::comment_list::row_key(crate::comments::CommentId { page: 0, order });
    assert_eq!(overlay_texts(&rt, &key), ["Anna · 2026-11-16 14:15", "Highlight"]);
}

#[test]
fn a_document_without_comments_says_so_and_where_it_takes_them_how_to_add_one() {
    let mut rt = app();
    open_comments(&mut rt);
    assert!(names(&rt).is_empty());
    assert_eq!(overlay_texts(&rt, "comments-empty"), ["No comments", "To add one, select text and right-click it"]);
    open_document(&mut rt, Path::new(ENCRYPTED));
    assert!(comments_shown(&rt), "Comments stays chosen");
    assert_eq!(overlay_texts(&rt, "comments-empty"), ["No comments"], "a read-only document takes none");
}

#[test]
fn the_list_follows_edits() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    let before = names(&rt);
    // Anna's note, deleted from its card.
    click_comment(&mut rt, 0, 0);
    press(&mut rt, "card-delete");
    assert_eq!(names(&rt), [&before[..1], &before[2..]].concat(), "the note is gone");
    undo_key(&mut rt);
    assert_eq!(names(&rt), before, "back");
    // Page 1 deleted: page 2's comment is page 1's now.
    click_on(&mut rt, "segment0");
    settle(&mut rt);
    press(&mut rt, "delete-pages");
    click_on(&mut rt, COMMENTS_TAB);
    settle(&mut rt);
    assert_eq!(names(&rt), ["# Page 1", "Highlight by Anna"]);
    assert_eq!(headings(&rt), ["Page 1"]);
}

#[test]
fn without_pages_comments_is_grayed_out_saying_why_and_the_sidebar_shows_files() {
    let mut rt = app_on(COMMENTS);
    open_comments(&mut rt);
    assert_eq!(comments_segment(&rt), (false, None));
    open_document(&mut rt, Path::new(FORM));
    let why = "Not available: this form is shown for filling in";
    assert_eq!(comments_segment(&rt), (true, Some(why.to_string())));
    assert!(overlay(&rt, "files-tab").is_some() && !comments_shown(&rt), "Files instead");
    assert_eq!(tooltip_over(&mut rt, "segment1").as_deref(), Some(why), "the second segment, without Pages");
    open_document(&mut rt, Path::new(UNSUPPORTED));
    assert_eq!(comments_segment(&rt), (true, Some("Not available: this form can't be shown".to_string())));
    open_document(&mut rt, Path::new(COMMENTS));
    assert!(comments_shown(&rt), "the reader's choice comes back with pages");
}
