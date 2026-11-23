//! Reading past what leads nowhere: hayro's resolving iterators end at the first item of an
//! array that's a reference to no object, or of another type than asked for, losing the items
//! after it. These resolve references one by one and skip such items instead.

use hayro::hayro_syntax::object::{Array, Dict, MaybeRef, Object, ObjectIdentifier};
use hayro::hayro_syntax::xref::XRef;

/// `item` with its reference resolved through `xref`; None for a reference to no object.
pub(crate) fn resolve<'a>(item: MaybeRef<Object<'a>>, xref: &'a XRef) -> Option<Object<'a>> {
    match item {
        MaybeRef::Ref(r) => xref.get::<Object<'a>>(r.into()),
        MaybeRef::NotRef(o) => Some(o),
    }
}

/// The dictionaries in `array` (references resolved through `xref`), each with its object id if
/// it's a reference to one, skipping whatever else it holds (`null`, references to nothing).
/// The id comes from the reference only: a dictionary inside another has its enclosing object's
/// `obj_id`, which would make it look like that object.
pub(crate) fn dicts<'a>(
    array: Array<'a>,
    xref: &'a XRef,
) -> impl Iterator<Item = (Option<ObjectIdentifier>, Dict<'a>)> {
    array.raw_iter().filter_map(move |item| match item {
        MaybeRef::Ref(r) => {
            let id = ObjectIdentifier::new(r.obj_number, r.gen_number);
            Some((Some(id), xref.get::<Dict<'a>>(id)?))
        }
        MaybeRef::NotRef(Object::Dict(d)) => Some((None, d)),
        MaybeRef::NotRef(_) => None,
    })
}
