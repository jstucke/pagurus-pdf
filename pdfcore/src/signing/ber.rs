//! ASN.1 as BER, which some programs write .p12 files in, made DER, which is all `der`'s types
//! read in full (it doesn't put together strings written in parts of a definite length, nor any
//! inside an `ANY`).

use zeroize::Zeroizing;

/// How deep values may nest: a .p12 file's go about ten deep.
const MAX_DEPTH: usize = 32;

/// The tag of an OCTET STRING, and of one written in parts.
const OCTET_STRING: u8 = 0x04;
const OCTET_STRING_IN_PARTS: u8 = 0x24;

/// The first ASN.1 value in `bytes` with its lengths as DER has them and its OCTET STRINGs in one
/// part; None if it isn't one. What its OCTET STRINGs hold stays as it is, and so does all else
/// BER leaves open (the order of sets, say). Wiped when dropped, as it may be a key.
pub(super) fn to_der(bytes: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let value = value(&mut &*bytes, 0)?;
    let mut der = Zeroizing::new(Vec::with_capacity(value.max_len()));
    value.write(&mut der);
    Some(der)
}

struct Value {
    /// Its identifier octets: class, whether it's constructed, and tag number.
    id: Vec<u8>,
    contents: Zeroizing<Vec<u8>>,
}

impl Value {
    /// How many bytes [`Value::write`] adds at most.
    fn max_len(&self) -> usize {
        self.id.len() + 1 + size_of::<usize>() + self.contents.len()
    }

    /// Adds it to `out` as DER.
    fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.id);
        let len = self.contents.len();
        if len < 0x80 {
            out.push(len as u8);
        } else {
            let octets = len.to_be_bytes();
            let octets = &octets[octets.iter().take_while(|b| **b == 0).count()..];
            out.push(0x80 | octets.len() as u8);
            out.extend_from_slice(octets);
        }
        out.extend_from_slice(&self.contents);
    }
}

/// Takes `n` bytes off `rest`.
fn take<'a>(rest: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (taken, after) = rest.split_at_checked(n)?;
    *rest = after;
    Some(taken)
}

/// Takes one value, `depth` levels down, off `rest`.
fn value(rest: &mut &[u8], depth: usize) -> Option<Value> {
    if depth > MAX_DEPTH {
        return None;
    }
    let mut id = take(rest, 1)?.to_vec();
    let constructed = id[0] & 0x20 != 0;
    // A tag number of 31 or more follows in octets of its own, all but the last with the top bit.
    if id[0] & 0x1f == 0x1f {
        loop {
            let octet = take(rest, 1)?[0];
            id.push(octet);
            if octet & 0x80 == 0 {
                break;
            }
        }
    }
    let mut contents = match take(rest, 1)?[0] {
        // Until the end-of-contents octets.
        0x80 => None,
        short @ 0..0x80 => Some(take(rest, short.into())?),
        long => {
            let octets = take(rest, (long & 0x7f).into())?;
            let len = octets.iter().try_fold(0usize, |len, b| len.checked_mul(256)?.checked_add((*b).into()))?;
            Some(take(rest, len)?)
        }
    };
    if !constructed {
        return Some(Value { id, contents: Zeroizing::new(contents?.to_vec()) });
    }
    let in_parts = id == [OCTET_STRING_IN_PARTS];
    let mut parts = Vec::new();
    loop {
        let from = match &mut contents {
            Some([]) => break,
            Some(contents) => contents,
            None if rest.starts_with(&[0, 0]) => {
                take(rest, 2)?;
                break;
            }
            None => &mut *rest,
        };
        let part = value(from, depth + 1)?;
        if in_parts && part.id != [OCTET_STRING] {
            return None;
        }
        parts.push(part);
    }
    // With room for all of them from the start: growing would leave copies behind, not wiped.
    let mut out = Zeroizing::new(Vec::with_capacity(parts.iter().map(Value::max_len).sum()));
    if in_parts {
        parts.iter().for_each(|part| out.extend_from_slice(&part.contents));
        id = vec![OCTET_STRING];
    } else {
        parts.iter().for_each(|part| part.write(&mut out));
    }
    Some(Value { id, contents: out })
}
