//! A vanilla `execute` line taken apart (design 3.11, #13): its
//! subcommands, what each provides to the rest of the line and forks it
//! over, and the command after `run`. Built on the parts of a line parsed
//! against the tree ([`crate::parse`]), so that a subcommand keyword is
//! one the tree knows and the `as` of `positioned as` is not mistaken for
//! a fork of its own.

use std::ops::Range;

use crate::parse::{Arg, Part};

/// An `execute` line: its subcommands in order, and the parts of the
/// command after `run`, when there is one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chain<'a> {
    pub subcommands: Vec<Subcommand<'a>>,
    pub run: Option<&'a [Part]>,
}

/// One subcommand: its keyword literal first, then its own literals and
/// arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Subcommand<'a> {
    pub parts: &'a [Part],
}

/// What a subcommand runs the rest of the line once per.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fork<'a> {
    /// Once per entity the selector matches: `as`, `at`, `positioned as`,
    /// `rotated as`, `facing entity`.
    Selector(&'a Arg),
    /// Once per passenger of the executor: `on passengers`. The other
    /// relations name at most one entity.
    Passengers,
}

/// The `execute` chain of a parsed line, or `None` when the line is not
/// an `execute`. `parts` may be what follows a `run`, so that a nested
/// `execute` is taken apart the same way.
pub fn chain(parts: &[Part]) -> Option<Chain<'_>> {
    let (first, rest) = parts.split_first()?;
    if first.literal() != Some("execute") {
        return None;
    }
    let mut subcommands = Vec::new();
    let mut start = 0;
    for (i, part) in rest.iter().enumerate() {
        let Part::Literal {
            text,
            subcommand: true,
            ..
        } = part
        else {
            continue;
        };
        if i > start {
            subcommands.push(Subcommand {
                parts: &rest[start..i],
            });
        }
        if text == "run" {
            return Some(Chain {
                subcommands,
                run: Some(&rest[i + 1..]),
            });
        }
        start = i;
    }
    if start < rest.len() {
        subcommands.push(Subcommand {
            parts: &rest[start..],
        });
    }
    Some(Chain {
        subcommands,
        run: None,
    })
}

impl<'a> Subcommand<'a> {
    pub fn keyword(&self) -> &'a str {
        self.parts[0].literal().unwrap_or("")
    }

    /// The bytes of the line from the keyword to the end of the last
    /// argument.
    pub fn range(&self) -> Range<usize> {
        self.parts[0].range().start..self.parts[self.parts.len() - 1].range().end
    }

    pub fn text<'l>(&self, line: &'l str) -> &'l str {
        &line[self.range()]
    }

    /// The literal right after the keyword: the `as` of `positioned as`,
    /// the `score` of `if score`, the `result` of `store result`.
    pub fn second(&self) -> Option<&'a str> {
        self.parts.get(1).and_then(Part::literal)
    }

    pub fn args(&self) -> impl Iterator<Item = &'a Arg> {
        self.parts.iter().filter_map(Part::arg)
    }

    /// The literals of the subcommand after the keyword, and its
    /// arguments, as text: `result score #x s` for `store result score #x s`.
    pub fn rest<'l>(&self, line: &'l str) -> &'l str {
        match self.parts.get(1) {
            Some(part) => &line[part.range().start..self.range().end],
            None => "",
        }
    }

    pub fn fork(&self) -> Option<Fork<'a>> {
        match (self.keyword(), self.second()) {
            ("as" | "at", _)
            | ("positioned" | "rotated", Some("as"))
            | ("facing", Some("entity")) => self.args().next().map(Fork::Selector),
            ("on", Some("passengers")) => Some(Fork::Passengers),
            _ => None,
        }
    }

    /// Whether the rest of the line has an executor after this subcommand:
    /// `as`, `on`, `summon`.
    pub fn provides_executor(&self) -> bool {
        matches!(self.keyword(), "as" | "on" | "summon")
    }

    /// Whether the rest of the line has a position after this subcommand:
    /// `at`, `positioned`.
    pub fn provides_position(&self) -> bool {
        matches!(self.keyword(), "at" | "positioned")
    }

    /// Whether the subcommand itself reads the executor's position:
    /// `align`, `summon`, `positioned over`.
    pub fn uses_position(&self) -> bool {
        matches!(
            (self.keyword(), self.second()),
            ("align", _) | ("summon", _) | ("positioned", Some("over"))
        )
    }

    /// Whether the subcommand itself starts from the executor: `on`.
    pub fn uses_executor(&self) -> bool {
        self.keyword() == "on"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;

    fn parsed(line: &str) -> crate::parse::Parsed {
        parse(line, &[]).unwrap_or_else(|e| panic!("{line}: {}", e.message))
    }

    #[test]
    fn a_chain_is_its_subcommands_and_the_run_part() {
        let line = "execute as @e[tag=x] at @s positioned as @e rotated as @a facing entity @p eyes on passengers positioned over world_surface if score @s hp matches 1.. store result score #x s run say hi";
        let parsed = parsed(line);
        let chain = chain(&parsed.parts).unwrap();
        let keywords: Vec<&str> = chain.subcommands.iter().map(|s| s.keyword()).collect();
        assert_eq!(
            keywords,
            [
                "as",
                "at",
                "positioned",
                "rotated",
                "facing",
                "on",
                "positioned",
                "if",
                "store"
            ]
        );
        let forks: Vec<Option<String>> = chain
            .subcommands
            .iter()
            .map(|s| match s.fork() {
                Some(Fork::Selector(arg)) => Some(line[arg.range.clone()].to_owned()),
                Some(Fork::Passengers) => Some("passengers".to_owned()),
                None => None,
            })
            .collect();
        assert_eq!(
            forks,
            [
                Some("@e[tag=x]".to_owned()),
                Some("@s".to_owned()),
                Some("@e".to_owned()),
                Some("@a".to_owned()),
                Some("@p".to_owned()),
                Some("passengers".to_owned()),
                None,
                None,
                None
            ]
        );
        assert_eq!(chain.subcommands[2].text(line), "positioned as @e");
        assert_eq!(chain.subcommands[8].rest(line), "result score #x s");
        assert_eq!(
            chain.subcommands[7].text(line),
            "if score @s hp matches 1.."
        );
        let run = chain.run.unwrap();
        assert_eq!(run[0].literal(), Some("say"));
        assert_eq!(run.len(), 2);
        assert!(chain.subcommands[6].uses_position());
        assert!(chain.subcommands[5].uses_executor());
        assert!(chain.subcommands[0].provides_executor());
        assert!(chain.subcommands[1].provides_position());
    }

    #[test]
    fn a_chain_may_lack_subcommands_or_a_run_part() {
        let bare = parsed("execute run say hi");
        let bare = chain(&bare.parts).unwrap();
        assert!(bare.subcommands.is_empty());
        assert!(bare.run.is_some());
        let test = parsed("execute if entity @s[tag=x]");
        let test = chain(&test.parts).unwrap();
        assert_eq!(test.subcommands.len(), 1);
        assert_eq!(test.run, None);
        assert_eq!(chain(&parsed("say hi").parts), None);
    }

    #[test]
    fn a_nested_execute_is_a_chain_of_its_own() {
        let line = "execute as @a run execute at @s run say hi";
        let parsed = parsed(line);
        let outer = chain(&parsed.parts).unwrap();
        assert_eq!(outer.subcommands.len(), 1);
        let inner = chain(outer.run.unwrap()).unwrap();
        assert_eq!(inner.subcommands[0].text(line), "at @s");
        assert_eq!(inner.run.unwrap()[0].literal(), Some("say"));
    }
}
