//! Fractional indices: strings that keep the order of layers. The same
//! algorithm as the `fractional-indexing` package used by Excalidraw.

const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

fn digit(c: u8) -> usize {
    DIGITS.iter().position(|d| *d == c).unwrap_or(0)
}

/// Length of the integer part given by its first letter.
fn integer_len(key: &str) -> Option<usize> {
    match key.bytes().next()? {
        c @ b'a'..=b'z' => Some((c - b'a') as usize + 2),
        c @ b'A'..=b'Z' => Some((b'Z' - c) as usize + 2),
        _ => None,
    }
}

fn is_valid(key: &str) -> bool {
    integer_len(key).is_some_and(|len| {
        key.len() >= len
            && key.bytes().all(|c| DIGITS.contains(&c))
            && !key[len..].ends_with('0')
            && key != format!("A{}", "0".repeat(26))
    })
}

/// A fraction between two others; an empty `b` means one.
fn midpoint(a: &str, b: Option<&str>) -> String {
    let (a, b_bytes) = (a.as_bytes(), b.map(str::as_bytes));
    if let Some(b) = b_bytes {
        let common = b
            .iter()
            .enumerate()
            .take_while(|(ix, c)| a.get(*ix).copied().unwrap_or(b'0') == **c)
            .count();
        if common > 0 {
            let head = String::from_utf8_lossy(&b[..common]).into_owned();
            let rest = std::str::from_utf8(a.get(common..).unwrap_or_default()).unwrap_or("");
            return head + &midpoint(rest, std::str::from_utf8(&b[common..]).ok());
        }
    }
    let low = a.first().map_or(0, |c| digit(*c));
    let high = b_bytes.map_or(DIGITS.len(), |b| {
        b.first().map_or(DIGITS.len(), |c| digit(*c))
    });
    if high > low + 1 {
        return char::from(DIGITS[(low + high).div_ceil(2)]).to_string();
    }
    match b_bytes {
        Some(b) if b.len() > 1 => char::from(b[0]).to_string(),
        _ => {
            let rest = std::str::from_utf8(a.get(1..).unwrap_or_default()).unwrap_or("");
            format!("{}{}", char::from(DIGITS[low]), midpoint(rest, None))
        }
    }
}

fn step(integer: &str, up: bool) -> Option<String> {
    let mut bytes = integer.as_bytes().to_vec();
    let (last, first) = (*DIGITS.last()?, DIGITS[0]);
    for ix in (1..bytes.len()).rev() {
        let (end, start) = if up { (last, first) } else { (first, last) };
        if bytes[ix] != end {
            let d = digit(bytes[ix]);
            bytes[ix] = DIGITS[if up { d + 1 } else { d - 1 }];
            return String::from_utf8(bytes).ok();
        }
        bytes[ix] = start;
    }
    let head = bytes[0];
    let new = match (head, up) {
        (b'Z', true) => return Some("a0".into()),
        (b'a', false) => return Some("Zz".into()),
        (b'z', true) | (b'A', false) => return None,
        (_, true) => head + 1,
        (_, false) => head - 1,
    };
    let len = integer_len(char::from(new).to_string().as_str())?;
    let fill = if up { first } else { last };
    let mut out = vec![new];
    out.resize(len, fill);
    String::from_utf8(out).ok()
}

/// A key between two others. Keys that are not valid count as missing.
pub fn between(a: Option<&str>, b: Option<&str>) -> String {
    let a = a.filter(|key| is_valid(key));
    let b = b.filter(|key| is_valid(key) && a.is_none_or(|a| a < *key));
    let split = |key: &str| {
        let len = integer_len(key).unwrap_or(key.len());
        (key[..len].to_owned(), key[len..].to_owned())
    };
    match (a, b) {
        (None, None) => "a0".into(),
        (None, Some(b)) => {
            let (integer, fraction) = split(b);
            if !fraction.is_empty() {
                return integer;
            }
            step(&integer, false).unwrap_or_else(|| integer + &midpoint("", Some(&fraction)))
        }
        (Some(a), None) => {
            let (integer, fraction) = split(a);
            step(&integer, true).unwrap_or_else(|| integer + &midpoint(&fraction, None))
        }
        (Some(a), Some(b)) => {
            let ((ia, fa), (ib, fb)) = (split(a), split(b));
            if ia == ib {
                return ia + &midpoint(&fa, Some(&fb));
            }
            match step(&ia, true) {
                Some(next) if next.as_str() < b => next,
                _ => ia + &midpoint(&fa, None),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn same_as_the_original_library() {
        // Examples from its own tests.
        for (a, b, expected) in [
            (None, None, "a0"),
            (None, Some("a0"), "Zz"),
            (None, Some("Zz"), "Zy"),
            (Some("a0"), None, "a1"),
            (Some("a1"), None, "a2"),
            (Some("a0"), Some("a1"), "a0V"),
            (Some("a1"), Some("a2"), "a1V"),
            (Some("a0V"), Some("a1"), "a0l"),
            (Some("Zz"), Some("a0"), "ZzV"),
            (Some("Zz"), Some("a1"), "a0"),
            (None, Some("Y00"), "Xzzz"),
            (Some("bzz"), None, "c000"),
            (Some("a0"), Some("a0V"), "a0G"),
            (Some("a0"), Some("a0G"), "a08"),
            (Some("b125"), Some("b129"), "b127"),
            (Some("a0"), Some("a1V"), "a1"),
        ] {
            assert_eq!(between(a, b), expected, "{a:?} {b:?}");
        }
    }

    proptest! {
        #[test]
        fn always_between(places in prop::collection::vec(0usize..1000, 1..60)) {
            let mut keys: Vec<String> = Vec::new();
            for place in places {
                let ix = place % (keys.len() + 1);
                let before = ix.checked_sub(1).map(|ix| keys[ix].as_str());
                let key = between(before, keys.get(ix).map(String::as_str));
                keys.insert(ix, key);
            }
            prop_assert!(keys.windows(2).all(|pair| pair[0] < pair[1]), "{:?}", keys);
        }
    }
}
