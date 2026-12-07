//! How a merged form shows in the form view (ADR 0008): what the template says about each
//! node's size, layout, caption, font, control and content, in points. Borders, fills and the
//! form's own typefaces are left out: the form view draws its own controls in the app's font.

use crate::form::{Form, Kind, NodeId, Presence};
use crate::xml::{Content as XmlContent, Xml, XmlId};

/// The size of text a template doesn't give one, in points.
pub const DEFAULT_FONT_SIZE: f32 = 10.0;

/// How a container places what it holds.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Layout {
    /// Each child at its `x`/`y`, in a box of the container's size.
    #[default]
    Position,
    /// Top to bottom.
    Tb,
    /// Left to right, wrapping at the container's width.
    LrTb,
    /// A table's rows, each child of a row in the next column: the columns' widths, None for
    /// one that shares the room the others leave.
    Table(Vec<Option<f32>>),
    /// A row of a table (or, outside one, left to right without wrapping).
    Row,
}

/// Where a caption sits beside its field's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Left,
    Top,
    Right,
    Bottom,
    /// In the field itself: a button's label.
    Inline,
}

/// How text aligns across its box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// A font, as far as the form view uses one: its size in points, whether it's bold or italic,
/// and its color (sRGB; None for the default, black).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Font {
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub color: Option<[u8; 3]>,
}

impl Default for Font {
    fn default() -> Font {
        Font { size: DEFAULT_FONT_SIZE, bold: false, italic: false, color: None }
    }
}

/// Space inside a box's edges, in points.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Margin {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// Text with stretches in other styles: paragraphs and breaks are line breaks in `text`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RichText {
    pub text: String,
    /// Stretches of `text` (byte ranges, in order) that differ from the box's font.
    pub runs: Vec<Run>,
}

/// A stretch of rich text in its own style.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub start: usize,
    pub end: usize,
    /// None for the box's weight; Some(false) unbolds a bold box.
    pub bold: Option<bool>,
    /// None for the box's style.
    pub italic: Option<bool>,
    /// None for the box's size.
    pub size: Option<f32>,
}

/// A field's caption.
#[derive(Debug, Clone, PartialEq)]
pub struct Caption {
    pub text: RichText,
    pub placement: Placement,
    /// How much of the field it takes across (left, right) or down (top, bottom); None for
    /// as much as its text needs.
    pub reserve: Option<f32>,
    pub font: Font,
    pub presence: Presence,
}

/// What the template says about how a node shows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Look {
    /// Where it sits in a positioned container.
    pub x: Option<f32>,
    pub y: Option<f32>,
    /// Its size; None where it grows with what it holds.
    pub w: Option<f32>,
    pub h: Option<f32>,
    pub min_w: Option<f32>,
    pub min_h: Option<f32>,
    /// Which point of its box `x`/`y` place (`anchorType`): fractions of its width and
    /// height, `[0, 0]` for the top left.
    pub anchor: [f32; 2],
    /// For a container.
    pub layout: Layout,
    pub margin: Margin,
    pub font: Font,
    pub align: Align,
    pub caption: Option<Caption>,
    /// A field's fill color (sRGB), its widget's border's or else its own; None for none.
    pub fill: Option<[u8; 3]>,
}

/// What a draw shows.
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    None,
    Text(RichText),
    /// An embedded image's bytes (GIF, JPEG or PNG).
    Image(Vec<u8>),
    /// A line from the top left of the box (inside its margin) to the bottom right, or from the
    /// bottom left to the top right if `rising`.
    Line {
        rising: bool,
    },
}

/// What a field takes its value with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// Text; a comb field has a number of cells, one character each.
    Text {
        multi_line: bool,
        comb: Option<usize>,
    },
    DateTime,
    Numeric,
    /// A dropdown list.
    Choice,
    /// A checkbox, or a radio button if `round`.
    Check {
        round: bool,
    },
    Button,
    /// Image and signature fields, shown as placeholders.
    Image,
    Signature,
}

/// The first page area's content, which shows once above the form: the nodes that lie above
/// its content area, and where.
#[derive(Debug, Clone, PartialEq)]
pub struct Header {
    /// From the topmost node's top to the content area's.
    pub height: f32,
    /// Each node and where its box starts, from the content area's left edge and the header's
    /// top.
    pub items: Vec<(NodeId, [f32; 2])>,
}

/// Measurement `value` (`10mm`, `0.5in`, `12pt`, `1cm`; inches without a unit) in points.
pub(crate) fn points(value: &str) -> Option<f32> {
    let v = value.trim();
    let split = v.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(v.len());
    let number: f32 = v[..split].trim().parse().ok()?;
    let per = match &v[split..] {
        "" | "in" => 72.0,
        "mm" => 72.0 / 25.4,
        "cm" => 72.0 / 2.54,
        "pt" => 1.0,
        "mp" => 0.001,
        _ => return None,
    };
    Some(number * per).filter(|p| p.is_finite())
}

/// The anchor `anchorType` names, as fractions of a box's width and height.
fn anchor(value: Option<&str>) -> [f32; 2] {
    let Some(v) = value else { return [0.0, 0.0] };
    let fraction = |s: &str, start: &str, middle: &str| {
        if s.starts_with(start) {
            0.0
        } else if s.starts_with(middle) {
            0.5
        } else {
            1.0
        }
    };
    // `topLeft`, `middleCenter`, `bottomRight`…: the vertical part, then the horizontal one.
    let split = v.find(|c: char| c.is_ascii_uppercase()).unwrap_or(v.len());
    let (vertical, horizontal) = v.split_at(split);
    [fraction(horizontal, "Left", "Center"), fraction(vertical, "top", "middle")]
}

impl Look {
    /// Where its box's top left lies in a positioned container: its `x`/`y` less what its
    /// anchor puts before them (a box without a size counts as empty).
    pub fn start(&self) -> [f32; 2] {
        let size = [self.w.or(self.min_w).unwrap_or(0.0), self.h.or(self.min_h).unwrap_or(0.0)];
        [self.x.unwrap_or(0.0) - self.anchor[0] * size[0], self.y.unwrap_or(0.0) - self.anchor[1] * size[1]]
    }
}

impl Form {
    /// How node `id` shows.
    pub fn look(&self, id: NodeId) -> Look {
        let t = self.node(id).template;
        let tpl = self.template();
        let length = |a: &str| tpl.attr(t, a).and_then(points);
        let layout = match tpl.attr(t, "layout") {
            Some("tb") => Layout::Tb,
            Some("lr-tb") => Layout::LrTb,
            Some("row") => Layout::Row,
            Some("table") => Layout::Table(
                tpl.attr(t, "columnWidths")
                    .unwrap_or_default()
                    .split_whitespace()
                    .map(|w| points(w).filter(|&p| p >= 0.0))
                    .collect(),
            ),
            _ => Layout::Position,
        };
        let font = font(tpl, t, Font::default());
        let kind = self.node(id).kind;
        let caption = (kind == Kind::Field || kind == Kind::ExclGroup).then(|| self.caption(t, font)).flatten();
        Look {
            x: length("x"),
            y: length("y"),
            w: length("w"),
            h: length("h"),
            min_w: length("minW"),
            min_h: length("minH"),
            anchor: anchor(tpl.attr(t, "anchorType")),
            layout,
            margin: margin(tpl, tpl.child(t, "margin")),
            font,
            align: tpl.child(t, "para").map_or(Align::Left, |p| match tpl.attr(p, "hAlign") {
                Some("center") => Align::Center,
                Some("right") => Align::Right,
                _ => Align::Left,
            }),
            caption,
            fill: (kind == Kind::Field).then(|| field_fill(tpl, t)).flatten(),
        }
    }

    /// Template field `t`'s caption, `font` the field's.
    fn caption(&self, t: XmlId, font: Font) -> Option<Caption> {
        let tpl = self.template();
        let c = tpl.child(t, "caption")?;
        let text = tpl.child(c, "value").map(|v| value_text(tpl, v)).unwrap_or_default();
        let button = self.control_of(t) == Control::Button;
        let placement = match tpl.attr(c, "placement") {
            _ if button => Placement::Inline,
            Some("top") => Placement::Top,
            Some("right") => Placement::Right,
            Some("bottom") => Placement::Bottom,
            _ => Placement::Left,
        };
        Some(Caption {
            text,
            placement,
            reserve: tpl.attr(c, "reserve").and_then(points).filter(|&r| r >= 0.0),
            font: font_of(tpl, tpl.child(c, "font"), font),
            presence: Presence::parse(tpl.attr(c, "presence")),
        })
    }

    /// What field `id` takes its value with; None for other nodes.
    pub fn control(&self, id: NodeId) -> Option<Control> {
        (self.node(id).kind == Kind::Field).then(|| self.control_of(self.node(id).template))
    }

    /// What template field `t` takes its value with.
    fn control_of(&self, t: XmlId) -> Control {
        let tpl = self.template();
        let ui = tpl.child(t, "ui").and_then(|u| tpl.children(u).find(|&c| tpl.name(c) != "picture"));
        match ui.map(|u| (u, tpl.name(u))) {
            Some((_, "dateTimeEdit")) => Control::DateTime,
            Some((_, "numericEdit")) => Control::Numeric,
            Some((_, "choiceList")) => Control::Choice,
            Some((u, "checkButton")) => Control::Check { round: tpl.attr(u, "shape") == Some("round") },
            Some((_, "button")) => Control::Button,
            Some((_, "imageEdit")) => Control::Image,
            Some((_, "signature")) => Control::Signature,
            Some((u, _)) => Control::Text {
                multi_line: tpl.attr(u, "multiLine") == Some("1"),
                comb: tpl
                    .child(u, "comb")
                    .map(|c| tpl.attr(c, "numberOfCells").and_then(|n| n.trim().parse().ok()).unwrap_or(0)),
            },
            None => Control::Text { multi_line: false, comb: None },
        }
    }

    /// Is checkbox or radio button `id` on: its value (or, in a group, the group's) is its first
    /// item, `1` if it has none?
    pub fn is_on(&self, id: NodeId) -> bool {
        let on = self.items(id).into_iter().next().map_or_else(|| "1".to_string(), |(_, saved)| saved);
        let holder = match self.node(id).parent {
            Some(p) if self.node(p).kind == Kind::ExclGroup => p,
            _ => id,
        };
        self.value(holder).is_some_and(|v| v == on)
    }

    /// What draw `id` shows (a field's own value is [`Form::formatted_value`]).
    pub fn content(&self, id: NodeId) -> Content {
        let tpl = self.template();
        let t = self.node(id).template;
        let Some(value) = tpl.child(t, "value") else { return Content::None };
        let Some(c) = tpl.children(value).next() else { return Content::None };
        match tpl.name(c) {
            "line" => Content::Line { rising: tpl.attr(c, "slope") == Some("/") },
            "image" => {
                use base64::Engine as _;
                let text: String = tpl.text(c).chars().filter(|c| !c.is_whitespace()).collect();
                match base64::engine::general_purpose::STANDARD.decode(text) {
                    Ok(data) if !data.is_empty() => Content::Image(data),
                    _ => Content::None,
                }
            }
            _ => Content::Text(value_text(tpl, value)),
        }
    }

    /// The width of the form's body: its first page area's content area, else its root
    /// subform's, else A4's less margins.
    pub fn width(&self) -> f32 {
        let tpl = self.template();
        let content_area = self.first_page_area().and_then(|p| tpl.child(self.node(p).template, "contentArea"));
        content_area
            .and_then(|c| tpl.attr(c, "w"))
            .or_else(|| tpl.attr(self.node(self.root()).template, "w"))
            .and_then(points)
            .unwrap_or(180.0 * 72.0 / 25.4)
    }

    /// The first page area's content above its content area; None if it has none.
    pub fn header(&self) -> Option<Header> {
        let tpl = self.template();
        let page = self.first_page_area()?;
        let area = tpl.child(self.node(page).template, "contentArea")?;
        let [left, top] = ["x", "y"].map(|a| tpl.attr(area, a).and_then(points).unwrap_or(0.0));
        let mut items = Vec::new();
        self.positioned_items(page, [0.0, 0.0], top, &mut items);
        if items.is_empty() {
            return None;
        }
        let first = items.iter().map(|(_, [_, y])| *y).fold(f32::INFINITY, f32::min);
        // Down to the content area, or further for what reaches below it.
        let bottom = items
            .iter()
            .map(|&(id, [_, y])| {
                let look = self.look(id);
                y + look.h.or(look.min_h).unwrap_or(0.0)
            })
            .fold(top, f32::max);
        Some(Header {
            height: bottom - first,
            items: items.into_iter().map(|(id, [x, y])| (id, [x - left, y - first])).collect(),
        })
    }

    /// The shown nodes in positioned container `id`, whose box starts at `at` (page points),
    /// that start above `bottom`, with where they start; looking into positioned subforms.
    fn positioned_items(&self, id: NodeId, at: [f32; 2], bottom: f32, out: &mut Vec<(NodeId, [f32; 2])>) {
        for &c in &self.node(id).children {
            let node = self.node(c);
            if !node.presence.takes_room() {
                continue;
            }
            let look = self.look(c);
            let [x, y] = look.start();
            let start = [at[0] + x, at[1] + y];
            if node.kind == Kind::Subform && look.layout == Layout::Position {
                self.positioned_items(c, start, bottom, out);
            } else if start[1] < bottom {
                out.push((c, start));
            }
        }
    }

    /// The first page area of the root's page set.
    fn first_page_area(&self) -> Option<NodeId> {
        let root = self.node(self.root());
        let set = root.children.iter().copied().find(|&c| self.node(c).kind == Kind::PageSet)?;
        self.node(set).children.iter().copied().find(|&c| self.node(c).kind == Kind::PageArea)
    }
}

/// The font of template element `t`: its `<font>` over `inherited`.
fn font(tpl: &Xml, t: XmlId, inherited: Font) -> Font {
    font_of(tpl, tpl.child(t, "font"), inherited)
}

/// Font element `f` over `inherited`.
fn font_of(tpl: &Xml, f: Option<XmlId>, inherited: Font) -> Font {
    let Some(f) = f else { return inherited };
    Font {
        // A size without a unit is in points here, not inches.
        size: tpl
            .attr(f, "size")
            .and_then(|s| s.trim().parse().ok().or_else(|| points(s)))
            .filter(|&s: &f32| s > 0.0)
            .unwrap_or(inherited.size),
        bold: tpl.attr(f, "weight").map_or(inherited.bold, |w| w == "bold"),
        italic: tpl.attr(f, "posture").map_or(inherited.italic, |p| p == "italic"),
        color: fill_color(tpl, Some(f)).or(inherited.color),
    }
}

/// Template field `t`'s fill color: its widget's border's (`<ui><textEdit><border><fill>`), else
/// its own border's.
fn field_fill(tpl: &Xml, t: XmlId) -> Option<[u8; 3]> {
    // The widget is `<ui>`'s child other than its `<picture>`.
    let widget = tpl.child(t, "ui").and_then(|u| tpl.children(u).find(|&c| tpl.name(c) != "picture"));
    let border_fill = |e: Option<XmlId>| {
        let border = tpl.child(e?, "border").filter(|&b| tpl.attr(b, "presence").is_none_or(|p| p == "visible"))?;
        fill_color(tpl, Some(border))
    };
    border_fill(widget).or_else(|| border_fill(Some(t)))
}

/// The color of element `e`'s `<fill>`: its `<color value="r,g,b">`; None without one.
fn fill_color(tpl: &Xml, e: Option<XmlId>) -> Option<[u8; 3]> {
    let color = tpl.child(tpl.child(e?, "fill")?, "color")?;
    let mut parts = tpl.attr(color, "value")?.split(',').map(|p| p.trim().parse::<u8>().ok());
    let rgb = [parts.next()??, parts.next()??, parts.next()??];
    Some(rgb)
}

/// Margin element `m`'s insets.
fn margin(tpl: &Xml, m: Option<XmlId>) -> Margin {
    let Some(m) = m else { return Margin::default() };
    let inset = |a: &str| tpl.attr(m, a).and_then(points).unwrap_or(0.0).max(0.0);
    Margin {
        left: inset("leftInset"),
        top: inset("topInset"),
        right: inset("rightInset"),
        bottom: inset("bottomInset"),
    }
}

/// The text in `<value>` element `value`: plain text, or rich text from `exData`.
fn value_text(tpl: &Xml, value: XmlId) -> RichText {
    let Some(c) = tpl.children(value).next() else { return RichText::default() };
    if tpl.name(c) != "exData" || tpl.attr(c, "contentType") == Some("text/plain") {
        return RichText { text: tpl.text(c), runs: Vec::new() };
    }
    let mut rich = RichText::default();
    let body = tpl.children(c).next();
    if let Some(body) = body {
        rich_text(tpl, body, Style::default(), &mut rich);
    }
    // Paragraphs end with a break; the last one's isn't needed.
    while rich.text.ends_with('\n') {
        rich.text.pop();
    }
    rich.runs.retain_mut(|r| {
        r.end = r.end.min(rich.text.len());
        r.start < r.end
    });
    rich
}

/// A stretch of rich text's style.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Style {
    bold: Option<bool>,
    italic: Option<bool>,
    size: Option<f32>,
    /// `xfa-spacerun:yes`: whitespace as written, not collapsed.
    spacerun: bool,
}

impl Style {
    /// This style with CSS declarations `css` (`font-weight:bold; font-size:9pt`) over it.
    fn with(mut self, css: &str) -> Style {
        for decl in css.split(';') {
            let Some((key, value)) = decl.split_once(':') else { continue };
            let value = value.trim();
            match key.trim() {
                "font-weight" => self.bold = Some(value == "bold" || value.parse::<u32>().is_ok_and(|w| w >= 600)),
                "font-style" => self.italic = Some(value == "italic" || value == "oblique"),
                "xfa-spacerun" => self.spacerun = value == "yes",
                "font-size" => self.size = points(value).or(self.size),
                _ => {}
            }
        }
        self
    }
}

/// Appends rich text element `e`'s text to `out`, in style `style` and its own.
fn rich_text(tpl: &Xml, e: XmlId, style: Style, out: &mut RichText) {
    let style = style.with(tpl.attr(e, "style").unwrap_or_default());
    let paragraph = tpl.name(e) == "p";
    if tpl.name(e) == "br" {
        out.text.push('\n');
        return;
    }
    for content in &tpl.get(e).children {
        match content {
            XmlContent::Text(text) if style.spacerun => {
                let start = out.text.len();
                out.text.extend(text.chars().map(|c| if c.is_whitespace() { ' ' } else { c }));
                push_run(out, start, style);
            }
            XmlContent::Text(text) => {
                // Whitespace runs as HTML collapses them.
                let mut collapsed = String::new();
                for (i, word) in text.split_whitespace().enumerate() {
                    if i > 0 {
                        collapsed.push(' ');
                    }
                    collapsed.push_str(word);
                }
                if text.starts_with(char::is_whitespace) && !out.text.is_empty() && !out.text.ends_with([' ', '\n']) {
                    collapsed.insert(0, ' ');
                }
                if text.ends_with(char::is_whitespace) && !collapsed.is_empty() && !collapsed.ends_with(' ') {
                    collapsed.push(' ');
                }
                let start = out.text.len();
                out.text.push_str(&collapsed);
                push_run(out, start, style);
            }
            XmlContent::Element(child) => rich_text(tpl, *child, style, out),
        }
    }
    if paragraph {
        out.text.push('\n');
    }
}

/// A run for `out`'s text from `start` on, unless it's empty or in the box's style.
fn push_run(out: &mut RichText, start: usize, style: Style) {
    let end = out.text.len();
    if end > start && (style.bold, style.italic, style.size) != (None, None, None) {
        out.runs.push(Run { start, end, bold: style.bold, italic: style.italic, size: style.size });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::form::Packets;

    /// The form of a template whose root subform `F` holds `body`.
    fn form(body: &str) -> Form {
        let template = format!(
            r#"<template xmlns="http://www.xfa.org/schema/xfa-template/2.8/"><subform name="F">{body}</subform></template>"#
        );
        Form::read(&Packets { template: template.as_bytes(), ..Packets::default() }).unwrap()
    }

    #[test]
    fn a_positioned_box_starts_where_its_anchor_puts_it() {
        let f = form(
            r#"<subform w="100pt" h="50pt"><draw name="C" x="50pt" y="20pt" w="20pt" h="10pt" anchorType="middleCenter"/>
               <draw name="L" x="10pt" y="20pt" w="20pt" h="10pt" anchorType="middleLeft"/>
               <draw name="T" x="10pt" y="20pt" w="20pt" h="10pt"/>
               <draw name="R" x="90pt" y="40pt" w="20pt" h="10pt" anchorType="bottomRight"/></subform>"#,
        );
        let start = |p: &str| f.look(f.resolve(p).unwrap()).start();
        assert_eq!(start("F.C"), [40.0, 15.0]);
        assert_eq!(start("F.L"), [10.0, 15.0]);
        assert_eq!(start("F.T"), [10.0, 20.0], "top left by default");
        assert_eq!(start("F.R"), [70.0, 30.0]);
    }

    #[test]
    fn the_header_reaches_down_to_what_starts_above_the_content_area() {
        let f = form(
            r#"<pageSet><pageArea name="P"><contentArea x="10pt" y="40pt" w="200pt" h="400pt"/>
               <draw name="Tall" x="10pt" y="20pt" w="50pt" h="30pt"/><draw name="Foot" x="10pt" y="500pt" w="50pt" h="10pt"/>
               </pageArea></pageSet>"#,
        );
        let header = f.header().unwrap();
        assert_eq!(header.height, 30.0, "to the tall draw's bottom, below the content area's top");
        assert_eq!(header.items.len(), 1, "not the footer");
    }

    #[test]
    fn rich_text_keeps_spaces_between_runs_and_can_unbold() {
        let f = form(
            r#"<draw name="D"><font weight="bold"/><value><exData contentType="text/html"><body xmlns="http://www.w3.org/1999/xhtml"><p><span>a</span> <span style="font-weight:normal">b</span><span style="xfa-spacerun:yes">  </span>c</p></body></exData></value></draw>"#,
        );
        let Content::Text(t) = f.content(f.resolve("F.D").unwrap()) else { panic!("text") };
        assert_eq!(t.text, "a b  c", "one space between spans; a space run kept");
        let b = t.runs.iter().find(|r| &t.text[r.start..r.end] == "b").unwrap();
        assert_eq!(b.bold, Some(false), "font-weight:normal unbolds a bold box");
    }

    #[test]
    fn a_font_has_its_fill_color_and_a_field_its_widgets_fill() {
        let f = form(
            r#"<font><fill><color value="218,218,218"/></fill></font>
               <draw name="D"><value><text>x</text></value></draw>
               <field name="W"><ui><picture>text{9}</picture><textEdit><border><fill><color value="223, 238, 233"/></fill></border></textEdit></ui></field>
               <field name="O"><ui><textEdit/></ui><border><fill><color value="0,92,153"/></fill></border></field>
               <field name="H"><ui><textEdit><border presence="hidden"><fill><color value="1,2,3"/></fill></border></textEdit></ui></field>
               <field name="N"><ui><textEdit><border><fill/></border></textEdit></ui></field>"#,
        );
        let look = |p: &str| f.look(f.resolve(p).unwrap());
        assert_eq!(look("F").font.color, Some([218, 218, 218]));
        assert_eq!(look("F.D").font.color, None, "a font isn't inherited across the template here");
        assert_eq!(look("F.W").fill, Some([223, 238, 233]), "the widget's border, past the edit picture");
        assert_eq!(look("F.O").fill, Some([0, 92, 153]), "else the field's own border");
        assert_eq!(look("F.H").fill, None, "a hidden border fills nothing");
        assert_eq!(look("F.N").fill, None, "a fill without a color");
        assert_eq!(look("F.D").fill, None, "a draw has none");
    }
}
