//! Dev helper: applies edits to the fixtures of both xref kinds and runs `qpdf --check` on the
//! results, which must find no errors and no warnings. The outputs stay in `target/edits/` for
//! a look in other viewers: `cargo run -p pdfcore --example check_edits`.

use std::path::Path;
use std::process::{Command, ExitCode};
use std::sync::Arc;

use pdfcore::{Edit, apply_edits};

fn main() -> ExitCode {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let out_dir = root.join("target/edits");
    std::fs::create_dir_all(&out_dir).expect("creating target/edits");
    let edits = [
        (
            "rotated",
            vec![
                Edit::RotatePages { pages: vec![0], delta_deg: 90 },
                Edit::RotatePages { pages: vec![1], delta_deg: -90 },
            ],
        ),
        ("deleted", vec![Edit::DeletePages { pages: vec![0] }]),
    ];
    let mut ok = true;
    for (fixture, reorder) in [("viewer-test.pdf", vec![2, 0, 1]), ("viewer-test-xref-stream.pdf", vec![1, 0])] {
        let base = Arc::new(
            std::fs::read(root.join("fixtures").join(fixture)).expect("reading the fixture (run make_fixture)"),
        );
        let source = Arc::new(
            std::fs::read(root.join("fixtures/viewer-test-merge-source.pdf")).expect("reading the merge source"),
        );
        let reordered = [
            ("reordered", vec![Edit::ReorderPages { new_order: reorder }]),
            ("inserted", vec![Edit::InsertPages { at: 1, sources: vec![source] }]),
        ];
        for (what, list) in edits.iter().chain(&reordered) {
            let out = out_dir.join(format!("{what}-{fixture}"));
            let pdf = apply_edits(&base, list).unwrap_or_else(|e| panic!("{fixture}: {e}"));
            std::fs::write(&out, &*pdf).expect("writing the output");
            let check =
                Command::new("qpdf").arg("--check").arg(&out).output().expect("running qpdf (is it installed?)");
            let text = format!("{}{}", String::from_utf8_lossy(&check.stdout), String::from_utf8_lossy(&check.stderr));
            let clean = check.status.success() && !text.to_lowercase().contains("warning");
            println!("{} {}", if clean { "ok  " } else { "FAIL" }, out.display());
            if !clean {
                println!("{text}");
                ok = false;
            }
        }
    }
    if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
