# rune-kit for composite widgets, own styling for simple controls

Status: accepted (2026-11-15)

The viewer's toolbar is hand-built from Rune core elements and styled with our own tokens. The
outline sidebar and the link confirmation need a tree and a modal dialog, and the roadmap needs
text input (page number, password), Unicode-aware search, menus, popovers and toasts. We use
`rune-kit` (Rune's companion crate, same repo and pinned rev, MIT, pure Rust) for those composite
widgets, bridged to our tokens by a small theme adapter to its `Kit`. Simple controls (toolbar
buttons, toggles) stay hand-built with our own styling. We don't use its `SplitView`: it brings
its own toolbar and title-bar layout, so the sidebar's resize grip is our own.

## Considered Options

- **Build the tree ourselves** on Rune's `virtual_rows` and `focus_group`: 1–3 days, affordable on
  its own. Rejected because the dialog (focus trap, focus return) is needed in the same feature,
  and text input, search, menus and popovers would each cost days to weeks more.

## Consequences

- Two styling routes exist side by side; the adapter keeps their colours and spacing in step.
- rune-kit's tree row has a fixed layout (disclosure, icon, title, extras), one height for all
  rows and one font for the whole tree, so per-entry bold or italic isn't possible. If that
  matters later: copy its view (about 470 lines) into our crate on top of its `TreeModel`, extend
  rune-kit upstream, or replace the tree. Each widget's use stays in one module
  (`view/outline.rs` for the tree) so it can be swapped. The tree's model is the exception: its
  `TreeModel` lives in the state, with the tree's keys, in `outline.rs`.
- The outline's tree is our own view on rune-kit's `TreeModel` and `TreeItem` rows (ticket 08):
  rune-kit's `Tree` opens or closes an entry on any click on its row, and the outline jumps on a
  click on a title, opening or closing only from the triangle.
