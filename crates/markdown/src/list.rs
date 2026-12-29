//! Lists: recognizing markers and continuing them on Enter.

/// Length of the list marker with indentation, checkbox and trailing space.
pub fn marker_len(line: &str) -> Option<usize> {
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let rest = &line[indent..];
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let bullet = if digits > 0 {
        rest[digits..]
            .starts_with(['.', ')'])
            .then_some(digits + 1)?
    } else {
        rest.starts_with(['-', '*', '+']).then_some(1)?
    };
    let after = &rest[bullet..];
    if !after.starts_with(' ') {
        return None;
    }
    let bytes = after.as_bytes();
    let checkbox = bytes.len() >= 5 && bytes[1] == b'[' && bytes[3] == b']' && bytes[4] == b' ';
    Some(indent + bullet + if checkbox { 5 } else { 1 })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Enter {
    /// Start the next line with this text.
    Continue(String),
    /// The item is empty: remove its marker instead of adding a line.
    Finish,
}

/// What Enter does at the end of (or inside) `line`.
pub fn on_enter(line: &str) -> Enter {
    let quote = line
        .bytes()
        .take_while(|b| matches!(b, b' ' | b'>'))
        .count();
    let quote = if line[..quote].contains('>') {
        quote
    } else {
        0
    };
    let (prefix, body) = line.split_at(quote);
    let Some(len) = marker_len(body) else {
        if quote > 0 {
            return if body.is_empty() {
                Enter::Finish
            } else {
                Enter::Continue(prefix.to_owned())
            };
        }
        let indent = body.len() - body.trim_start_matches([' ', '\t']).len();
        return Enter::Continue(body[..indent].to_owned());
    };
    if body[len..].trim().is_empty() {
        return Enter::Finish;
    }
    let marker = &body[..len];
    let digits = marker.trim_start();
    let digits = &digits[..digits.bytes().take_while(u8::is_ascii_digit).count()];
    let marker = match digits.parse::<u64>() {
        Ok(number) => marker.replacen(digits, &number.saturating_add(1).to_string(), 1),
        Err(_) => marker.replacen("[x]", "[ ]", 1).replacen("[X]", "[ ]", 1),
    };
    Enter::Continue(format!("{prefix}{marker}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn next(line: &str) -> String {
        match on_enter(line) {
            Enter::Continue(text) => text,
            Enter::Finish => "<finish>".into(),
        }
    }

    #[test]
    fn continues_lists() {
        assert_eq!(next("- a"), "- ");
        assert_eq!(next("\t* [x] hotovo"), "\t* [ ] ");
        assert_eq!(next("  9. devět"), "  10. ");
        assert_eq!(next("> citát"), "> ");
        assert_eq!(next("> - v citátu"), "> - ");
        assert_eq!(next("    odsazené"), "    ");
        assert_eq!(next("text"), "");
        assert_eq!(next("- [ ] "), "<finish>");
        assert_eq!(next("> "), "<finish>");
        assert_eq!(next("-bez mezery"), "");
        assert_eq!(next("*kurzíva*"), "");
    }
}
