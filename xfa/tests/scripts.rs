//! The form's scripts (spec "Scripts"): run in Boa on the merged form, through the minimal
//! object model, on the events the form view sends.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

mod common;

use common::named_children;
use pdfcore::Document;
use xfa::{DATA_NAMESPACE, Form, Mail, Outcome, Packets, Presence, Request};

/// The test form (`fixtures/viewer-test-form.pdf`) with its scripts, opened.
fn fixture() -> Form {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/viewer-test-form.pdf");
    let doc = Document::open(Arc::new(std::fs::read(path).unwrap())).unwrap();
    let p = doc.form_packets().unwrap().unwrap();
    let mut form = Form::read(&Packets {
        template: p.get("template").unwrap(),
        datasets: p.get("datasets"),
        form: p.get("form"),
        locale_set: p.get("localeSet"),
    })
    .unwrap();
    assert!(form.open().errors.is_empty());
    form
}

/// The form of a template whose root subform `F` holds `body`, with data `data` (under
/// `xfa:data`), and its scripts, opened.
fn inline(body: &str, data: &str) -> (Form, Outcome) {
    let template = format!(
        r#"<template xmlns="http://www.xfa.org/schema/xfa-template/2.8/"><subform name="F" layout="tb">{body}</subform></template>"#
    );
    let datasets = format!(r#"<xfa:datasets xmlns:xfa="{DATA_NAMESPACE}"><xfa:data>{data}</xfa:data></xfa:datasets>"#);
    let mut form = Form::read(&Packets {
        template: template.as_bytes(),
        datasets: Some(datasets.as_bytes()),
        ..Packets::default()
    })
    .unwrap()
    .time_limit(Duration::from_millis(300));
    let outcome = form.open();
    (form, outcome)
}

fn at(form: &Form, path: &str) -> xfa::NodeId {
    form.resolve(path).unwrap_or_else(|| panic!("no node {path}"))
}

fn presence(form: &Form, path: &str) -> Presence {
    form.node(at(form, path)).presence
}

fn value(form: &Form, path: &str) -> Option<String> {
    form.value(at(form, path))
}

#[test]
fn choosing_an_item_runs_the_change_script_that_shows_a_section() {
    let mut form = fixture();
    let mode = at(&form, "Form1.Travel.Mode");
    let out = form.choose(mode, Some("train".into()));
    assert!(out.changed);
    assert!(out.errors.is_empty());
    assert_eq!(value(&form, "Form1.Travel.Mode").as_deref(), Some("train"));
    assert_eq!(presence(&form, "Form1.Travel.Address"), Presence::Hidden);
    let out = form.choose(mode, Some("other".into()));
    assert!(out.changed);
    assert_eq!(presence(&form, "Form1.Travel.Address"), Presence::Visible);
    assert!(out.errors.is_empty());
}

fn trips(form: &Form) -> usize {
    named_children(form, form.root(), "Trip").len()
}

#[test]
fn the_plus_and_minus_buttons_add_and_remove_instances_within_occur() {
    let mut form = fixture();
    let (add, remove) = (at(&form, "Form1.AddTrip"), at(&form, "Form1.RemoveTrip"));
    for _ in 0..5 {
        assert!(form.press(add).errors.is_empty());
    }
    assert_eq!(trips(&form), 3, "max 3");
    let last = at(&form, "Form1.Trip[2].Place");
    assert!(form.commit_text(last, "Paris").errors.is_empty());
    let data = String::from_utf8(form.saved_packets().datasets).unwrap();
    assert_eq!(data.matches("<Trip>").count() + data.matches("<Trip/>").count(), 3, "a data group each: {data}");
    for _ in 0..5 {
        assert!(form.press(remove).errors.is_empty());
    }
    assert_eq!(trips(&form), 0, "min 0");
    let data = String::from_utf8(form.saved_packets().datasets).unwrap();
    assert!(!data.contains("Trip"), "their data gone too: {data}");
}

/// A table of transparent rows (their fields flat in `F`'s data, as the travel-expense form's
/// meals) with the designer's insert button in each row: it adds a row below its own, up to 3.
const ROWS: &str = r#"<subform name="Table" layout="table"><bind match="none"/>
  <subform name="Row" layout="row"><bind match="none"/><occur max="3"/>
    <field name="Day"><ui><textEdit/></ui></field>
    <subform><subform>
      <field name="Insert"><ui><button/></ui><bind match="none"/>
        <event activity="click"><script contentType="application/x-javascript">
          var oWrapper = this.parent.parent;
          var oTargetSubform = oWrapper.parent;
          var oManager = oTargetSubform.instanceManager;
          var nMaxCount = oManager.occur.max;
          var nSubCount = oManager.count;
          if ((nMaxCount == "-1") || (nSubCount &lt; nMaxCount)) {
            var oNewInstance = oManager.addInstance(1);
            xfa.form.recalculate(1);
            oManager.moveInstance(oNewInstance.index, oTargetSubform.index + 1);
          } else {
            xfa.host.messageBox("Maximum reached", "Insert Item", 3);
          }
        </script></event>
      </field>
    </subform></subform>
  </subform>
</subform>"#;

#[test]
fn a_row_inserted_below_its_own_takes_its_place_in_the_data_too() {
    let (mut form, opening) = inline(ROWS, "<F><Day>mon</Day><Day>tue</Day></F>");
    assert!(opening.errors.is_empty());
    let days = |form: &Form| -> Vec<Option<String>> {
        let table = at(form, "F.Table");
        named_children(form, table, "Row").into_iter().map(|r| form.value(named_children(form, r, "Day")[0])).collect()
    };
    assert_eq!(days(&form), [Some("mon".into()), Some("tue".into())]);
    let insert = at(&form, "F.Table.Row[0].Insert");
    let first = form.press(insert);
    assert!(first.errors.is_empty());
    assert!(first.messages.is_empty());
    assert_eq!(days(&form), [Some("mon".into()), None, Some("tue".into())], "below the first");
    let data = String::from_utf8(form.saved_packets().datasets).unwrap();
    assert!(data.contains("<Day>mon</Day><Day/><Day>tue</Day>"), "{data}");
    let insert = at(&form, "F.Table.Row[0].Insert");
    let second = form.press(insert);
    assert_eq!(days(&form).len(), 3, "max 3");
    assert_eq!(second.messages.len(), 1);
    assert_eq!(
        (second.messages[0].title.as_str(), second.messages[0].text.as_str()),
        ("Insert Item", "Maximum reached")
    );
    assert!(second.errors.is_empty());
}

#[test]
fn calculations_fill_fields_after_a_change() {
    let mut form = fixture();
    assert_eq!(value(&form, "Form1.Travel.Documents").as_deref(), Some("Ticket"));
    let mode = at(&form, "Form1.Travel.Mode");
    form.choose(mode, Some("car".into()));
    assert_eq!(value(&form, "Form1.Travel.Documents").as_deref(), Some("Logbook"));

    // A calculation that's one expression gives the value; one on another calculated field
    // follows it in the same change, whatever their order.
    let body = r#"
      <field name="Total"><ui><numericEdit/></ui><value><integer/></value>
        <calculate><script contentType="application/x-javascript">Twice.rawValue + 1</script></calculate></field>
      <field name="Twice"><ui><numericEdit/></ui><value><integer/></value>
        <calculate><script contentType="application/x-javascript">A.rawValue * 2;</script></calculate></field>
      <field name="A"><ui><numericEdit/></ui><value><integer/></value></field>
      <field name="Off"><ui><textEdit/></ui>
        <calculate override="disabled"><script contentType="application/x-javascript">"never"</script></calculate></field>"#;
    let (mut form, opening) = inline(body, "<F><A>1</A></F>");
    assert!(opening.errors.is_empty());
    assert_eq!(value(&form, "F.Total").as_deref(), Some("3"), "calculated when the form opens");
    let a = at(&form, "F.A");
    let out = form.commit_text(a, "5");
    assert_eq!(value(&form, "F.Twice").as_deref(), Some("10"));
    assert_eq!(value(&form, "F.Total").as_deref(), Some("11"));
    assert_eq!(value(&form, "F.Off").as_deref(), Some("never"), "override is about the reader's typing");
    assert!(out.errors.is_empty());
}

/// Buttons whose scripts set `Out`, then fail: by throwing, by calling what isn't there, or by
/// never ending; and one that works.
const FAILING: &str = r#"
  <field name="Out"><ui><textEdit/></ui></field>
  <field name="Throws"><ui><button/></ui><bind match="none"/>
    <event activity="click"><script contentType="application/x-javascript">Out.rawValue = "thrown"; throw new Error("broken");</script></event></field>
  <field name="Missing"><ui><button/></ui><bind match="none"/>
    <event activity="click"><script contentType="application/x-javascript">Out.rawValue = "missing"; xfa.host.gotoURL("x");</script></event></field>
  <field name="Endless"><ui><button/></ui><bind match="none"/>
    <event activity="click"><script contentType="application/x-javascript">Out.rawValue = "endless"; while (true) {}</script></event></field>
  <field name="Slow"><ui><button/></ui><bind match="none"/>
    <event activity="click"><script contentType="application/x-javascript">Out.rawValue = "slow";
      function f() { for (var i = 0; i &lt; 100000; i++) {} }
      for (var j = 0; j &lt; 100000; j++) f();</script></event></field>
  <field name="Works"><ui><button/></ui><bind match="none"/>
    <event activity="click"><script contentType="application/x-javascript">Out.rawValue = "works";</script></event></field>"#;

#[test]
fn a_failing_script_is_stopped_and_logged_and_the_form_stays_usable() {
    let (mut form, _) = inline(FAILING, "<F/>");
    let buttons = [("Throws", "thrown"), ("Missing", "missing"), ("Endless", "endless"), ("Slow", "slow")];
    for (button, set) in buttons {
        let id = at(&form, &format!("F.{button}"));
        let out = form.press(id);
        assert_eq!(value(&form, "F.Out").as_deref(), Some(set), "what it did before it failed stays");
        let errors = out.errors;
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].starts_with(&format!("F.{button}.#event.#script: ")), "its place: {errors:?}");
        if button == "Slow" {
            assert!(errors[0].ends_with("stopped after 300 ms"), "by the time limit: {errors:?}");
        }
    }
    let works = at(&form, "F.Works");
    let out = form.press(works);
    assert_eq!(value(&form, "F.Out").as_deref(), Some("works"), "scripts still run after an endless one");
    assert!(out.errors.is_empty());
}

/// Buttons calling `app.execMenuItem`: Add file… (after setting `Out`), and an item the viewer
/// doesn't know.
const MENU_ITEMS: &str = r#"
  <field name="Out"><ui><textEdit/></ui></field>
  <field name="AddFile"><ui><button/></ui><bind match="none"/>
    <event activity="click"><script contentType="application/x-javascript">app.execMenuItem("AddFileAttachment"); Out.rawValue = "asked";</script></event></field>
  <field name="Print"><ui><button/></ui><bind match="none"/>
    <event activity="click"><script contentType="application/x-javascript">app.execMenuItem("Print");</script></event></field>"#;

#[test]
fn a_script_asking_for_add_file_yields_the_request_once_it_has_run() {
    let (mut form, opening) = inline(MENU_ITEMS, "<F/>");
    assert!(opening.requests.is_empty());
    let add = at(&form, "F.AddFile");
    let out = form.press(add);
    assert_eq!(value(&form, "F.Out").as_deref(), Some("asked"), "the script goes on");
    assert_eq!(out.requests, [Request::AddFileAttachment]);
    assert!(out.errors.is_empty());
}

#[test]
fn a_script_object_asking_for_add_file_asks_once_not_again_after_a_script_stopped_by_time() {
    let body = format!(
        r#"<variables><script name="Asks" contentType="application/x-javascript">app.execMenuItem("AddFileAttachment");</script></variables>{FAILING}"#
    );
    let (mut form, opening) = inline(&body, "<F/>");
    assert_eq!(opening.requests, [Request::AddFileAttachment], "as it's defined");
    let slow = at(&form, "F.Slow");
    let out = form.press(slow);
    assert_eq!(out.errors.len(), 1);
    assert!(out.requests.is_empty(), "not when it's defined again");
}

#[test]
fn a_menu_item_the_viewer_doesnt_know_is_a_script_error() {
    let (mut form, _) = inline(MENU_ITEMS, "<F/>");
    let print = at(&form, "F.Print");
    let out = form.press(print);
    assert!(out.requests.is_empty());
    let errors = out.errors;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("F.Print.#event.#script: ") && errors[0].contains("Print"), "{errors:?}");
}

const MAIL: &str = r#"
  <field name="Day"><ui><dateTimeEdit/></ui><value><date>2026-12-04</date></value>
    <format><picture>date{DD.MM.YYYY}</picture></format></field>
  <field name="Place"><ui><textEdit/></ui><value><text>Berlin</text></value></field>
  <field name="Send"><ui><button/></ui><bind match="none"/>
    <event activity="click"><script contentType="application/x-javascript">
      event.target.mailDoc({bUI: true, cTo: "", cSubject: "Trip " + Day.formattedValue + " " + Place.rawValue,
        cMsg: "Dear all,\nsee the form."});
    </script></event></field>
  <field name="Plain"><ui><button/></ui><bind match="none"/>
    <event activity="click"><script contentType="application/x-javascript">
      event.target.mailDoc(new Boolean(false), "a@b.com; c@d.org,", "e@f.net", null, "Subject");
    </script></event></field>"#;

#[test]
fn mail_doc_from_one_object_is_a_request_with_its_fields() {
    let (mut form, _) = inline(MAIL, "<F/>");
    let send = at(&form, "F.Send");
    let out = form.press(send);
    assert!(out.errors.is_empty());
    let mail = Mail {
        subject: "Trip 04.12.2026 Berlin".into(),
        body: "Dear all,\nsee the form.".into(),
        ..Default::default()
    };
    assert_eq!(out.requests, [Request::MailDoc(mail)], "no address: an empty cTo is none");
}

#[test]
fn mail_doc_with_arguments_in_order_splits_the_address_lists() {
    let (mut form, _) = inline(MAIL, "<F/>");
    let plain = at(&form, "F.Plain");
    let out = form.press(plain);
    assert!(out.errors.is_empty());
    let mail = Mail {
        to: vec!["a@b.com".into(), "c@d.org".into()],
        cc: vec!["e@f.net".into()],
        subject: "Subject".into(),
        ..Default::default()
    };
    assert_eq!(out.requests, [Request::MailDoc(mail)], "bUI an object, and false: no different");
}

/// What the two target forms' scripts do, in small.
const IDIOMS: &str = r#"
  <event activity="docReady" ref="$host"><script contentType="application/x-javascript">event.target.zoom = 100; app.runtimeHighlight = false; xfa.form.execValidate();</script></event>
  <subform name="Goals" layout="tb">
    <subform><field name="_1"><ui><textEdit/></ui><bind match="none"/><value><text>Goals</text></value></field></subform>
    <subform name="Table1" layout="table"><subform name="Row1" layout="row"><occur max="-1"/>
      <field name="Goal"><ui><textEdit/></ui>
        <event activity="enter"><script contentType="application/x-javascript">this.font.posture = "normal"; this.font.fill.color.value = "0,0,0";</script></event>
      </field>
    </subform></subform>
    <subform name="More"><field name="Add"><ui><button/></ui><bind match="none"/>
      <event activity="mouseDown"><script contentType="application/x-javascript">Table1._Row1.addInstance(1)</script></event>
    </field></subform>
  </subform>
  <subform name="Contents"><field name="_1"><ui><textEdit/></ui><bind match="none"/>
    <calculate><script contentType="application/x-javascript">this.rawValue = xfa.resolveNode("Goals.#subform._1").rawValue + " " + xfa.layout.page(this) + "/" + xfa.layout.pageCount()</script></calculate>
  </field></subform>
  <subform name="Trip">
    <field name="Start"><ui><dateTimeEdit/></ui><value><date/></value>
      <event activity="exit"><script contentType="application/x-javascript">if (this.resolveNode("$").rawValue != null) { this.resolveNode("Meals.Day").rawValue = this.resolveNode("$").rawValue; }</script></event>
    </field>
    <field name="Car"><ui><checkButton/></ui><items><integer>1</integer><integer>0</integer></items><value><integer>0</integer></value>
      <event activity="change"><script contentType="application/x-javascript">
        if (this.rawValue == "0") { this.resolveNode("Driver").presence = "hidden"; }
        if (this.rawValue == "1" &amp;&amp; xfa.host.version >= 8 &amp;&amp; xfa.host.name == "Acrobat") { this.resolveNode("Driver").presence = "visible"; }
      </script></event>
    </field>
    <field name="Driver" presence="hidden"><ui><textEdit/></ui></field>
  </subform>
  <subform name="Meals"><field name="Day"><ui><dateTimeEdit/></ui><value><date/></value></field></subform>"#;

#[test]
fn the_target_forms_idioms_work() {
    let (mut form, opening) = inline(IDIOMS, "<F/>");
    assert!(opening.errors.is_empty());
    assert_eq!(
        value(&form, "F.Contents._1").as_deref(),
        Some("Goals 1/1"),
        "#subform (the first subform), layout no-ops"
    );
    let goal = at(&form, "F.Goals.Table1.Row1.Goal");
    assert!(form.enter(goal).errors.is_empty());
    let add = at(&form, "F.Goals.More.Add");
    assert!(form.press(add).errors.is_empty());
    assert_eq!(named_children(&form, at(&form, "F.Goals.Table1"), "Row1").len(), 2, "a bare name and _Row1");
    let start = at(&form, "F.Trip.Start");
    assert!(form.commit_text(start, "2026-12-04").errors.is_empty());
    assert_eq!(value(&form, "F.Meals.Day").as_deref(), Some("2026-12-04"), "exit, $ and a name found up the tree");
    let car = at(&form, "F.Trip.Car");
    assert!(form.check(car, true).errors.is_empty());
    assert_eq!(presence(&form, "F.Trip.Driver"), Presence::Visible, "change sees the new value");
    assert!(form.check(car, false).errors.is_empty());
    assert_eq!(presence(&form, "F.Trip.Driver"), Presence::Hidden);
}

#[test]
fn an_endless_script_object_is_left_out_and_the_others_still_run() {
    let body = r#"
      <variables>
        <script name="Endless" contentType="application/x-javascript">
          function f() { for (var i = 0; i &lt; 100000; i++) {} }
          for (var j = 0; j &lt; 100000; j++) f();</script>
        <script name="Rules" contentType="application/x-javascript">function hello() { return "hello"; }</script>
      </variables>
      <field name="Out"><ui><textEdit/></ui></field>
      <field name="Go"><ui><button/></ui><bind match="none"/>
        <event activity="click"><script contentType="application/x-javascript">Out.rawValue = Rules.hello();</script></event></field>"#;
    let started = std::time::Instant::now();
    let (mut form, opening) = inline(body, "<F/>");
    let errors = opening.errors;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].starts_with("F.#variables.Endless: stopped"), "{errors:?}");
    let go = at(&form, "F.Go");
    let out = form.press(go);
    assert_eq!(value(&form, "F.Out").as_deref(), Some("hello"));
    assert!(out.errors.is_empty());
    assert!(started.elapsed() < Duration::from_secs(5), "stopped once, not again and again");
}

#[test]
fn what_a_calculation_causes_runs_after_it() {
    let body = r#"
      <subform name="Row"><occur min="0" max="-1"/>
        <field name="Cell"><ui><textEdit/></ui>
          <event activity="initialize"><script contentType="application/x-javascript">this.rawValue = "new";</script></event></field>
      </subform>
      <field name="Rows"><ui><numericEdit/></ui><value><integer/></value></field>
      <field name="Count"><ui><numericEdit/></ui><bind match="none"/>
        <calculate><script contentType="application/x-javascript">_Row.setInstances(Rows.rawValue); this.rawValue = _Row.count;</script></calculate></field>"#;
    let (mut form, opening) = inline(body, "<F/>");
    assert!(opening.errors.is_empty());
    let rows = at(&form, "F.Rows");
    let out = form.commit_text(rows, "2");
    assert_eq!(value(&form, "F.Count").as_deref(), Some("2"));
    assert_eq!(value(&form, "F.Row[1].Cell").as_deref(), Some("new"), "the new rows' initialize ran");
    assert!(out.errors.is_empty());
}

#[test]
fn a_scripts_own_variable_hides_a_field_of_its_name() {
    let body = r#"
      <field name="Total"><ui><textEdit/></ui></field>
      <field name="Out"><ui><textEdit/></ui></field>
      <field name="Go"><ui><button/></ui><bind match="none"/>
        <event activity="click"><script contentType="application/x-javascript">var Total = "local"; Out.rawValue = Total;</script></event></field>"#;
    let (mut form, _) = inline(body, "<F/>");
    let go = at(&form, "F.Go");
    form.press(go);
    assert_eq!(value(&form, "F.Out").as_deref(), Some("local"));
    assert_eq!(value(&form, "F.Total"), None);
}

#[test]
fn a_node_gone_with_an_undo_fails_its_script_without_a_panic() {
    let body = r#"
      <subform name="Row"><occur min="0" max="-1"/><field name="Cell"><ui><textEdit/></ui></field></subform>
      <field name="Keep"><ui><button/></ui><bind match="none"/>
        <event activity="click"><script contentType="application/x-javascript">kept = _Row.addInstance(1).Cell;</script></event></field>
      <field name="Use"><ui><button/></ui><bind match="none"/>
        <event activity="click"><script contentType="application/x-javascript">kept.rawValue = "x"; Out.rawValue = "after";</script></event></field>
      <field name="Out"><ui><textEdit/></ui></field>"#;
    let (mut form, _) = inline(body, "<F/>");
    let before = form.state();
    let keep = at(&form, "F.Keep");
    form.press(keep);
    form.restore(&before);
    let use_ = at(&form, "F.Use");
    let errors = form.press(use_).errors;
    assert_eq!(errors.len(), 1, "the node is gone: {errors:?}");
    assert_eq!(value(&form, "F.Out"), None, "stopped there");
}

#[test]
fn an_indexed_name_is_looked_for_among_the_instances_not_the_enclosing_one() {
    let body = r#"
      <subform name="Row"><occur max="-1"/>
        <field name="Cell"><ui><textEdit/></ui></field>
        <field name="Copy"><ui><button/></ui><bind match="none"/>
          <event activity="click"><script contentType="application/x-javascript">
            Cell.rawValue = this.resolveNode("Row[0].Cell").rawValue + this.resolveNodes("Row[*]").length;
          </script></event></field>
      </subform>"#;
    let (mut form, _) = inline(body, "<F><Row><Cell>a</Cell></Row><Row><Cell>b</Cell></Row></F>");
    let copy = at(&form, "F.Row[1].Copy");
    form.press(copy);
    assert_eq!(value(&form, "F.Row[1].Cell").as_deref(), Some("a2"));
}

#[test]
fn a_script_objects_names_are_read_by_the_parser() {
    let body = r#"
      <variables><script name="Rules" contentType="application/x-javascript">
        // a helper function for dates; var for
        var a = 1, b = "two";
        function three() { return "3"; }
      </script></variables>
      <field name="Out"><ui><textEdit/></ui></field>
      <field name="Go"><ui><button/></ui><bind match="none"/>
        <event activity="click"><script contentType="application/x-javascript">// var Out
          var x = 0, Total = "t"; Out.rawValue = Rules.a + Rules.b + Rules.three() + Total;</script></event></field>
      <field name="Total"><ui><textEdit/></ui></field>"#;
    let (mut form, opening) = inline(body, "<F/>");
    assert!(opening.errors.is_empty());
    let go = at(&form, "F.Go");
    let out = form.press(go);
    assert_eq!(value(&form, "F.Out").as_deref(), Some("1two3t"));
    assert!(out.errors.is_empty());
}

#[test]
fn radio_buttons_read_and_write_their_groups_value_and_events_see_it() {
    let body = r#"
      <exclGroup name="Choice">
        <field name="Yes"><ui><checkButton shape="round"/></ui><items><text>yes</text></items>
          <event activity="click"><script contentType="application/x-javascript">Out.rawValue = xfa.event.newText + "/" + this.rawValue + "/" + No.rawValue;</script></event></field>
        <field name="No"><ui><checkButton shape="round"/></ui><items><text>no</text></items></field>
      </exclGroup>
      <field name="Out"><ui><textEdit/></ui></field>
      <field name="Go"><ui><button/></ui><bind match="none"/>
        <event activity="click"><script contentType="application/x-javascript">Choice.No.rawValue = "no";</script></event></field>"#;
    let (mut form, _) = inline(body, "<F/>");
    let yes = at(&form, "F.Choice.Yes");
    form.check(yes, true);
    assert_eq!(value(&form, "F.Out").as_deref(), Some("yes/yes/null"));
    let go = at(&form, "F.Go");
    form.press(go);
    assert_eq!(value(&form, "F.Choice").as_deref(), Some("no"), "written through the group");
}

#[test]
fn a_negative_index_removes_nothing() {
    let body = r#"
      <subform name="Row"><occur min="0" max="-1"/><field name="Cell"><ui><textEdit/></ui></field></subform>
      <field name="Go"><ui><button/></ui><bind match="none"/>
        <event activity="click"><script contentType="application/x-javascript">_Row.removeInstance(-1); _Row.moveInstance(1, -1);</script></event></field>"#;
    let (mut form, _) = inline(body, "<F><Row><Cell>a</Cell></Row><Row><Cell>b</Cell></Row></F>");
    let go = at(&form, "F.Go");
    form.press(go);
    assert_eq!(value(&form, "F.Row[0].Cell").as_deref(), Some("a"));
    assert_eq!(value(&form, "F.Row[1].Cell").as_deref(), Some("b"));
}

#[test]
fn a_row_that_removes_itself_runs_no_more_scripts() {
    let body = r#"
      <subform name="Row"><occur min="0" initial="2" max="-1"/>
        <field name="Remove"><ui><button/></ui><bind match="none"/>
          <event activity="mouseDown"><script contentType="application/x-javascript">_Row.removeInstance(this.parent.index);</script></event>
          <event activity="click"><script contentType="application/x-javascript">Out.rawValue = "clicked";</script></event></field>
      </subform>
      <field name="Out"><ui><textEdit/></ui></field>"#;
    let (mut form, _) = inline(body, "<F/>");
    let remove = at(&form, "F.Row[1].Remove");
    form.press(remove);
    assert_eq!(named_children(&form, form.root(), "Row").len(), 1);
    assert_eq!(value(&form, "F.Out"), None, "its click doesn't run");
}

#[test]
fn xfa_event_holds_through_a_timeout_and_names_the_target_when_the_form_opens() {
    let body = r#"
      <event activity="initialize"><script contentType="application/x-javascript">Out.rawValue = xfa.event.target.className;</script></event>
      <field name="Out"><ui><textEdit/></ui></field>
      <field name="Go"><ui><button/></ui><bind match="none"/>
        <event activity="mouseDown"><script contentType="application/x-javascript">while (true) { for (var i = 0; i &lt; 1000; i++) {} }</script></event>
        <event activity="click"><script contentType="application/x-javascript">Out.rawValue = xfa.event.target.name;</script></event></field>"#;
    let (mut form, _) = inline(body, "<F/>");
    assert_eq!(value(&form, "F.Out").as_deref(), Some("subform"));
    let go = at(&form, "F.Go");
    form.press(go);
    assert_eq!(value(&form, "F.Out").as_deref(), Some("Go"));
}

#[test]
fn exiting_without_typing_runs_exit_without_change() {
    let body = r#"
      <field name="A"><ui><textEdit/></ui><value><text>kept</text></value>
        <event activity="change"><script contentType="application/x-javascript">Log.rawValue = (Log.rawValue || "") + "change,";</script></event>
        <event activity="exit"><script contentType="application/x-javascript">Log.rawValue = (Log.rawValue || "") + "exit:" + xfa.event.newText;</script></event>
      </field>
      <field name="Log"><ui><textEdit/></ui></field>"#;
    let (mut form, _) = inline(body, "<F/>");
    let a = at(&form, "F.A");
    let out = form.exit(a);
    assert!(out.changed);
    assert!(out.errors.is_empty());
    assert_eq!(value(&form, "F.Log").as_deref(), Some("exit:kept"));
}

#[test]
fn a_detached_node_before_open_does_not_initialize_scripts_or_leak_script_object_requests() {
    let body = r#"
      <variables><script name="Asks" contentType="application/x-javascript">app.execMenuItem("AddFileAttachment");</script></variables>
      <subform name="Row"><occur min="0" max="2"/><field name="Cell"><ui><textEdit/></ui></field></subform>
      <field name="Add"><ui><button/></ui><bind match="none"/>
        <event activity="click"><script contentType="application/x-javascript">_Row.addInstance(1);</script></event></field>"#;
    let template = format!(
        r#"<template xmlns="http://www.xfa.org/schema/xfa-template/2.8/"><subform name="F" layout="tb">{body}</subform></template>"#
    );
    let datasets = format!(
        r#"<xfa:datasets xmlns:xfa="{DATA_NAMESPACE}"><xfa:data><F><Row><Cell>x</Cell></Row></F></xfa:data></xfa:datasets>"#
    );
    let mut form = Form::read(&Packets {
        template: template.as_bytes(),
        datasets: Some(datasets.as_bytes()),
        ..Packets::default()
    })
    .unwrap();
    let detached = at(&form, "F.Row.Cell");
    // Restore to a state without that row (fresh read with empty data) so `detached` is out of bounds.
    let empty = Form::read(&Packets {
        template: template.as_bytes(),
        datasets: Some(
            format!(r#"<xfa:datasets xmlns:xfa="{DATA_NAMESPACE}"><xfa:data><F/></xfa:data></xfa:datasets>"#)
                .as_bytes(),
        ),
        ..Packets::default()
    })
    .unwrap();
    let empty_state = empty.state();
    form.restore(&empty_state);
    assert!(!form.is_attached(detached));
    assert_eq!(form.press(detached), Outcome::default());
    // Script object runs cleanly on `open()`, producing its request there rather than leaking.
    let opening = form.open();
    assert_eq!(opening.requests, [Request::AddFileAttachment]);
}
