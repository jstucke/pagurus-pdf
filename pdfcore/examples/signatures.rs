//! Prints what `Document::signatures` and then `Document::empty_signature_fields` find in each PDF
//! given, to compare with another
//! checker (the spec's pdfsig cross-check): `cargo run -p pdfcore --example signatures -- FILE...`.
//! An encrypted file opens with the password in `PDF_PASSWORD`, if set.

use std::sync::Arc;
use std::time::UNIX_EPOCH;

use pdfcore::{Document, SignatureOutcome};

fn main() {
    let password = std::env::var("PDF_PASSWORD").unwrap_or_default();
    for path in std::env::args().skip(1) {
        println!("{path}");
        let bytes = match std::fs::read(&path) {
            Ok(b) => Arc::new(b),
            Err(e) => {
                println!("  can't read: {e}");
                continue;
            }
        };
        let doc = match Document::open_with_password(bytes, &password) {
            Ok(d) => d,
            Err(e) => {
                println!("  can't open: {e}");
                continue;
            }
        };
        let signatures = doc.signatures();
        if signatures.is_empty() {
            println!("  no signatures");
        }
        for s in signatures {
            let outcome = match &s.outcome {
                SignatureOutcome::Intact => "intact".to_string(),
                SignatureOutcome::Broken { reason } => format!("broken: {reason} ({reason:?})"),
                SignatureOutcome::CantCheck { reason } => format!("can't check: {reason}"),
            };
            println!("  {} ({:?}{}): {outcome}", s.field, s.kind, if s.certifying { ", certifying" } else { "" });
            println!("    changed after: {}", s.changed_after);
            println!("    signer: {}", s.signer.as_deref().unwrap_or("-"));
            if let Some(t) = s.time {
                let secs = t.at.time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
                println!("    time: {secs} s since 1970 ({:?}, UTC{:+} min)", t.source, t.at.utc_offset_minutes);
            }
            for (label, v) in [("reason", &s.reason), ("location", &s.location), ("contact", &s.contact)] {
                if let Some(v) = v {
                    println!("    {label}: {v}");
                }
            }
            if let Some(c) = &s.certificate {
                println!("    certificate: {} (issuer {}, serial {})", c.subject, c.issuer, c.serial_number);
            }
            let f = &s.format;
            println!("    format: {} {} {}", f.sub_filter, f.digest.unwrap_or("-"), f.key.as_deref().unwrap_or("-"));
            println!("    page: {:?}, rect: {:?}", s.page, s.rect);
        }
        for f in doc.empty_signature_fields() {
            let lock = if f.has_lock { ", locks fields" } else { "" };
            println!("  {} (empty field{lock}) page: {:?}, rect: {:?}", f.spot.field, f.spot.page, f.spot.rect);
        }
    }
}
