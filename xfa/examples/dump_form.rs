//! Prints a dynamic form's merged tree: `cargo run -p xfa --example dump_form -- FILE.pdf`.
//! One line per node: its kind, name, presence when not visible, and value (`=` bound to data,
//! `:` unbound). Draws are left out unless `--draws` is given.

use std::sync::Arc;

use xfa::{Form, Kind, NodeId, Packets, Presence};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let draws = args.iter().any(|a| a == "--draws");
    let path = args.iter().find(|a| !a.starts_with("--")).expect("usage: dump_form FILE.pdf [--draws]");
    let doc = pdfcore::Document::open(Arc::new(std::fs::read(path).expect("readable"))).expect("a PDF");
    let packets = match doc.form_packets() {
        None => return println!("not a dynamic form"),
        Some(Err(e)) => return println!("no packets: {e}"),
        Some(Ok(p)) => p,
    };
    let read = Form::read(&Packets {
        template: packets.get("template").unwrap_or_default(),
        datasets: packets.get("datasets"),
        form: packets.get("form"),
        locale_set: packets.get("localeSet"),
    });
    match read {
        Err(e) => println!("{e:?}"),
        Ok(form) => {
            println!("form state applied: {}", form.state_applied());
            print(&form, form.root(), 0, draws);
        }
    }
}

fn print(form: &Form, id: NodeId, depth: usize, draws: bool) {
    let node = form.node(id);
    if node.kind == Kind::Draw && !draws {
        return;
    }
    let mut line = format!("{}{} {}", "  ".repeat(depth), node.kind.element(), node.name.as_deref().unwrap_or("-"));
    if node.presence != Presence::Visible {
        line += &format!(" [{}]", node.presence.as_str());
    }
    if matches!(node.kind, Kind::Field | Kind::ExclGroup) {
        let sign = if form.is_bound(id) { "=" } else { ":" };
        line += &format!(" {sign} {:?}", form.value(id).unwrap_or_default());
    }
    println!("{line}");
    for &c in &node.children {
        print(form, c, depth + 1, draws);
    }
}
