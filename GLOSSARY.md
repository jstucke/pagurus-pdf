# Pagurus PDF

A native desktop viewer for reading PDF documents, selecting and copying their text, and
working with their annotations, forms and signatures.

## Language

### Viewing

**View mode**:
How the pages of a document are laid out and scrolled: Continuous or Single page.
_Avoid_: Mode, page mode, layout mode

**Continuous**:
The view mode where all pages sit one below the other and scrolling moves through them smoothly.
_Avoid_: Scroll mode

**Single page**:
The view mode that shows one page at a time; scrolling past its edge turns the page.
_Avoid_: Page mode, page view

**Page turn**:
Moving to the previous or next page in Single page, so that page replaces the one shown.
_Avoid_: Flip, skip

**Fit width**:
The zoom at which the widest page fills the window's width; it follows the window as it's resized.
_Avoid_: Fit page width, page width

**Fit height**:
The zoom at which the tallest page fills the window's height; it follows the window as it's resized.
_Avoid_: Fit page height, page height

**Fit page**:
The zoom at which every page fits in the window both ways (the lower of Fit width and Fit height); Single page starts with it.
_Avoid_: Fit window, best fit, zoom to fit

**Tool**:
What a drag on a page does: the Hand tool or the Select tool. Independent of the view mode.
_Avoid_: Mode, cursor mode

**Pan**:
To move the view along with the pointer, as if pushing the page around. The Hand tool pans; so do
a middle-button drag and a drag while Space is held, whatever the tool.
_Avoid_: Grab, drag-scroll

**Hand tool**:
The tool with which a drag pans. Holding Space makes it the tool until Space is released.
_Avoid_: Drag mode, pan mode

**Select tool**:
The tool with which a drag selects text.
_Avoid_: Text select mode, text tool

### Text

**Caret**:
A position between two characters of a page's text.
_Avoid_: Cursor, insertion point

**Selection**:
The text a reader has marked, from the caret where it started (the anchor) to the caret where it ends (the focus); it can span pages.
_Avoid_: Highlight, marked text

### Document content

**Annotation**:
Anything attached to a page on top of its content: comments, but also links, form fields drawn on a page and signature fields.
_Avoid_: Markup

**Link**:
An area of a page that leads to a destination in the same document or to a web address when clicked.
_Avoid_: Hyperlink, hotspot

**Destination**:
A place in a document: a page and a position on it. A named destination is one the document gives a name, so links can refer to it by that name.
_Avoid_: Target, anchor

**Outline**:
The document's own table of contents: a tree of titled entries, each leading to a destination,
to a web address, or nowhere (a heading).
_Avoid_: Bookmarks, table of contents, TOC

**Outline entry**:
One titled item of the outline; it can hold further entries and starts open or closed as the document says.
_Avoid_: Bookmark, chapter, node

**Attached file**:
A file the document as a whole carries, not tied to a page. The reader can add or remove one, or save a copy of it, but the viewer never opens it. Not an **Attachment**, which is a comment on a page.
_Avoid_: Embedded file, document attachment, portfolio

### Forms

**Form**:
The fields a document asks its reader to fill in. Some forms are drawn on the document's pages;
others lay themselves out, and show in the form view instead of pages. Once signed in Acrobat,
one of those shows as pages too, but Acrobat still goes by the fields of its template.
_Avoid_: XFA form, AcroForm, fillable PDF

**Form field**:
One place in a form that takes a value: a text, date or time, a choice from a list, a checkbox or
a choice among options. Some form fields sit in a section the form repeats or shows only when
another field's value calls for it.
_Avoid_: Widget, input, control

**Form view**:
What shows in place of the pages for a form that lays itself out: its form fields, text and
sections, in the form's order, not as the pages its readers' Adobe Reader draws.
_Avoid_: Form mode, XFA view

**Usage rights**:
A signature from Adobe in a form that lets Adobe Reader save the form once it's filled in. It
signs the form, not its content, and stays valid only while the form itself is unchanged.
_Avoid_: UR3, Reader extensions, rights signature

### Signatures

**Signature**:
A person's digital signature over the document as it was when they signed, made with the key of
their certificate. Usage rights are not signatures in this sense.
_Avoid_: Digital ID, e-signature, sig

**Signer**:
The person or organization a signature's certificate names. Unless the signer is verified, that
name is only what the certificate claims.
_Avoid_: Author, certificate owner

**Document timestamp**:
A signature from a timestamp service rather than a person, proving the document existed as it
was at that time.
_Avoid_: Timestamp signature, RFC 3161 signature

**Intact**:
A signature whose signed bytes are unchanged and whose signature matches its certificate's key;
it says nothing about who the signer really is.
_Avoid_: Valid, verified, good

**Broken**:
A signature whose signed bytes were changed or whose signature doesn't match its certificate's
key.
_Avoid_: Invalid, failed

**Verified**:
A signer whose certificate the reader trusts, or which was issued, directly or through others, under
one they trust, all valid when the document was signed. It says nothing about the document: the
signature must be intact too. A document timestamp's service is never verified yet.
_Avoid_: Trusted signer, valid, authenticated

**Trusted certificate**:
A certificate the reader chose to rely on to say who signed: an issuer's, which covers everyone
with a certificate issued under it, or a signer's, which covers that certificate alone. Those a
document carries aren't trusted for being there; the reader may choose to trust its signer's. Nor are the
system's, which are there for secure connections; the reader may import an issuer's added to it.
_Avoid_: Trust anchor, root certificate (an issuer's may be another), trust store

**Settings**:
What the reader sets up once for every document, in the Settings dialog: so far the trusted
certificates. Each change counts at once. What the app remembers by itself, such as the last .p12
file, is kept in the settings file but is none of them.
_Avoid_: Preferences, options, configuration

**Signing identity**:
A certificate together with the private key that signs with it, such as one kept in a .p12 file
or on a smart card. Its certificate's subject becomes the signer of what it signs.
_Avoid_: Digital ID, keystore, PFX, key file

**Signature field**:
A place in a document reserved for a signature, visible on a page or not; it is empty until
someone signs in it, and holds one signature at most.
_Avoid_: Signature box, signature slot, unsigned signature

**Placing mode**:
What "Sign…" turns on for the reader to choose where their signature goes: a box dragged on a page
for a visible signature, an empty signature field, or a click for an invisible one. It lies on top
of the tool, which stays chosen, and ends with the choice, Esc or "Sign…" again.
_Avoid_: Sign tool, signing mode

**Signed copy**:
The new file signing makes: the document with every change made so far and the new signature. It
takes the document's place in the window; the original file stays as it was.
_Avoid_: Signed version, export

### Comments

**Comment**:
An annotation a person added for readers, such as a note, a highlight, a text box, a drawing, an
attachment, a stamp or an inserted or replaced text, usually with an author, a date and text. Links, form fields and signature fields are
annotations but not comments.
_Avoid_: Markup annotation, remark

**Note**:
A comment shown on the page as a small icon that holds text.
_Avoid_: Sticky note, text annotation

**Text mark**:
A comment that marks words of the page's text: a highlight, an underline, a squiggly underline or a strike-out. A reader makes one from a selection.
_Avoid_: Text markup

**Text box**:
A comment whose text is written onto the page itself, in a box.
_Avoid_: Free text, typewriter text

**Drawing**:
A comment drawn with a pen: a line, rectangle, oval, polygon, polyline or freehand ink. It reacts
only near its stroke, and inside it only when it's a filled shape.
_Avoid_: Shape annotation, ink annotation, markup

**Attachment**:
A comment shown on the page as an icon that carries a file; its card names the file and its
size. The viewer never opens or saves the file.
_Avoid_: File attachment annotation, paperclip

**Stamp**:
A comment put on the page like a rubber stamp: a label such as "Approved" or "Draft", or a
picture.
_Avoid_: Rubber stamp annotation

**Inserted text**:
A comment that marks, with a small wedge, where text is to go in; its text is what goes there.
_Avoid_: Caret, insertion mark

**Replaced text**:
Inserted text grouped with a strike-out: the struck-out words are to be replaced by its text. It
reacts on both, as one comment.
_Avoid_: Replace text, text edit

**Reply**:
A comment that answers another comment; it shows in that comment's card, never on the page.
_Avoid_: Response, answer

**Group**:
Comments a reviewer joined so that they act as one; the first is the group's head, and the
others take its text and replies.
_Avoid_: Set, bundle

**Review state**:
A reviewer's verdict on a comment: Accepted, Rejected, Cancelled or Completed.
_Avoid_: Status

**Comment list**:
The open document's comments listed in the sidebar, by page and where they sit on it; choosing
one jumps to it and opens its comment card. A reply shows only as its comment's reply count.
_Avoid_: Comments panel, review pane, annotation list

**Comment card**:
The panel that opens beside a comment and shows its author, date, the file it carries (an
attachment's), its text, review states and replies. The reader can change the text there, a text
mark's color, or delete the comment.
_Avoid_: Popup, bubble, balloon

### Navigation

**Jump**:
Moving the view straight to a destination or a chosen page rather than scrolling or turning to it, as when following a link or an outline entry.
_Avoid_: Navigate, go to

**History**:
The places a reader left by jumping in the open document; Back returns to the one before, Forward undoes a Back.
_Avoid_: Navigation stack, back stack

**Sidebar**:
The panel beside the pages, to their left; it switches between page thumbnails, the outline, the comment list, the attached files and the signatures.
The reader drags its edge to make it wider or narrower.
_Avoid_: Panel, drawer, outline view

**Thumbnail**:
A small preview of a page in the sidebar, used to jump to a page and to select, reorder, rotate or delete pages.
_Avoid_: Miniature, page preview, tile

### Encryption

**Password-protected**:
An encrypted document that asks for a password before it opens; an encrypted document without one opens as usual. Either kind is read-only, except for filling in a dynamic form, attaching or removing files and signing, where its permissions or the owner password allow it.
_Avoid_: Locked, secured

**User password**:
The password that opens a password-protected document; the one its readers are given.
_Avoid_: Open password, document password

**Owner password**:
The other password of an encrypted document, kept by whoever encrypted it: it opens the document too, and lifts the permissions the document sets, such as forbidding printing.
_Avoid_: Permissions password, master password

**Unlock**:
To lift an open document's ban on printing by entering its owner password; it lasts until the document is closed, and lifts its ban on signing too, but the document stays read-only. Also to open the file that holds a signing identity with its password.

### Editing

**Read-only**:
A document that cannot be changed in a given way—because it is encrypted (no changes but filling in a dynamic form, attaching or removing files and signing, where its permissions or the owner password allow it), carries a certifying signature (no page edits; comments only if the signature permits them) or shows in the form view (only its form can be filled in and its attached files changed). A dynamic form that isn't supported shows no pages, so its pages and comments can't change; its attached files can. A damaged document that would need a repair but can't have one takes no edits at all.
Printing is a separate permission: an encrypted document can also forbid printing, whether or not it can be changed.
_Avoid_: Locked, protected

**Incremental update**:
Changes appended after a file's original bytes, which stay as they were; a signed document, or one with usage rights, is saved this way, so its signatures stay valid.
_Avoid_: Append, patch

**Repair**:
Writing a damaged document anew before the first edit, with the objects its index (its cross-reference data) leads to and those it uses that were found in the file without it; only for a document whose index leaves out such objects, and only if the reader agrees. A signed or encrypted document, or one with usage rights, can't be repaired and takes no edits then.
_Avoid_: Recovery, fix

**Compacted rewrite**:
A saved file written anew with only what the document still uses, so deleted pages, comments and attached files and earlier revisions are gone from it (ADR 0007); every save of a document that is neither signed, encrypted nor carries usage rights, nor needs a repair it hasn't had, writes one. Printing an encrypted document may make a decrypted one for the print service, which is never saved.
_Avoid_: Full save, clean save, garbage collection
