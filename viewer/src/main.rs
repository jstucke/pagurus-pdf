//! Pagurus PDF, a PDF viewer: what it does is in the repository's README ("Features"), how each
//! part of it behaves in that part's module and its items. Here they're wired together: the
//! window, what runs before each frame ([`poll`]) and the keyboard shortcuts ([`on_key`]).
//!
//! `cargo run -p pagurus-pdf -- file.pdf`. Headless: `pagurus-pdf file.pdf --snap out.png`.
//!
//! Layout: every page sits at a known position in one scrolling "doc" element, so a point in
//! the document maps to a page and a page point without asking the layout engine (see
//! [`layout`]). Pages render on background threads at the zoom times the screen's scale; while a
//! zoom gesture runs, the old images stretch, and sharp ones replace them once it settles.

mod annotations;
mod attach;
mod attached_files;
mod comment_list;
mod comments;
mod edit;
mod empty_fields;
mod form;
mod form_effects;
mod history;
mod insert;
mod layout;
mod links;
mod mail;
mod marks;
mod navigation;
mod opener;
mod outline;
mod overlays;
mod pages;
mod pan;
mod password;
mod placing;
mod portal;
mod position;
mod print;
mod read_only;
mod repair;
mod save;
mod schedule;
mod selection;
mod settings;
mod settings_dialog;
mod sidebar;
mod sign;
mod signature_bar;
mod signature_list;
mod signature_spots;
mod state;
mod system_issuers;
#[cfg(test)]
mod tests;
mod toast;
mod tool;
mod trust_signer;
mod trusted;
mod view;
mod view_mode;
mod wheel;
mod worker;

use std::path::Path;
use std::time::Duration;

use rune::{App, AppSpec, CloseResponse, Key, KeyEvent, Tx, Waker};

use navigation::{Direction, Fit, Landing};
use schedule::SETTLE;
use state::{State, new_state};
use tool::Tool;
use view::view;
use view_mode::ViewMode;
use worker::Workers;

/// The application id: Wayland `app_id`, X11 `WM_CLASS`, and the name of the desktop entry, the
/// icons and the AppStream metainfo, so desktops match the window to them.
const APP_ID: &str = "io.github.jstucke.PagurusPDF";
/// The window's icon (title bars, task bar, Alt+Tab where no desktop entry matches [`APP_ID`]),
/// rendered from `assets/pagurus-pdf-icon.svg` by `cargo xtask icons`.
const APP_ICON: &[u8] = include_bytes!("../../assets/icons/pagurus-pdf-icon-256.png");
/// The window's size when it opens, in points.
const WINDOW: (f32, f32) = (1000.0, 820.0);
const TOOLBAR_H: f32 = 44.0;

fn init() -> State {
    let mut s = new_state(rune::is_headless());
    if let Some(path) = rune::extra_args().iter().find(|a| !a.starts_with('-')) {
        s.open(Path::new(path), None);
    }
    s
}

fn setup(s: &mut State, waker: Waker) {
    s.failed_opens = opener::FailedOpens::new(waker.clone());
    s.portal = portal::Portal::new(waker.clone());
    let workers = if s.headless {
        Workers::sync(waker)
    } else {
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        Workers::spawn(waker, (cores / 2).clamp(1, 4))
    };
    if let Some(doc) = &s.doc {
        workers.set_document(doc.id, doc.bytes.clone(), doc.password.clone());
    }
    s.workers = Some(workers);
    // The document opened before the workers were there to check its signatures.
    if let Some(bytes) = s.doc.as_ref().map(|d| d.base_bytes.clone()) {
        s.check_signatures(bytes);
    }
}

fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    s.now = now;
    let mut changed = false;
    if let Some(w) = &s.workers {
        w.run_pending();
    }
    changed |= s.apply_texts();
    changed |= s.apply_signatures();
    changed |= s.apply_identities(tx);
    // Before scheduling: a mark changes pages, which then render again.
    changed |= s.poll_mark(tx);
    // After it, as a mark clears the selection the Mark menu was for.
    changed |= s.close_stale_mark_menu();
    changed |= s.poll_placing();
    changed |= s.close_stale_sign_dialog();
    changed |= s.poll_system_list(tx);
    // The More menu goes with its button, once the window is wide enough for every button.
    if s.overlays.more_menu && !s.more_shown.get() {
        s.overlays.more_menu = false;
        changed = true;
    }
    // So does the sidebar's dropdown with it, once its tabs fit or it hides.
    if s.overlays.sidebar_menu && !(s.sidebar_shown() && s.sidebar_dropdown_shown.get()) {
        s.overlays.sidebar_menu = false;
        changed = true;
    }
    changed |= s.schedule();
    if s.headless {
        // Headless: finish this frame's work now so snapshots show it.
        if let Some(w) = &s.workers {
            w.run_pending();
        }
        changed |= s.apply_texts();
        changed |= s.apply_signatures();
        changed |= s.apply_identities(tx);
    }
    changed |= s.poll_portal(tx);
    changed |= s.poll_form_effects(tx);
    s.overlays.forget_late_typing();
    if s.per_doc.copy_pending && s.missing_text().is_empty() {
        s.copy_now(tx);
        changed = true;
    }
    // After what may show a toast, so that it's timed from this poll on: in a covered window no
    // frame follows to do it.
    changed |= s.poll_toast(tx);
    // Wake again once a zoom has settled, to re-render sharp.
    let since = now - s.zoom_at;
    if since < SETTLE {
        tx.wake_after(Duration::from_secs_f64(SETTLE - since + 0.01));
    }
    // The content may have moved under a resting pointer.
    changed |= s.update_hover();
    // So may the open card's comment, into the view or out of it.
    changed |= s.update_card_shows();
    let page = s.current_page();
    if page != s.per_doc.page {
        s.per_doc.page = page;
        changed = true;
    }
    // Moved by a scroll, or a page key or link that set it.
    changed |= s.follow_page(s.per_doc.page);
    // Seen every frame, so a move away and back between two wheel events counts too.
    s.drop_stale_wheel_build();
    // Clear any leftover thumbnail-release marker after the frame's press queue has drained.
    s.clear_released_thumb_gesture();
    // And an annotation's, which a drag released over it leaves.
    s.clear_released_annotation_gesture();
    // Last, as an edit made above changes it.
    if let Some(title) = s.title.take() {
        tx.set_title(title);
    }
    changed
}

/// The window's keyboard shortcuts: keys nothing with the focus used. Besides the commands' own
/// (Ctrl+O, Ctrl+S, ...): Ctrl+= and Ctrl+- zoom, Ctrl+0 is Fit width; Left and Right go to the
/// previous and next page, Home and End to the first and last; Up, Down, PageUp and PageDown scroll,
/// but in Single page PageUp and PageDown turn the page, as Up and Down do at its edge. The form view
/// has its own for moving (see [`State::form_key`]).
fn on_key(s: &mut State, e: &KeyEvent, tx: &mut Tx) -> bool {
    // Where nothing has the focus; the window's root asks first where something does.
    if s.placing_key(e, tx) {
        return true;
    }
    // Modal dialogs and the sidebar's context menus take the keys they use; the document behind
    // them takes none. Consume Ctrl/Cmd+W and Ctrl/Cmd+Q while a modal is open so Rune's macOS
    // unhandled-Close fallback cannot close the window behind an unsaved-changes dialog.
    if s.dialog_open() || s.overlays.has_menu() {
        return (e.is_command('w') || e.is_command('q')) && !e.mods.alt && !e.mods.shift;
    }
    // Esc closes the comment card before it does anything else (its typing first, there while
    // its comment is out of view).
    if e.key == Key::Escape && s.per_doc.card.is_some() {
        s.escape_card();
        return true;
    }
    if e.is_command('q') && !e.mods.alt && !e.mods.shift {
        s.request_quit(tx);
    } else if e.is_command('w') && !e.mods.alt && !e.mods.shift {
        s.request_close(tx);
    } else if e.is_command('o') && !e.mods.alt && !e.mods.shift {
        s.request_open_dialog(tx);
    } else if e.is_command(',') && !e.mods.alt && !e.mods.shift {
        s.show_settings(tx);
    } else if s.doc.is_none() {
        return false;
    } else if e.is_command('s') && !e.mods.alt {
        if e.mods.shift {
            s.ask_save_as(tx);
        } else {
            s.request_save(tx);
        }
    } else if e.is_command('p') && !e.mods.alt && !e.mods.shift {
        s.request_print(tx);
    } else if e.key == Key::Function(9) {
        s.toggle_sidebar(tx);
    } else if e.is_command('z') && !e.mods.alt {
        if e.mods.shift {
            s.redo(tx);
        } else {
            s.undo(tx);
        }
    } else if s.no_pages()
        && (e.is_command('c') || e.is_command('a') || (e.is_command('h') && !e.mods.alt && !e.mods.shift))
    {
        // Nothing to select without pages: the placeholder page's text isn't shown.
    } else if e.is_command('c') {
        s.copy(tx);
    } else if e.is_command('h') && !e.mods.alt && !e.mods.shift {
        s.highlight(tx);
    } else if e.is_command('a') {
        s.select_all();
    } else if e.is_command('=') || e.is_command('+') {
        s.zoom_step(true, tx);
    } else if e.is_command('-') {
        s.zoom_step(false, tx);
    } else if e.is_command('0') {
        s.set_fit(Fit::Width);
    } else if s.no_pages() && Tool::for_key(e).is_some() {
        // The tools are for the pages.
    } else if let Some(tool) = Tool::for_key(e) {
        s.tool = tool;
    } else if s.form_view() {
        return s.form_key(e, tx);
    } else if s.no_pages() {
        // A dynamic form that isn't supported: no pages to go through.
        return false;
    } else if s.space_down(e) {
        // Held until its release reaches the root's key-up handler.
    } else {
        let single = s.view_mode == ViewMode::SinglePage;
        match e.key {
            Key::Escape if s.per_doc.sel.is_some() => s.per_doc.sel = None,
            Key::Escape if s.clear_selected_pages() => {}
            // Checked before the plain Left and Right page keys.
            Key::Left if e.mods.alt => s.go_back(tx),
            Key::Right if e.mods.alt => s.go_forward(tx),
            Key::Home => s.remember_jump(tx, |s, tx| s.go_to_page(0, tx)),
            Key::End => s.remember_jump(tx, |s, tx| s.go_to_page(usize::MAX, tx)),
            Key::PageDown if single => {
                s.turn_to_neighbor(Direction::Forward, Landing::Top, tx);
            }
            Key::PageUp if single => {
                s.turn_to_neighbor(Direction::Back, Landing::Top, tx);
            }
            Key::Down if single => s.scroll_or_turn(60.0, tx),
            Key::Up if single => s.scroll_or_turn(-60.0, tx),
            Key::PageDown => s.scroll_by(s.viewport[1] * 0.9, tx),
            Key::PageUp => s.scroll_by(-s.viewport[1] * 0.9, tx),
            Key::Down => s.scroll_by(60.0, tx),
            Key::Up => s.scroll_by(-60.0, tx),
            Key::Right => s.go_to_page(s.per_doc.page + 1, tx),
            Key::Left => s.go_to_page(s.per_doc.page.saturating_sub(1), tx),
            _ => return false,
        }
    }
    true
}

/// The window's close button: closes when clean, or opens the Save / Discard / Cancel prompt and
/// defers the close when dirty.
fn close_request(s: &mut State, tx: &mut Tx) -> CloseResponse {
    if s.on_close_request(tx) { CloseResponse::Close } else { CloseResponse::Defer }
}

/// The window closes, or the app quits, with the document saved or its changes discarded.
fn closing(s: &mut State, tx: &mut Tx) {
    s.end_portal_step(tx);
}

/// The app, starting from what `init` makes.
fn viewer(init: fn() -> State) -> App<State> {
    App::new(AppSpec {
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        min_size: Some((480.0, 360.0)),
        ..AppSpec::new("Pagurus PDF", WINDOW, init, view)
    })
    .on_close_request(close_request)
    .on_close(closing)
    .on_quit(closing)
}

fn main() {
    // Keep the MangoHud overlay (a Vulkan layer that `MANGOHUD=1` loads into every Vulkan app)
    // out of the viewer: with NVIDIA's driver, its exit handler closes an X display whose
    // NV-CONTROL extension lives in libXNVCtrl, already unloaded by then, and the process
    // segfaults on exit. DISABLE_MANGOHUD is the off switch in MangoHud's layer manifest.
    // SAFETY: no other thread exists yet; Rune creates the Vulkan instance (where the loader
    // reads the variable) and every thread inside `App::run`.
    unsafe { std::env::set_var("DISABLE_MANGOHUD", "1") };
    rune::set_app_id(APP_ID);
    if let Err(e) = rune::set_app_icon(APP_ICON) {
        eprintln!("pagurus-pdf: no window icon: {e}");
    }
    viewer(init).run();
}
