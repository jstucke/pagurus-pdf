//! App tests for the Select tool's cursor: the I-beam over text, the arrow elsewhere, also as the content
//! moves or its text arrives under a resting pointer.

use super::*;

#[test]
fn with_the_select_tool_the_i_beam_shows_over_words_and_the_gaps_between_them() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "first column");
    let word = over_glyph(&rt, 0, first + 1, 0.5);
    assert_eq!(cursor_at(&mut rt, word), Cursor::Text, "over \"first\"");
    // Between the "t" of "first" and the "c" of "column".
    let (x0, y) = over_glyph(&rt, 0, first + 4, 1.0);
    let (x1, _) = over_glyph(&rt, 0, first + 5, 0.0);
    assert!(x1 - x0 > 1.0, "a gap to point at: {x0} .. {x1}");
    let margin = over_page(&rt, 0, 36.0, 400.0);
    assert_eq!(cursor_at(&mut rt, margin), Cursor::Default);
    assert_eq!(cursor_at(&mut rt, ((x0 + x1) / 2.0, y)), Cursor::Text, "between two words");
}

#[test]
fn with_the_select_tool_an_arrow_shows_where_there_is_no_text() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "This is the first column");
    let word = over_glyph(&rt, 0, first, 0.5);
    let places = [
        ("the left margin", over_page(&rt, 0, 36.0, 400.0)),
        // Figure 1, the gray box, spans page points (324, 172) to (540, 302).
        ("the figure", over_page(&rt, 0, 432.0, 237.0)),
        // Level with the column's first line, left of the page.
        ("the gray background", (drawn(&rt, 0)[0] - PAD / 2.0, word.1)),
    ];
    for (name, at) in places {
        assert_eq!(cursor_at(&mut rt, word), Cursor::Text, "over \"This\"");
        assert_eq!(cursor_at(&mut rt, at), Cursor::Default, "over {name}");
    }
}

#[test]
fn with_the_select_tool_an_arrow_shows_over_a_page_without_text() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "first column");
    let (x, y) = over_glyph(&rt, 0, first + 1, 0.5);
    assert_eq!(cursor_at(&mut rt, (x, y)), Cursor::Text);
    {
        // Without text, as before extraction; failed, so the workers leave it alone.
        let page = &mut rt.state.doc.as_mut().unwrap().pages[0];
        page.text = None;
        page.text_failed = true;
    }
    assert_eq!(cursor_at(&mut rt, (x + 1.0, y)), Cursor::Default, "over the same word");
}

#[test]
fn the_i_beam_stays_during_a_select_drag_that_leaves_the_text() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "first column");
    let word = over_glyph(&rt, 0, first + 1, 0.5);
    let margin = over_page(&rt, 0, 36.0, 400.0);
    rt.pointer_move(word.0, word.1);
    rt.pointer_down(word.0, word.1);
    assert_eq!(cursor_at(&mut rt, margin), Cursor::Text, "dragging over the margin");
    rt.pointer_up(margin.0, margin.1);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.cursor(), Cursor::Default, "after the release");
}

#[test]
fn the_cursor_follows_the_content_that_moves_under_a_resting_pointer() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "The left column ends with this line.");
    let p = over_glyph(&rt, 0, first + 1, 0.5);
    assert_eq!(cursor_at(&mut rt, p), Cursor::Text, "over the left column's last line");
    // The second page's text ends near its top: below that, the pointer rests on blank paper.
    key(&mut rt, Key::Right);
    settle(&mut rt);
    assert_eq!(rt.state.per_doc.page, 1);
    assert_eq!(rt.cursor(), Cursor::Default, "after scrolling to the second page");
    // Opening a document shows its first page, with the same line under the pointer.
    rt.drop_files(vec![SAMPLE.into()], Some(p));
    settle(&mut rt);
    assert_eq!(rt.state.per_doc.page, 0);
    assert_eq!(rt.cursor(), Cursor::Text, "after opening the document again");
}

#[test]
fn the_i_beam_shows_once_the_text_under_a_resting_pointer_arrives() {
    let mut rt = app();
    let (first, _) = find(&rt, 0, "first column");
    let word = over_glyph(&rt, 0, first + 1, 0.5);
    {
        // Without text, as before extraction; failed for now, so the workers leave it alone.
        let page = &mut rt.state.doc.as_mut().unwrap().pages[0];
        page.text = None;
        page.text_failed = true;
    }
    assert_eq!(cursor_at(&mut rt, word), Cursor::Default, "no text yet");
    // Now the workers extract it, while the pointer rests.
    rt.state.doc.as_mut().unwrap().pages[0].text_failed = false;
    rt.state.per_doc.submitted.clear();
    settle(&mut rt);
    assert!(rt.state.doc.as_ref().unwrap().pages[0].text.is_some(), "the text arrived");
    assert_eq!(rt.cursor(), Cursor::Text);
}
