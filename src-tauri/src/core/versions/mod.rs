//! Minecraft version predicates. An unrecognised expression is distinct from a mismatch.
pub mod compatibility;
use crate::models::mod_file::VersionRule;
use std::cmp::Ordering::{self, Equal, Greater, Less};

struct Numeric<'a> {
    parts: Vec<u64>,
    pre: Option<&'a str>,
}

impl<'a> Numeric<'a> {
    fn parse(value: &'a str) -> Option<Self> {
        let base = value.split('+').next()?;
        let (core, pre) = base
            .split_once('-')
            .map_or((base, None), |(c, p)| (c, Some(p)));
        let parts = core
            .split('.')
            .map(|s| s.parse().ok())
            .collect::<Option<_>>()?;
        Some(Self { parts, pre })
    }
    fn part(&self, i: usize) -> u64 {
        self.parts.get(i).copied().unwrap_or(0)
    }
    fn compare(&self, other: &Self, maven: bool) -> Ordering {
        for i in 0..self.parts.len().max(other.parts.len()) {
            let ord = self.part(i).cmp(&other.part(i));
            if ord != Equal {
                return ord;
            }
        }
        match (self.pre, other.pre) {
            (None, None) => Equal,
            (None, _) => Greater,
            (_, None) => Less,
            (Some(a), Some(b)) => {
                let mut left = a.split(|c| c == '.' || (maven && c == '-'));
                let mut right = b.split(|c| c == '.' || (maven && c == '-'));
                loop {
                    let ord = match (left.next(), right.next()) {
                        (None, None) => return Equal,
                        (None, _) => return Less,
                        (_, None) => return Greater,
                        (Some(a), Some(b)) if a.is_empty() || b.is_empty() => a.cmp(b),
                        (Some(a), Some(b)) => match (a.parse::<u64>(), b.parse::<u64>()) {
                            (Ok(x), Ok(y)) => x.cmp(&y),
                            (Ok(_), _) => Less,
                            (_, Ok(_)) => Greater,
                            _ if maven => maven_qualifier(a).cmp(&maven_qualifier(b)),
                            _ => a.cmp(b),
                        },
                    };
                    if ord != Equal {
                        return ord;
                    }
                }
            }
        }
    }
}

fn maven_qualifier(s: &str) -> (u8, String) {
    let s = s.to_ascii_lowercase();
    let rank = match s.as_str() {
        "alpha" => 0,
        "beta" => 1,
        "milestone" => 2,
        "rc" | "cr" => 3,
        "snapshot" => 4,
        _ => 5,
    };
    (rank, s)
}

fn combine(values: impl Iterator<Item = Option<bool>>, all: bool) -> Option<bool> {
    let mut result = Some(all);
    let mut seen = false;
    for x in values {
        seen = true;
        match x {
            Some(v) if v != all => return Some(v),
            None => result = None,
            _ => {}
        }
    }
    if seen { result } else { None }
}

fn predicate(value: &str, token: &str, quilt: bool) -> Option<bool> {
    if matches!(token, "*" | "any") {
        return Some(true);
    }
    let op = [">=", "<=", ">", "<", "=", "~", "^"]
        .into_iter()
        .find(|op| token.starts_with(op))
        .unwrap_or("");
    let target = &token[op.len()..];
    if target.is_empty() {
        return None;
    }
    if target.split('.').any(|p| matches!(p, "x" | "X" | "*")) {
        let mut wildcard = false;
        let mut prefix = Vec::new();
        for p in target.split('.') {
            if matches!(p, "x" | "X" | "*") {
                wildcard = true;
            } else if wildcard {
                return None;
            } else {
                prefix.push(p.parse::<u64>().ok()?);
            }
        }
        if !matches!(op, "" | "=") {
            return None;
        }
        let v = Numeric::parse(value)?;
        return Some(prefix.into_iter().enumerate().all(|(i, x)| v.part(i) == x));
    }
    if op == "=" || (op.is_empty() && !quilt) {
        return Some(value == target);
    }
    let Some(t) = Numeric::parse(target) else {
        return op.is_empty().then_some(value == target);
    };
    let v = Numeric::parse(value)?;
    let order = v.compare(&t, false);
    Some(match op {
        ">=" => order != Less,
        "<=" => order != Greater,
        ">" => order == Greater,
        "<" => order == Less,
        "~" => order != Less && v.part(0) == t.part(0) && v.part(1) == t.part(1),
        // Quilt treats an unprefixed semantic version as a caret range.
        "^" | "" => order != Less && v.part(0) == t.part(0),
        _ => return None,
    })
}

fn maven(value: &str, mut input: &str) -> Option<bool> {
    if !input.starts_with(['[', '(']) {
        return predicate(value, input, false);
    }
    let mut intervals = Vec::new();
    loop {
        let start = input.chars().next()?;
        if !matches!(start, '[' | '(') {
            return None;
        }
        let end = input.find([']', ')'])?;
        let closed = input.as_bytes()[end] == b']';
        let inner = input[1..end].trim();
        if let Some((lo, hi)) = inner.split_once(',') {
            let check = |bound: &str, inclusive: bool, order: Ordering| {
                let b = bound.trim();
                if b.is_empty() {
                    return Some(true);
                }
                let cmp = Numeric::parse(value)?.compare(&Numeric::parse(b)?, true);
                Some(cmp == order || (inclusive && cmp == Equal))
            };
            intervals.push(combine(
                [check(lo, start == '[', Greater), check(hi, closed, Less)].into_iter(),
                true,
            ));
        } else if start == '[' && closed && !inner.is_empty() {
            intervals.push(Some(value == inner));
        } else {
            return None;
        }
        input = input[end + 1..].trim();
        if input.is_empty() {
            break;
        }
        input = input.strip_prefix(',')?.trim_start();
    }
    combine(intervals.into_iter(), false)
}

pub fn matches(value: &str, rule: &VersionRule) -> Option<bool> {
    use VersionRule::*;
    let v = value.trim();
    if v.is_empty() {
        return None;
    }
    match rule {
        Fabric(s) => combine(s.split_whitespace().map(|t| predicate(v, t, false)), true),
        Quilt(s) => predicate(v, s.trim(), true),
        Maven(s) => maven(v, s.trim()),
        All(rules) => combine(rules.iter().map(|r| matches(v, r)), true),
        Any(rules) => combine(rules.iter().map(|r| matches(v, r)), false),
        Unknown => None,
    }
}

// Old metadata can contain a range string without its loader syntax.
fn matches_untyped_requirement(version: &str, range: &str) -> bool {
    let range = range.trim();
    if range.starts_with(['[', '(']) {
        return maven(version.trim(), range) == Some(true);
    }
    range
        .split(',')
        .any(|s| matches(version, &VersionRule::Fabric(s.trim().to_owned())) == Some(true))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn version_matrix() {
        for (v, r, expected) in [
            ("1.20.1", "1.20.1", true),
            ("1.20.1", ">=1.16.2", true),
            ("1.20.1", "~1.20-", true),
            ("1.20.1", "1.20.x", true),
            ("1.20.1", "[1.20,1.21)", true),
            ("1.21", "[1.20,1.21)", false),
            ("1.21.1", "1.21.10", false),
            ("1.21.10", "1.21.1", false),
            ("26.4", ">=26.3 <27", true),
            ("26.4", "26.4-snapshot-7", false),
            ("26.4", "26.4-rc-1", false),
            ("26.1.2", "26.1.x", true),
            ("26.4", "*", true),
            ("1.21.10", ">1.21.9", true),
            ("26.4-rc-1", "<26.4", true),
            ("1.20.1", "[1.20.1]", true),
            ("1.21", "(,1.21]", true),
            ("1.20.1", "[1.20.1,)", true),
            ("1.19", "(1.19,1.21)", false),
            ("26.4", "(,1.20],[26.3,)", true),
            ("1.21", "(,1.20],[26.3,)", false),
            ("1.21.1", "^1.20", true),
            ("24w14a", "24w14a", true),
            ("1.21", "<=1.21", true),
            ("1.20.2", "=1.20.1", false),
        ] {
            assert_eq!(matches_untyped_requirement(v, r), expected, "{v} vs {r}");
            let rule = if r.starts_with(['[', '(']) {
                VersionRule::Maven(r.into())
            } else {
                VersionRule::Fabric(r.into())
            };
            assert_eq!(matches(v, &rule), Some(expected), "{v} vs {rule:?}");
        }
    }
    #[test]
    fn loader_specific_exact_and_compound_rules() {
        use VersionRule::*;
        for (game, other) in [
            ("1.21.1", "1.21.10"),
            ("1.21.10", "1.21.1"),
            ("26.4", "26.4-rc-1"),
            ("26.4", "26.4-snapshot-7"),
        ] {
            for rule in [
                Fabric(other.into()),
                Quilt(format!("={other}")),
                Maven(format!("[{other}]")),
            ] {
                assert_eq!(matches(game, &rule), Some(false), "{game} vs {rule:?}");
            }
        }
        assert_eq!(
            matches(
                "26.4",
                &All(vec![Quilt(">=26.3".into()), Quilt("<27".into())])
            ),
            Some(true)
        );
        assert_eq!(matches("26.4", &Maven("[26.3,27)".into())), Some(true));
        assert_eq!(matches("1.21.10", &Quilt("1.21.1".into())), Some(true));
    }
}
