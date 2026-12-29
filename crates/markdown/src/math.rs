//! Where formulas are while they are being written.

use crate::preview::{closing_dollar, closing_run};

/// Start of the formula in a line of text around `column`, if there is one.
/// `known` are closing dollars added by the editor; the usual rules that
/// distinguish formulas from prices do not apply to them.
pub fn formula_at(line: &str, column: usize, known: &[usize]) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut at = 0;
    while at < column.min(bytes.len()) {
        match bytes[at] {
            b'\\' => at += 2,
            b'`' => {
                let run = bytes[at..].iter().take_while(|b| **b == b'`').count();
                at += run;
                if let Some(len) = closing_run(&line[at..], b'`', run) {
                    at += len + run;
                }
            }
            b'$' => {
                // `$|$` is an empty formula, not a delimiter of a display one.
                let double = bytes.get(at + 1) == Some(&b'$') && column != at + 1;
                let run = if double { 2 } else { 1 };
                let start = at + run;
                // An unfinished `\` does not hide the dollar behind it.
                let ours = known.iter().filter(|end| **end >= start).min();
                let ours = ours.map(|end| end - start);
                let found = closing_dollar(&line[start..], run);
                let Some(len) = ours.into_iter().chain(found).min() else {
                    at = start;
                    continue;
                };
                let end = start + len;
                let content = line.get(start..end)?;
                let valid = run == 2
                    || known.contains(&end)
                    || (!content.is_empty()
                        && content.trim() == content
                        && !bytes.get(end + 1).is_some_and(u8::is_ascii_digit));
                if !valid {
                    at = start;
                    continue;
                }
                if (start..=end).contains(&column) {
                    return Some(start);
                }
                at = end + run;
            }
            _ => at += 1,
        }
    }
    None
}

/// Whether the end of `before` is inside of `\text{…}` and similar.
pub fn in_text(before: &str) -> bool {
    let mut groups: Vec<bool> = Vec::new();
    let mut command = "";
    let mut rest = before;
    while let Some(c) = rest.chars().next() {
        match c {
            '\\' => {
                let name = rest[1..]
                    .bytes()
                    .take_while(u8::is_ascii_alphabetic)
                    .count();
                if name == 0 {
                    let escaped = rest[1..].chars().next().map_or(0, char::len_utf8);
                    rest = &rest[1 + escaped..];
                    command = "";
                } else {
                    command = &rest[1..1 + name];
                    rest = &rest[1 + name..];
                }
                continue;
            }
            '{' => {
                let outside = groups.last().copied().unwrap_or(false);
                let is_text = command.starts_with("text") && !command.starts_with("textcolor")
                    || matches!(command, "mbox" | "hbox");
                groups.push(outside || is_text);
                command = "";
            }
            '}' => {
                groups.pop();
                command = "";
            }
            ' ' => {}
            _ => command = "",
        }
        rest = &rest[c.len_utf8()..];
    }
    groups.last().copied().unwrap_or(false)
}

/// Places where a long formula can continue on the next row: after relations
/// and signs outside of all brackets. Empty when it cannot be divided.
pub fn breaks(latex: &str) -> Vec<usize> {
    const OPERATORS: &[&str] = &[
        "to",
        "rightarrow",
        "Rightarrow",
        "leftarrow",
        "Leftarrow",
        "leftrightarrow",
        "Leftrightarrow",
        "implies",
        "iff",
        "mapsto",
        "in",
        "notin",
        "ni",
        "le",
        "leq",
        "ge",
        "geq",
        "ne",
        "neq",
        "approx",
        "equiv",
        "sim",
        "simeq",
        "cong",
        "propto",
        "ll",
        "gg",
        "subset",
        "subseteq",
        "supset",
        "supseteq",
        "cup",
        "cap",
        "setminus",
        "land",
        "lor",
        "wedge",
        "vee",
        "pm",
        "mp",
        "times",
        "cdot",
        "oplus",
        "otimes",
        "quad",
        "qquad",
        "colon",
    ];
    let mut out = Vec::new();
    let mut depth = 0_i32;
    let mut at = 0;
    while let Some(c) = latex[at..].chars().next() {
        let mut len = c.len_utf8();
        let mut is_operator = false;
        match c {
            '{' | '(' | '[' => depth += 1,
            '}' | ')' | ']' => depth -= 1,
            '&' if depth <= 0 => return Vec::new(),
            '=' | '<' | '>' | '+' | '-' | ',' | ';' => is_operator = true,
            '\\' => {
                let rest = &latex[at + 1..];
                let name = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
                len = 1 + name.max(rest.chars().next().map_or(0, char::len_utf8));
                match &rest[..name] {
                    "left" | "begin" => depth += 1,
                    "right" | "end" => depth -= 1,
                    // They change everything behind them.
                    "color" | "displaystyle" | "textstyle" | "over" | "choose" | "tag" => {
                        return Vec::new();
                    }
                    "" if rest.starts_with('{') => depth += 1,
                    "" if rest.starts_with('}') => depth -= 1,
                    "" if rest.starts_with('\\') && depth <= 0 => return Vec::new(),
                    name => is_operator = OPERATORS.contains(&name),
                }
                // The bracket belongs to the command.
                if matches!(&rest[..name], "left" | "right") {
                    let bracket = latex[at + len..].trim_start();
                    let spaces = latex.len() - at - len - bracket.len();
                    let escaped = usize::from(bracket.starts_with('\\'));
                    let first = bracket[escaped..].chars().next();
                    if escaped == 0 || !first.is_some_and(|c| c.is_ascii_alphabetic()) {
                        len += spaces + escaped + first.map_or(0, char::len_utf8);
                    }
                }
            }
            _ => {}
        }
        at += len;
        let rest = latex[at..].trim_start();
        let has_script = rest.starts_with(['_', '^', '=', '>']);
        // A sign at the beginning belongs to what follows it.
        let last = out.last().copied().unwrap_or(0);
        let is_first = latex[last..at - len].trim().is_empty();
        if is_operator && depth == 0 && !has_script && !rest.is_empty() && !is_first {
            out.push(at);
        }
    }
    if depth == 0 { out } else { Vec::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breaks_of_long_formulas() {
        let parts = |latex: &str| -> Vec<String> {
            let mut from = 0;
            let ends = breaks(latex).into_iter().chain([latex.len()]);
            ends.map(|end| latex[std::mem::replace(&mut from, end)..end].to_owned())
                .collect()
        };
        assert_eq!(parts("a+b = c"), ["a+", "b =", " c"]);
        assert_eq!(parts("a = -b"), ["a =", " -b"]);
        assert_eq!(parts(r"-x \to (a+b)_{i=1}"), [r"-x \to", " (a+b)_{i=1}"]);
        assert_eq!(
            parts(r"\left( a+b \right) \le \{c, d\}"),
            [r"\left( a+b \right) \le", r" \{c, d\}"]
        );
        assert_eq!(parts(r"\left\langle a, b \right\rangle + c").len(), 2);
        for whole in [
            r"\begin{matrix} a & b \\ c \end{matrix}",
            "a & b = c",
            r"\color{red} a = b",
            "a_{=",
            "a^+",
        ] {
            assert_eq!(parts(whole).len(), 1, "{whole}");
        }
    }

    /// `|` marks the cursor.
    fn find(text: &str) -> Option<usize> {
        let column = text.find('|').unwrap();
        formula_at(&text.replacen('|', "", 1), column, &[])
    }

    #[test]
    fn formulas_around_the_cursor() {
        assert_eq!(find("a $x|$"), Some(3));
        assert_eq!(find("a $|x$ b"), Some(3));
        assert_eq!(find("a |$x$ b"), None);
        assert_eq!(find("a $x$| b"), None);
        assert_eq!(find("$x$ a| $y$"), None);
        assert_eq!(find("$$a|$$"), Some(2));
        assert_eq!(find("`$a|$`"), None);
        assert_eq!(find("za 5$ a| 6$"), None);
        assert_eq!(find(r"$\$ a|$"), Some(1));
        assert_eq!(formula_at("$$", 1, &[1]), Some(1));
        assert_eq!(formula_at("$a $", 3, &[3]), Some(1));
        assert_eq!(formula_at("$a $", 3, &[]), None);
    }

    #[test]
    fn text_inside_of_formulas() {
        assert!(in_text(r"\text{ahoj"));
        assert!(in_text(r"x + \textbf {a {b"));
        assert!(!in_text(r"\text{ahoj} x"));
        assert!(!in_text(r"\frac{a"));
        assert!(!in_text(r"\textcolor{red"));
        assert!(!in_text(r"\{\}"));
    }
}
