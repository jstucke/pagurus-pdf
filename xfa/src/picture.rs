//! Picture clauses, the display side (ADR 0008): how a field shows its value, as its
//! `<format><picture>` says: `date{D. MMMM YYYY}`, `time{HH:MM}`, `num{99-99999}` or a text
//! pattern, with the month and day names and number symbols of the form's locale.
//!
//! A value the picture doesn't fit (a date that isn't `YYYY-MM-DD`, more digits than the
//! picture has places for) shows as stored, as Reader shows it.

use crate::xml::Xml;

/// What a picture formats: the category of a picture without one (`DD.MM.YYYY` on a date
/// field), from the field's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Category {
    Date,
    Time,
    Num,
    Text,
}

/// A locale's names and symbols, as far as pictures use them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Locale {
    months: Vec<String>,
    months_abbr: Vec<String>,
    /// Sunday first.
    days: Vec<String>,
    days_abbr: Vec<String>,
    meridiems: [String; 2],
    decimal: String,
    grouping: String,
    /// What `$` shows in a number picture: `€`.
    currency: String,
    /// What `$$` shows: the ISO 4217 name, `EUR`.
    currency_iso: String,
}

impl Default for Locale {
    /// US English, Reader's built-in default.
    fn default() -> Locale {
        let strings = |s: &str| s.split(' ').map(str::to_string).collect::<Vec<_>>();
        Locale {
            months: strings("January February March April May June July August September October November December"),
            months_abbr: strings("Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec"),
            days: strings("Sunday Monday Tuesday Wednesday Thursday Friday Saturday"),
            days_abbr: strings("Sun Mon Tue Wed Thu Fri Sat"),
            meridiems: ["AM".into(), "PM".into()],
            decimal: ".".into(),
            grouping: ",".into(),
            currency: "$".into(),
            currency_iso: "USD".into(),
        }
    }
}

impl Locale {
    /// Locale `name` from `localeSet` packet `xml` (the first one if none has that name),
    /// what it leaves out taken from [`Locale::default`]; the default if it has none.
    pub(crate) fn read(xml: &Xml, name: Option<&str>) -> Locale {
        let root = xml.root();
        let locales: Vec<_> = xml.children(root).filter(|&l| xml.name(l) == "locale").collect();
        let Some(&locale) =
            locales.iter().find(|&&l| name.is_some() && xml.attr(l, "name") == name).or(locales.first())
        else {
            return Locale::default();
        };
        let mut out = Locale::default();
        let descendants = xml.descendants(locale);
        let names = |list: &str, item: &str, abbr: bool| {
            descendants
                .iter()
                .find(|&&e| xml.name(e) == list && (xml.attr(e, "abbr") == Some("1")) == abbr)
                .map(|&e| xml.children(e).filter(|&c| xml.name(c) == item).map(|c| xml.text(c)).collect::<Vec<_>>())
        };
        let take = |slot: &mut Vec<String>, found: Option<Vec<String>>, n: usize| {
            if let Some(found) = found.filter(|f| f.len() == n) {
                *slot = found;
            }
        };
        take(&mut out.months, names("monthNames", "month", false), 12);
        take(&mut out.months_abbr, names("monthNames", "month", true), 12);
        take(&mut out.days, names("dayNames", "day", false), 7);
        take(&mut out.days_abbr, names("dayNames", "day", true), 7);
        if let Some([am, pm]) = names("meridiemNames", "meridiem", false).and_then(|m| <[String; 2]>::try_from(m).ok())
        {
            out.meridiems = [am, pm];
        }
        for &e in &descendants {
            let slot = match (xml.name(e), xml.attr(e, "name")) {
                ("numberSymbol", Some("decimal")) => &mut out.decimal,
                ("numberSymbol", Some("grouping")) => &mut out.grouping,
                ("currencySymbol", Some("symbol")) => &mut out.currency,
                ("currencySymbol", Some("isoname")) => &mut out.currency_iso,
                _ => continue,
            };
            *slot = xml.text(e);
        }
        out
    }
}

/// `value` shown through `picture`, a field's display picture, `category` the one its value
/// has (for a picture that doesn't say); None if the picture doesn't fit the value.
pub(crate) fn format(picture: &str, value: &str, category: Category, locale: &Locale) -> Option<String> {
    // Of alternatives (`date{DD.MM.YY}|date{DD/MM/YY}`), the first formats.
    let first = split_alternatives(picture).into_iter().next()?;
    format_one(first, value, category, locale)
}

/// Does `value` fit `picture` (a field's validate, display or edit picture): does one of its
/// alternatives format it?
pub(crate) fn fits(picture: &str, value: &str, category: Category, locale: &Locale) -> bool {
    split_alternatives(picture).into_iter().any(|p| format_one(p, value, category, locale).is_some())
}

/// `value` shown through `picture`, one alternative (see [`format`]).
fn format_one(picture: &str, value: &str, category: Category, locale: &Locale) -> Option<String> {
    // `date(de_DE){…}`: the locale named is the form's here.
    let (category, body) = categorized(picture.trim(), category)?;
    match category {
        Category::Date => format_date(&tokens(body), value, locale),
        Category::Time => format_time(&tokens(body), value, locale),
        Category::Num => format_num(&num_picture(body, locale), value, locale),
        Category::Text => format_text(&unquoted(body), value),
    }
}

/// `picture`'s alternatives, split at `|` outside quotes and braces.
fn split_alternatives(picture: &str) -> Vec<&str> {
    let (mut out, mut start, mut quoted, mut depth) = (Vec::new(), 0, false, 0);
    for (i, c) in picture.char_indices() {
        match c {
            '\'' => quoted = !quoted,
            '{' if !quoted => depth += 1,
            '}' if !quoted => depth -= 1,
            '|' if !quoted && depth == 0 => {
                out.push(&picture[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&picture[start..]);
    out
}

/// A piece of a picture: a run of one symbol letter, or literal text.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Symbol(char, usize),
    Literal(String),
}

/// `body` as tokens: runs of a letter are symbols, quoted text (`''` for a quote) and
/// everything else literal.
fn tokens(body: &str) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    let literal = |out: &mut Vec<Token>, c: char| match out.last_mut() {
        Some(Token::Literal(s)) => s.push(c),
        _ => out.push(Token::Literal(c.to_string())),
    };
    let mut chars = body.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\'' {
            if chars.peek() == Some(&'\'') {
                chars.next();
                literal(&mut out, '\'');
                continue;
            }
            while let Some(q) = chars.next() {
                if q == '\'' {
                    if chars.peek() == Some(&'\'') {
                        chars.next();
                    } else {
                        break;
                    }
                }
                literal(&mut out, q);
            }
        } else if c.is_ascii_alphabetic() {
            match out.last_mut() {
                Some(Token::Symbol(s, n)) if *s == c => *n += 1,
                _ => out.push(Token::Symbol(c, 1)),
            }
        } else {
            literal(&mut out, c);
        }
    }
    out
}

/// A stored date, `YYYY-MM-DD` (or `YYYYMMDD`).
fn parse_date(value: &str) -> Option<(i32, u32, u32)> {
    let v = value.trim();
    let (y, m, d) = match v.split('-').collect::<Vec<_>>()[..] {
        [y, m, d] => (y, m, d),
        _ if v.len() == 8 && v.bytes().all(|b| b.is_ascii_digit()) => (&v[..4], &v[4..6], &v[6..]),
        _ => return None,
    };
    let (y, m, d) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    ((0..=9999).contains(&y) && (1..=12).contains(&m) && (1..=days_in(y, m)).contains(&d)).then_some((y, m, d))
}

/// Day of the week of a date, 0 for Sunday.
fn weekday(y: i32, m: u32, d: u32) -> usize {
    // Sakamoto's method.
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    (y + y / 4 - y / 100 + y / 400 + T[m as usize - 1] + d as i32).rem_euclid(7) as usize
}

fn format_date(tokens: &[Token], value: &str, locale: &Locale) -> Option<String> {
    let (y, m, d) = parse_date(value)?;
    let mut out = String::new();
    for t in tokens {
        match t {
            Token::Literal(s) => out.push_str(s),
            Token::Symbol('D', 1) => out += &d.to_string(),
            Token::Symbol('D', 2) => out += &format!("{d:02}"),
            Token::Symbol('M', 1) => out += &m.to_string(),
            Token::Symbol('M', 2) => out += &format!("{m:02}"),
            Token::Symbol('M', 3) => out += &locale.months_abbr[m as usize - 1],
            Token::Symbol('M', 4) => out += &locale.months[m as usize - 1],
            Token::Symbol('Y', 2) => out += &format!("{:02}", y.rem_euclid(100)),
            Token::Symbol('Y', 4) => out += &format!("{y:04}"),
            Token::Symbol('E', 1) => out += &(weekday(y, m, d) + 1).to_string(),
            Token::Symbol('E', 3) => out += &locale.days_abbr[weekday(y, m, d)],
            Token::Symbol('E', 4) => out += &locale.days[weekday(y, m, d)],
            Token::Symbol(_, _) => return None,
        }
    }
    Some(out)
}

/// A stored time, `HH:MM`, `HH:MM:SS` (or with fractions of a second after it).
fn parse_time(value: &str) -> Option<(u32, u32, u32)> {
    let mut parts = value.trim().split(':');
    let h: u32 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let s: u32 = match parts.next() {
        Some(s) => s.split(['.', '+', '-', 'Z']).next()?.parse().ok()?,
        None => 0,
    };
    (h < 24 && m < 60 && s < 61 && parts.next().is_none()).then_some((h, m, s))
}

fn format_time(tokens: &[Token], value: &str, locale: &Locale) -> Option<String> {
    let (h, m, s) = parse_time(value)?;
    let twelve = if h % 12 == 0 { 12 } else { h % 12 };
    let mut out = String::new();
    for t in tokens {
        match t {
            Token::Literal(l) => out.push_str(l),
            Token::Symbol('H', 1) => out += &h.to_string(),
            Token::Symbol('H', 2) => out += &format!("{h:02}"),
            Token::Symbol('h', 1) => out += &twelve.to_string(),
            Token::Symbol('h', 2) => out += &format!("{twelve:02}"),
            Token::Symbol('M', 1) => out += &m.to_string(),
            Token::Symbol('M', 2) => out += &format!("{m:02}"),
            Token::Symbol('S', 1) => out += &s.to_string(),
            Token::Symbol('S', 2) => out += &format!("{s:02}"),
            Token::Symbol('A', 1) => out += &locale.meridiems[usize::from(h >= 12)],
            Token::Symbol(_, _) => return None,
        }
    }
    Some(out)
}

/// `body`'s characters, each with whether it was quoted (so it's literal); `''` is a quote.
fn unquoted(body: &str) -> Vec<(char, bool)> {
    let mut out = Vec::new();
    let mut chars = body.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        if c == '\'' {
            if chars.peek() == Some(&'\'') {
                chars.next();
                out.push(('\'', true));
            } else {
                quoted = !quoted;
            }
        } else {
            out.push((c, quoted));
        }
    }
    out
}

/// Number picture `body` as [`unquoted`] reads it, with its currency signs as `locale`'s, quoted
/// literals where the picture puts them: `$` the symbol (`€`), `$$` the ISO name (`EUR`).
fn num_picture(body: &str, locale: &Locale) -> Vec<(char, bool)> {
    let mut out = Vec::new();
    let mut picture = unquoted(body).into_iter().peekable();
    while let Some((c, quoted)) = picture.next() {
        if c != '$' || quoted {
            out.push((c, quoted));
            continue;
        }
        let iso = picture.next_if(|&next| next == ('$', false)).is_some();
        let sign = if iso { &locale.currency_iso } else { &locale.currency };
        out.extend(sign.chars().map(|c| (c, true)));
    }
    out
}

fn format_num(picture: &[(char, bool)], value: &str, locale: &Locale) -> Option<String> {
    let v = value.trim();
    let (negative, v) = match v.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, v.strip_prefix('+').unwrap_or(v)),
    };
    let (int, frac) = v.split_once('.').unwrap_or((v, ""));
    if int.is_empty() && frac.is_empty() || !int.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let int = int.trim_start_matches('0');
    let radix = picture.iter().position(|&(c, q)| !q && matches!(c, '.' | 'v' | 'V'));
    let (int_pic, frac_pic) = match radix {
        Some(r) => (&picture[..r], &picture[r + 1..]),
        None => (picture, &[][..]),
    };
    // The integer part, right to left: digits from the right, then padding.
    let mut digits = int.chars().rev();
    let mut placed = Vec::new();
    let mut sign = false;
    for &(c, q) in int_pic.iter().rev() {
        let piece = match c {
            _ if q => {
                placed.push((c.to_string(), true));
                continue;
            }
            '9' => digits.next().unwrap_or('0').to_string(),
            // `z` is nothing for a leading zero, `Z` a space.
            'z' => digits.next().map_or(String::new(), String::from),
            'Z' => digits.next().map_or(" ".to_string(), String::from),
            // Where grouping goes; settled below, once it's known whether digits are left of it.
            ',' => "\0".into(),
            's' | 'S' => {
                sign = true;
                if negative {
                    "-".into()
                } else if c == 'S' {
                    "+".into()
                } else {
                    " ".into()
                }
            }
            _ => c.to_string(),
        };
        // A sign or unquoted literal (`$ `) isn't a digit or `Z`'s padding either.
        placed.push((piece, !matches!(c, '9' | 'z' | 'Z' | ',')));
    }
    if digits.next().is_some() {
        return None;
    }
    placed.reverse();
    let mut out = String::new();
    // Literals (`'ID1 '`) and signs don't count as digits or padding.
    let symbols = |i: usize| placed[..i].iter().filter(|(_, literal)| !literal).map(|(p, _)| p);
    for (i, (piece, literal)) in placed.iter().enumerate() {
        if !literal && piece == "\0" {
            if symbols(i).clone().any(|p| p.chars().any(|c| c.is_ascii_digit())) {
                out += &locale.grouping;
            } else if symbols(i).clone().any(|p| p == " ") {
                // Padded with `Z`: a space keeps the width.
                out.push(' ');
            }
        } else {
            out += piece;
        }
    }
    if let Some(r) = radix {
        // A trailing zero is shown only where the picture asks for a digit (`9`).
        let mut digits = frac.trim_end_matches('0').chars();
        let mut tail = String::new();
        let mut shown = false;
        for &(c, q) in frac_pic {
            match c {
                _ if q => tail.push(c),
                '9' => {
                    tail.push(digits.next().unwrap_or('0'));
                    shown = true;
                }
                'z' => {
                    if let Some(d) = digits.next() {
                        tail.push(d);
                        shown = true;
                    }
                }
                'Z' => tail.push(digits.next().unwrap_or(' ')),
                _ => tail.push(c),
            }
        }
        if digits.next().is_some() {
            return None;
        }
        // No radix without a fraction digit after it.
        if shown && picture[r].0 != 'v' {
            out += &locale.decimal;
        }
        out += &tail;
    } else if frac.chars().any(|d| d != '0') {
        return None;
    }
    if negative && !sign {
        out.insert(0, '-');
    }
    Some(out)
}

fn format_text(picture: &[(char, bool)], value: &str) -> Option<String> {
    let mut chars = value.chars();
    let mut out = String::new();
    for &(c, q) in picture {
        match text_place(c, q) {
            Some(fits) => out.push(chars.next().filter(|&v| fits(v))?),
            None => out.push(c),
        }
    }
    chars.next().is_none().then_some(out)
}

/// What `typed` stores, read back through `picture` (the inverse of [`format`]): a date as
/// `YYYY-MM-DD`, a time as `HH:MM` (`HH:MM:SS` if the picture has seconds), a number or a text
/// pattern as its digits and characters without the picture's literals; None if it doesn't
/// fit. Of alternatives (`date{DD.MM.YY}|date{DD/MM/YY}`), the first that fits reads it.
pub(crate) fn parse(picture: &str, typed: &str, category: Category, locale: &Locale) -> Option<String> {
    split_alternatives(picture).into_iter().find_map(|alternative| {
        let (category, body) = categorized(alternative.trim(), category)?;
        match category {
            Category::Date => parse_date_typed(&tokens(body), typed, locale),
            Category::Time => parse_time_typed(&tokens(body), typed, locale),
            Category::Num => parse_num(&num_picture(body, locale), typed, locale),
            Category::Text => parse_text(&unquoted(body), typed),
        }
    })
}

/// A picture's category and body: `date{…}`'s, or `category` and the picture itself for one
/// that doesn't say; None for a category pictures here don't have.
fn categorized(picture: &str, category: Category) -> Option<(Category, &str)> {
    match picture.find('{') {
        Some(open) if picture.ends_with('}') => {
            let head = picture[..open].split('(').next().unwrap_or_default().trim();
            let category = match head {
                "date" => Category::Date,
                "time" => Category::Time,
                "num" => Category::Num,
                "text" => Category::Text,
                _ => return None,
            };
            Some((category, &picture[open + 1..picture.len() - 1]))
        }
        _ => Some((category, picture)),
    }
}

/// Reads typed text against a picture's tokens, a piece at a time.
struct Reader<'a> {
    /// What's left to read.
    rest: &'a str,
}

impl<'a> Reader<'a> {
    /// Takes literal `literal`, ignoring case and spaces around and inside it.
    fn literal(&mut self, literal: &str) -> Option<()> {
        for c in literal.chars().filter(|c| !c.is_whitespace()) {
            self.rest = self.rest.trim_start();
            let next = self.rest.chars().next()?;
            if !next.to_lowercase().eq(c.to_lowercase()) {
                return None;
            }
            self.rest = &self.rest[next.len_utf8()..];
        }
        Some(())
    }

    /// Takes `min` to `max` digits.
    fn digits(&mut self, min: usize, max: usize) -> Option<u32> {
        self.rest = self.rest.trim_start();
        let n = self.rest.bytes().take(max).take_while(u8::is_ascii_digit).count();
        if n < min {
            return None;
        }
        let (digits, rest) = self.rest.split_at(n);
        self.rest = rest;
        digits.parse().ok()
    }

    /// Takes the longest of `names` that the text starts with, ignoring case; its index.
    fn name(&mut self, names: &[&[String]]) -> Option<usize> {
        self.rest = self.rest.trim_start();
        let lower = self.rest.to_lowercase();
        let (index, len) = names
            .iter()
            .flat_map(|list| list.iter().enumerate())
            .filter(|(_, n)| !n.is_empty() && lower.starts_with(&n.to_lowercase()))
            .map(|(i, n)| (i, n.to_lowercase().len()))
            .max_by_key(|&(_, len)| len)?;
        // Lowercasing keeps these names' lengths (German and English month names do).
        self.rest = self.rest.get(len..)?;
        Some(index)
    }

    /// Is everything read but spaces?
    fn done(&self) -> bool {
        self.rest.trim().is_empty()
    }
}

/// How many days month `m` of year `y` has.
fn days_in(y: i32, m: u32) -> u32 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Typed date `typed` read through date picture `tokens`, as `YYYY-MM-DD`; None if it doesn't
/// fit or is no date.
fn parse_date_typed(tokens: &[Token], typed: &str, locale: &Locale) -> Option<String> {
    let mut r = Reader { rest: typed };
    let (mut y, mut m, mut d) = (None, None, None);
    for t in tokens {
        match t {
            Token::Literal(s) => r.literal(s)?,
            Token::Symbol('D', 1 | 2) => d = Some(r.digits(1, 2)?),
            Token::Symbol('M', 1 | 2) => m = Some(r.digits(1, 2)?),
            Token::Symbol('M', 3 | 4) => m = Some(r.name(&[&locale.months, &locale.months_abbr])? as u32 + 1),
            Token::Symbol('Y', 2) => {
                // Two-digit years fall in 1930–2029.
                let yy = r.digits(2, 2)? as i32;
                y = Some(if yy < 30 { 2000 + yy } else { 1900 + yy });
            }
            Token::Symbol('Y', 4) => y = Some(r.digits(4, 4)? as i32),
            Token::Symbol('E', 1) => {
                r.digits(1, 1)?;
            }
            Token::Symbol('E', 3 | 4) => {
                r.name(&[&locale.days, &locale.days_abbr])?;
            }
            Token::Symbol(_, _) => return None,
        }
    }
    let (y, m, d) = (y?, m?, d?);
    (r.done() && (1..=12).contains(&m) && (1..=days_in(y, m)).contains(&d)).then(|| format!("{y:04}-{m:02}-{d:02}"))
}

/// Typed time `typed` read through time picture `tokens`, as `HH:MM` (`HH:MM:SS` if the picture
/// has seconds); None if it doesn't fit or is no time.
fn parse_time_typed(tokens: &[Token], typed: &str, locale: &Locale) -> Option<String> {
    let mut r = Reader { rest: typed };
    let (mut h, mut m, mut s, mut pm, mut twelve) = (None, 0, None, None, false);
    for t in tokens {
        match t {
            Token::Literal(l) => r.literal(l)?,
            Token::Symbol('H', 1 | 2) => h = Some(r.digits(1, 2)?),
            Token::Symbol('h', 1 | 2) => {
                h = Some(r.digits(1, 2)?);
                twelve = true;
            }
            Token::Symbol('M', 1 | 2) => m = r.digits(1, 2)?,
            Token::Symbol('S', 1 | 2) => s = Some(r.digits(1, 2)?),
            Token::Symbol('A', 1) => pm = Some(r.name(&[&locale.meridiems])? == 1),
            Token::Symbol(_, _) => return None,
        }
    }
    let mut h = h?;
    if (twelve || pm.is_some()) && !(1..=12).contains(&h) {
        return None;
    }
    // Without a meridiem, a twelve-hour time is taken as written (12 is noon).
    if let Some(pm) = pm {
        h = h % 12 + if pm { 12 } else { 0 };
    }
    if !r.done() || h > 23 || m > 59 || s.is_some_and(|s| s > 59) {
        return None;
    }
    Some(match s {
        Some(s) => format!("{h:02}:{m:02}:{s:02}"),
        None => format!("{h:02}:{m:02}"),
    })
}

/// Is character `c` of a number picture (quoted or not) a literal, shown and typed as it is, rather
/// than a symbol for a digit, separator or sign?
fn is_num_literal(c: char, quoted: bool) -> bool {
    quoted || !matches!(c, '9' | 'z' | 'Z' | ',' | '.' | 'v' | 'V' | 's' | 'S' | 'E')
}

/// What character `c` of a text pattern (quoted or not) takes if it's a place for one (`9` a
/// digit, `A` a letter, `O` or `0` either, `X` any); None if it's a literal.
fn text_place(c: char, quoted: bool) -> Option<fn(char) -> bool> {
    match c {
        _ if quoted => None,
        '9' => Some(|c: char| c.is_ascii_digit()),
        'A' => Some(char::is_alphabetic),
        'O' | '0' => Some(char::is_alphanumeric),
        'X' => Some(|_| true),
        _ => None,
    }
}

/// What may be typed for a number read through `pictures` (a field's edit and display pictures,
/// `category` the one its value has; see [`parse`]): digits, signs, spaces, `.` and `,`, the
/// locale's decimal and grouping symbols, and each alternative's literals, as [`format`] shows
/// them (its currency signs as `locale`'s: `€`, `EUR`), not the picture's syntax (`num{`, `z`).
/// A text pattern's places take what they take there (`A` a letter); a date or time
/// alternative, whose names are typed, lets anything be typed.
pub(crate) fn number_takes(pictures: &[String], category: Category, locale: &Locale) -> impl Fn(char) -> bool + use<> {
    let mut literals: Vec<char> = locale.decimal.chars().chain(locale.grouping.chars()).collect();
    let mut places: Vec<fn(char) -> bool> = Vec::new();
    let mut any = false;
    for alternative in pictures.iter().flat_map(|p| split_alternatives(p)) {
        match categorized(alternative.trim(), category) {
            Some((Category::Num, body)) => literals
                .extend(num_picture(body, locale).into_iter().filter(|&(c, q)| is_num_literal(c, q)).map(|(c, _)| c)),
            Some((Category::Text, body)) => {
                for (c, q) in unquoted(body) {
                    match text_place(c, q) {
                        Some(fits) => places.push(fits),
                        None => literals.push(c),
                    }
                }
            }
            Some((Category::Date | Category::Time, _)) => any = true,
            None => {}
        }
    }
    move |c: char| {
        any || c.is_ascii_digit()
            || c.is_whitespace()
            || ".,-+".contains(c)
            || literals.contains(&c)
            || places.iter().any(|fits| fits(c))
    }
}

/// Typed number `typed` read through number picture `picture` (its characters, each with
/// whether it was quoted): its digits with a point; None if it doesn't fit.
fn parse_num(picture: &[(char, bool)], typed: &str, locale: &Locale) -> Option<String> {
    // The picture's literals (`'EUR'`, the dashes of `99-99999`) go, each run of them once and
    // whole, so a digit or point in one doesn't take the number's; the locale's grouping goes
    // too, and its decimal becomes a point.
    let mut runs: Vec<String> = vec![String::new()];
    for &(c, q) in picture {
        if is_num_literal(c, q) {
            runs.last_mut().unwrap().push(c);
        } else if !runs.last().unwrap().is_empty() {
            runs.push(String::new());
        }
    }
    let mut rest = typed.trim().to_string();
    for run in runs.iter().map(|r| r.trim()).filter(|r| !r.is_empty()) {
        rest = rest.trim_start().to_string();
        // A leading sign is the number's, not a literal dash's.
        let signs = ['-', '+'];
        let from = if rest.starts_with(signs) && run.starts_with(signs) { 1 } else { 0 };
        if let Some(at) = rest[from..].find(run).map(|at| at + from) {
            rest.replace_range(at..at + run.len(), "");
        }
    }
    let rest = rest.trim();
    let mut out = String::new();
    let decimal = locale.decimal.chars().next().unwrap_or('.');
    let grouping = locale.grouping.chars().next().unwrap_or(',');
    for (i, c) in rest.chars().enumerate() {
        match c {
            '0'..='9' => out.push(c),
            '-' | '+' if i == 0 => out.push(c),
            _ if c == decimal && !out.contains('.') => out.push('.'),
            _ if c == grouping || c.is_whitespace() => {}
            _ => return None,
        }
    }
    // No point without a fraction after it.
    let out = out.trim_start_matches('+').trim_end_matches('.').to_string();
    if !out.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    // It must fit the picture's places.
    format_num(picture, &out, locale)?;
    Some(out)
}

/// Typed text `typed` read through text pattern `picture` (as for [`parse_num`]): the characters
/// that go in its places, typed with its literals or without; None if it doesn't fit.
fn parse_text(picture: &[(char, bool)], typed: &str) -> Option<String> {
    let typed = typed.trim();
    // As the picture shows it, literals and all.
    let mut chars = typed.chars();
    let mut out = String::new();
    let full = picture.iter().all(|&(c, q)| match text_place(c, q) {
        Some(fits) => chars.next().filter(|&v| fits(v)).map(|v| out.push(v)).is_some(),
        None => chars.next() == Some(c),
    }) && chars.next().is_none();
    if full {
        return Some(out);
    }
    // Or only the characters that go in its places.
    let places: Vec<fn(char) -> bool> = picture.iter().filter_map(|&(c, q)| text_place(c, q)).collect();
    let bare: Vec<char> = typed.chars().filter(|c| !c.is_whitespace()).collect();
    (bare.len() == places.len() && bare.iter().zip(&places).all(|(&c, fits)| fits(c)))
        .then(|| bare.into_iter().collect())
}
