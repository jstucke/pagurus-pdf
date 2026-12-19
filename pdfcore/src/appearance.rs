//! What the annotations we make share in how they're drawn: their numbers, their `/Rect` and
//! their `/AP`.

use hayro::hayro_syntax::object::ObjectIdentifier;
use hayro::kurbo::Rect;

use crate::writer::{Dict, Value};

/// `v` to three places, as annotations we make write their numbers.
pub(crate) fn round(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// `rect` as an array of numbers.
pub(crate) fn rect_value(rect: Rect) -> Value {
    Value::Array([rect.x0, rect.y0, rect.x1, rect.y1].map(Value::Real).to_vec())
}

/// An annotation's `/AP` whose normal appearance is form `appearance`.
pub(crate) fn appearance_dict(appearance: ObjectIdentifier) -> Value {
    let mut ap = Dict::default();
    ap.set(b"N", Value::Ref(appearance));
    Value::Dict(ap)
}

/// `v` as a content stream number: up to three places, no trailing zeros.
pub(crate) fn fmt(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}
