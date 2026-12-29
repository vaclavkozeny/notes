//! Commands offered while writing formulas. The names of symbols and macros
//! come from the sources of RaTeX (`assets/math-names.txt`), everything else
//! from its registry. A test renders every item.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

use ratex_parser::functions::{ArgType, FUNCTIONS};
use ratex_parser::macro_expander::{MacroDefinition, MacroExpander};
use ratex_parser::{Mode, ParseNode};

/// Place for the cursor in a template.
pub const STOP: char = '•';

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    /// Shown and searched, without a backslash.
    pub name: String,
    pub template: String,
    /// What to draw in the menu.
    pub sample: String,
}

/// Not useful in notes, or they do not stand on their own.
const HIDDEN: &[&str] = &[
    "prooftree",
    "negmedspace",
    "negthickspace",
    "negthinspace",
    "DOTSB",
    "DOTSI",
    "DOTSX",
    "TextOrMath",
    "angln",
    "atop",
    "atopwithdelims",
    "above",
    "abovewithdelims",
    "arrayrulewidth",
    "begin",
    "begingroup",
    "bgroup",
    "blue",
    "brace",
    "brack",
    "buildrel",
    "char",
    "choose",
    "cnums",
    "cr",
    "csname",
    "def",
    "edef",
    "egroup",
    "else",
    "end",
    "endcsname",
    "endgroup",
    "errmessage",
    "expandafter",
    "fi",
    "futurelet",
    "gdef",
    "genfrac",
    "global",
    "gray",
    "green",
    "gvertneqq",
    "hline",
    "hdashline",
    "href",
    "hskip",
    "html",
    "htmlClass",
    "htmlData",
    "htmlId",
    "htmlStyle",
    "htmlmathml",
    "htmlext",
    "includegraphics",
    "kern",
    "left",
    "let",
    "limits",
    "long",
    "lvertneqq",
    "mathchoice",
    "mathopen",
    "mathclose",
    "message",
    "middle",
    "mkern",
    "mskip",
    "newcommand",
    "newline",
    "nobreak",
    "noexpand",
    "nolimits",
    "nonumber",
    "notag",
    "orange",
    "ordinarycolon",
    "over",
    "overwithdelims",
    "pink",
    "providecommand",
    "purple",
    "raise",
    "red",
    "relax",
    "renewcommand",
    "right",
    "tag",
    "tmspace",
    "tripledash",
    "url",
    "verb",
    "xdef",
    "minuso",
    "allowbreak",
    "vcenter",
    "hbox",
    "mathstrut",
    "nshortmid",
    "nshortparallel",
    "varsubsetneq",
    "varsubsetneqq",
    "varsupsetneq",
    "varsupsetneqq",
    "nleqq",
    "nleqslant",
    "ngeqq",
    "ngeqslant",
    "nsubseteqq",
    "nsupseteqq",
    "imath@",
    "ce",
    "pu",
    "bra@set",
    "phase",
];

/// The most usual ones first; the others are ordered by the alphabet.
const COMMON: &[&str] = &[
    "frac",
    "sqrt",
    "sum",
    "int",
    "lim",
    "infty",
    "cdot",
    "alpha",
    "beta",
    "gamma",
    "delta",
    "epsilon",
    "varepsilon",
    "lambda",
    "mu",
    "pi",
    "sigma",
    "omega",
    "varphi",
    "phi",
    "theta",
    "rho",
    "tau",
    "Delta",
    "Omega",
    "Sigma",
    "partial",
    "nabla",
    "text",
    "mathbb",
    "mathrm",
    "mathcal",
    "mathbf",
    "vec",
    "hat",
    "bar",
    "overline",
    "tilde",
    "dot",
    "ddot",
    "leq",
    "geq",
    "neq",
    "approx",
    "equiv",
    "sim",
    "times",
    "pm",
    "to",
    "rightarrow",
    "Rightarrow",
    "Leftrightarrow",
    "leftarrow",
    "implies",
    "iff",
    "in",
    "notin",
    "subset",
    "subseteq",
    "cup",
    "cap",
    "forall",
    "exists",
    "sin",
    "cos",
    "tan",
    "ln",
    "log",
    "exp",
    "max",
    "min",
    "prod",
    "binom",
    "pmatrix",
    "bmatrix",
    "matrix",
    "cases",
    "aligned",
    "ldots",
    "cdots",
    "quad",
    "mid",
];

/// Written by hand, because they consist of two commands.
const PAIRS: &[(&str, &str)] = &[
    ("left(", r"\left(•\right)"),
    ("left[", r"\left[•\right]"),
    ("left{", r"\left\{•\right\}"),
    ("left|", r"\left|•\right|"),
];

const SAMPLES: [&str; 6] = ["a", "b", "c", "d", "e", "f"];

pub static COMMANDS: LazyLock<Vec<Command>> = LazyLock::new(build);

fn sample(kind: Option<ArgType>, index: usize) -> &'static str {
    match kind {
        Some(ArgType::Color) => "red",
        Some(ArgType::Size) => "1em",
        _ => SAMPLES[index.min(SAMPLES.len() - 1)],
    }
}

/// Limits a big operator usually has.
fn limits(name: &str) -> &'static str {
    let Ok(nodes) = ratex_parser::parse(&format!("\\{name}")) else {
        return "";
    };
    match nodes.first() {
        Some(ParseNode::Op { symbol: true, .. }) => "_{•}^{}",
        Some(ParseNode::Op { limits: true, .. } | ParseNode::OperatorName { limits: true, .. }) => {
            "_{•}"
        }
        _ => "",
    }
}

fn build() -> Vec<Command> {
    let hidden: HashSet<_> = HIDDEN.iter().copied().collect();
    let mut commands: BTreeMap<String, Command> = BTreeMap::new();
    let mut add = |name: &str, template: String, sample: String| {
        commands.entry(template.clone()).or_insert(Command {
            name: name.to_owned(),
            template,
            sample,
        });
    };
    let is_plain = |name: &str| name.bytes().all(|b| b.is_ascii_alphabetic());

    for (name, spec) in FUNCTIONS.iter() {
        let Some(name) = name.strip_prefix('\\') else {
            continue;
        };
        if !is_plain(name) || hidden.contains(name) || spec.infix || !spec.allowed_in_math {
            continue;
        }
        let kinds = |ix: usize| spec.arg_types.as_ref().and_then(|t| t.get(ix).copied());
        let arguments: String = (0..spec.num_args)
            .map(|ix| {
                let kind = kinds(spec.num_optional_args + ix).or(kinds(ix));
                format!("{{{}}}", sample(kind, ix))
            })
            .collect();
        let empty = |stop: bool, count: usize| -> String {
            (0..count)
                .map(|ix| if stop && ix == 0 { "{•}" } else { "{}" })
                .collect()
        };
        if spec.node_type == "delimsizing" {
            // A bracket follows, not a group.
            add(name, format!("\\{name}"), format!("\\{name}("));
            continue;
        }
        if spec.num_args == 0 {
            let limits = limits(name);
            add(name, format!("\\{name}{limits}"), format!("\\{name}"));
            continue;
        }
        add(
            name,
            format!("\\{name}{}", empty(true, spec.num_args)),
            format!("\\{name}{arguments}"),
        );
        let optional = kinds(0);
        let is_math = matches!(optional, None | Some(ArgType::Math | ArgType::Original));
        if spec.num_optional_args == 1 && is_math {
            add(
                name,
                format!("\\{name}[•]{}", empty(false, spec.num_args)),
                format!("\\{name}[n]{arguments}"),
            );
        }
    }

    let macros = MacroExpander::new("", Mode::Math);
    for name in include_str!("../assets/math-names.txt").lines() {
        if hidden.contains(name) || FUNCTIONS.contains_key(format!("\\{name}").as_str()) {
            continue;
        }
        let count = match macros.get_macro(&format!("\\{name}")) {
            Some(MacroDefinition::Tokens { num_args, .. }) => *num_args,
            Some(MacroDefinition::Text(text)) => (1..=9)
                .rfind(|n| text.contains(&format!("#{n}")))
                .unwrap_or(0),
            _ => 0,
        };
        let parses = |latex: String| ratex_parser::parse(&latex).is_ok();
        let count = if count == 0 && !parses(format!("\\{name}")) {
            // Defined by code or by another macro.
            usize::from(parses(format!("\\{name}{{x}}")))
        } else {
            count
        };
        let arguments: String = (0..count)
            .map(|ix| format!("{{{}}}", SAMPLES[ix]))
            .collect();
        let stops: String = (0..count)
            .map(|ix| if ix == 0 { "{•}" } else { "{}" })
            .collect();
        let limits = if count == 0 { limits(name) } else { "" };
        add(
            name,
            format!("\\{name}{stops}{limits}"),
            format!("\\{name}{arguments}"),
        );
    }

    for (name, spec) in ratex_parser::environments::ENVIRONMENTS.iter() {
        // Those with parameters need a specification of columns.
        if spec.num_args > 0 || !is_plain(name) || hidden.contains(name) {
            continue;
        }
        let body = if name.contains("atrix") { "a & b" } else { "a" };
        add(
            name,
            format!("\\begin{{{name}}}•\\end{{{name}}}"),
            format!("\\begin{{{name}}}{body}\\end{{{name}}}"),
        );
    }
    for (name, template) in PAIRS {
        add(name, (*template).into(), template.replace(STOP, "x"));
    }

    let order: HashMap<_, _> = COMMON
        .iter()
        .enumerate()
        .map(|(ix, name)| (*name, ix))
        .collect();
    let mut commands: Vec<_> = commands.into_values().collect();
    commands.sort_by_key(|command| {
        let common = order.get(command.name.as_str()).copied();
        (
            common.unwrap_or(usize::MAX),
            command.name.to_lowercase(),
            command.template.contains('['),
        )
    });
    commands
}

/// Best matches for what was written, without the backslash. `used` says how
/// often a command was confirmed.
pub fn find<'a>(
    query: &str,
    commands: impl Iterator<Item = &'a Command>,
    used: &HashMap<String, u32>,
    limit: usize,
) -> Vec<&'a Command> {
    let lower = query.to_lowercase();
    let mut found: Vec<_> = commands
        .enumerate()
        .filter_map(|(ix, command)| {
            let name = command.name.to_lowercase();
            let class = if command.name == query {
                0
            } else if name.starts_with(&lower) {
                1
            } else if query.len() >= 3 && name.contains(&lower) {
                2
            } else {
                return None;
            };
            let times = used.get(&command.name).copied().unwrap_or(0);
            // `Del` means `\Delta`, `del` rather `\delta`.
            let other_case = !command.name.starts_with(query);
            Some(((class, u32::MAX - times, other_case, ix), command))
        })
        .collect();
    found.sort_by_key(|(key, _)| *key);
    found.into_iter().take(limit).map(|(_, c)| c).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template(name: &str) -> Vec<&'static str> {
        COMMANDS
            .iter()
            .filter(|c| c.name == name)
            .map(|c| c.template.as_str())
            .collect()
    }

    #[test]
    fn everything_can_be_rendered() {
        let mut broken = Vec::new();
        for command in COMMANDS.iter() {
            // Templates are complete formulas even before they are filled in.
            let filled = command.template.replace(STOP, "x");
            for latex in [&command.sample, &filled] {
                if command.sample.ends_with('(') && latex == &filled {
                    continue;
                }
                let is_length = command.sample.contains("1em") || command.sample.contains("red");
                if is_length && latex == &filled {
                    continue;
                }
                if let Err(error) = crate::math::render(latex, 20., false, gpui::white()) {
                    broken.push(format!("{latex}: {error}"));
                }
            }
        }
        assert!(COMMANDS.len() > 500, "{}", COMMANDS.len());
        assert!(broken.is_empty(), "{}\n{}", broken.len(), broken.join("\n"));
    }

    #[test]
    fn templates_follow_definitions() {
        assert_eq!(template("sum"), ["\\sum_{•}^{}"]);
        assert_eq!(template("int"), ["\\int_{•}^{}"]);
        assert_eq!(template("lim"), ["\\lim_{•}"]);
        assert_eq!(template("sin"), ["\\sin"]);
        assert_eq!(template("frac"), ["\\frac{•}{}"]);
        assert_eq!(template("binom"), ["\\binom{•}{}"]);
        assert_eq!(template("sqrt"), ["\\sqrt{•}", "\\sqrt[•]{}"]);
        assert_eq!(template("mathbb"), ["\\mathbb{•}"]);
        assert_eq!(template("text"), ["\\text{•}"]);
        assert_eq!(template("pmatrix"), ["\\begin{pmatrix}•\\end{pmatrix}"]);
        assert_eq!(template("cases"), ["\\begin{cases}•\\end{cases}"]);
        assert_eq!(template("delta"), ["\\delta"]);
        for name in COMMON {
            assert!(!template(name).is_empty(), "{name}");
        }
    }

    #[test]
    fn order_of_the_menu() {
        let names = |query: &str, used: &HashMap<String, u32>| -> Vec<String> {
            find(query, COMMANDS.iter(), used, 3)
                .iter()
                .map(|c| c.name.clone())
                .collect()
        };
        let none = HashMap::new();
        assert_eq!(names("del", &none)[..2], ["delta", "Delta"]);
        assert_eq!(names("Del", &none)[..2], ["Delta", "delta"]);
        assert_eq!(names("in", &none)[0], "in");
        let used = HashMap::from([("epsilon".to_owned(), 1), ("eta".to_owned(), 5)]);
        assert_eq!(names("e", &used)[..2], ["eta", "epsilon"]);
    }
}
