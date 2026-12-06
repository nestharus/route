//! Parse the Markdown hand-off table format.

use crate::value::{Object, PyString, Value as V, value};
use fancy_regex::Regex;
use std::{collections::BTreeSet, sync::OnceLock};

// Same type as the crate-root alias. This child module names no crate-root
// item, so src/lib.rs <-> src/prose_table.rs cannot form a module cycle.
type Result<T> = std::result::Result<T, String>;

fn heading_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    RX.get_or_init(|| Regex::new(r"(?m)^#+\s*\d*\.?\s*Hand-offs.*?$").expect("constant pattern"))
}
fn next_heading_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    RX.get_or_init(|| Regex::new(r"^#+\s").expect("constant pattern"))
}

fn range_rx() -> &'static python_codepoints::regex::Regex {
    static RX: OnceLock<python_codepoints::regex::Regex> = OnceLock::new();
    RX.get_or_init(|| {
        python_codepoints::regex::Regex::new(
            r"`([\w.-]+)/([A-Za-z.]*?)(\d+)`\s*(?:to|through|-|–)\s*`(?:([\w.-]+)/)?\2(\d+)`",
        )
        .expect("constant pattern")
    })
}
fn token_rx() -> &'static python_codepoints::regex::Regex {
    static RX: OnceLock<python_codepoints::regex::Regex> = OnceLock::new();
    RX.get_or_init(|| python_codepoints::regex::Regex::new(r"`([^`]+)`").expect("constant pattern"))
}
fn id_rx() -> &'static python_codepoints::regex::Regex {
    static RX: OnceLock<python_codepoints::regex::Regex> = OnceLock::new();
    RX.get_or_init(|| {
        python_codepoints::regex::Regex::new(r"^[\w.-]+/[\w.-]+$").expect("constant pattern")
    })
}
fn digit_rx() -> &'static python_codepoints::regex::Regex {
    static RX: OnceLock<python_codepoints::regex::Regex> = OnceLock::new();
    RX.get_or_init(|| python_codepoints::regex::Regex::new(r"^\d$").expect("constant pattern"))
}

// Decimal endpoint arithmetic stays in the prose bridge. Captures and Unicode
// decimal membership come from the existing checked code-point regex owner.
// Endpoint size never determines the number of identifiers we allocate.
#[derive(Clone)]
struct ProseNumber(Vec<u8>);
impl ProseNumber {
    fn normalized(mut digits: Vec<u8>) -> Self {
        let first = digits
            .iter()
            .position(|d| *d != 0)
            .unwrap_or(digits.len() - 1);
        digits.drain(..first);
        Self(digits)
    }
    fn read(text: &PyString, digit: &python_codepoints::regex::Regex) -> Result<Self> {
        let mut digits = Vec::with_capacity(text.len());
        for &point in text.points() {
            let value = if (u32::from(b'0')..=u32::from(b'9')).contains(&point) {
                (point - u32::from(b'0')) as u8
            } else {
                // Unicode decimal blocks consist of adjacent groups of ten.
                // Ask the shared regex for membership rather than duplicating
                // its Unicode tables or using char::to_digit's ASCII subset.
                let mut first = point;
                while first > 0 && digit.is_match(&PyString::from_points(vec![first - 1])?)? {
                    first -= 1;
                }
                ((point - first) % 10) as u8
            };
            digits.push(value);
        }
        Ok(Self::normalized(digits))
    }
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0
            .len()
            .cmp(&other.0.len())
            .then_with(|| self.0.cmp(&other.0))
    }
    fn step(&mut self, up: bool) {
        if up {
            for digit in self.0.iter_mut().rev() {
                if *digit < 9 {
                    *digit += 1;
                    return;
                }
                *digit = 0;
            }
            self.0.insert(0, 1);
        } else {
            for digit in self.0.iter_mut().rev() {
                if *digit > 0 {
                    *digit -= 1;
                    break;
                }
                *digit = 9;
            }
            *self = Self::normalized(std::mem::take(&mut self.0));
        }
    }
    fn count_to(&self, other: &Self) -> Self {
        let (high, low) = if self.cmp(other).is_lt() {
            (other, self)
        } else {
            (self, other)
        };
        let mut digits = high.0.clone();
        let mut lower = low.0.iter().rev();
        let mut borrow = 0i16;
        for digit in digits.iter_mut().rev() {
            let difference = i16::from(*digit) - i16::from(*lower.next().unwrap_or(&0)) - borrow;
            borrow = i16::from(difference < 0);
            *digit = (difference + 10 * borrow) as u8;
        }
        let mut count = Self::normalized(digits);
        count.step(true);
        count
    }
    fn within(&self, budget: usize) -> Option<usize> {
        self.0.iter().try_fold(0usize, |value, digit| {
            value
                .checked_mul(10)?
                .checked_add(usize::from(*digit))
                .filter(|n| *n <= budget)
        })
    }
    fn spelling(&self, width: usize) -> String {
        let value: String = self.0.iter().map(|d| char::from(b'0' + *d)).collect();
        format!("{value:0>width$}")
    }
}

pub(crate) fn prose_rows(text: &str) -> Result<Option<Vec<V>>> {
    let Some(heading) = heading_rx().find(text).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let mut rows = Vec::new();
    let mut header = false;
    let range = range_rx();
    let token = token_rx();
    let id = id_rx();
    let digit = digit_rx();
    for line in text[heading.end()..].lines() {
        if next_heading_rx()
            .is_match(line)
            .map_err(|e| e.to_string())?
        {
            break;
        }
        if !line.trim().starts_with('|') {
            if header && !rows.is_empty() {
                break;
            } else {
                continue;
            }
        }
        let cells: Vec<_> = line
            .trim()
            .trim_matches('|')
            .split('|')
            .map(str::trim)
            .collect();
        if !header {
            if cells[0].to_lowercase().starts_with("interim") {
                header = true
            }
            continue;
        }
        if cells.iter().all(|c| c.chars().all(|x| "-: ".contains(x))) {
            continue;
        }
        let judged: PyString = cells.get(1).copied().unwrap_or("").into();
        let mut obs = Vec::<PyString>::new();
        let mut notes = Vec::<PyString>::new();
        let mut spans = Vec::new();
        let mut remaining = 1000usize;
        for captures in range.captures_all(&judged)? {
            let group = |n| captures.get(n).map(|span| judged.slice(span));
            let repo = group(1).ok_or("prose range repository missing")?;
            let prefix = group(2).ok_or("prose range prefix missing")?;
            let a = group(3).ok_or("prose range start missing")?;
            let end_repo = group(4).unwrap_or_else(|| repo.clone());
            let b = group(5).ok_or("prose range end missing")?;
            let start = ProseNumber::read(&a, digit)?;
            let stop = ProseNumber::read(&b, digit)?;
            let count = start.count_to(&stop);
            let bounded = count.within(remaining);
            let padded =
                (a.len() > 1 && a.starts_scalar("0")) || (b.len() > 1 && b.starts_scalar("0"));
            let problem = if repo != end_repo {
                Some("endpoints name different repositories".to_owned())
            } else if padded && a.len() != b.len() {
                Some("endpoints use different numeric ID widths".to_owned())
            } else if bounded.is_none() {
                Some(format!(
                    "{} IDs exceed the remaining expansion budget of {remaining}",
                    count.spelling(0)
                ))
            } else {
                None
            };
            if let Some(problem) = problem {
                obs.push(PyString::format(
                    "{}/{}{}",
                    &[repo.clone(), prefix.clone(), a],
                ));
                obs.push(PyString::format("{}/{}{}", &[end_repo, prefix.clone(), b]));
                notes.push(PyString::format(
                    "{}: {}; range not expanded, endpoints retained",
                    &[group(0).ok_or("prose range span missing")?, problem.into()],
                ));
            } else {
                let count = bounded.ok_or("prose range budget invariant")?;
                let width = if padded { a.len() } else { 0 };
                let up = !start.cmp(&stop).is_gt();
                let mut number = start;
                for i in 0..count {
                    obs.push(PyString::format(
                        "{}/{}{}",
                        &[repo.clone(), prefix.clone(), number.spelling(width).into()],
                    ));
                    if i + 1 < count {
                        number.step(up);
                    }
                }
                // Budget is spent before observer de-duplication, once per matched range.
                remaining -= count;
            }
            spans.push(captures.get(0).ok_or("prose range span missing")?);
        }
        let mut rest = judged.clone();
        for span in spans.into_iter().rev() {
            let mut next = rest.slice(0..span.start);
            next.append(&" ".into());
            next.append(&rest.slice(span.end..rest.len()));
            rest = next;
        }
        for captures in token.captures_all(&rest)? {
            let candidate = rest.slice(captures.get(1).ok_or("prose token missing")?);
            if id
                .find(&candidate)?
                .is_some_and(|m| m.start == 0 && m.end == candidate.len())
            {
                obs.push(candidate);
            }
        }
        let mut fields = Object::default();
        fields.insert("interim".into(), value(&cells[0]));
        fields.insert("passes_when".into(), value(&cells.get(2)));
        fields.insert("source".into(), value(&"prose table"));
        let mut row = V::Object(fields);
        if !notes.is_empty() {
            row["range_limits"] = value(&notes);
        }
        if !obs.is_empty() {
            let mut seen = BTreeSet::new();
            obs.retain(|x| seen.insert(x.clone()));
            row["observers"] = value(&obs);
            if cells.get(1).is_some_and(|s| s.contains("bear on")) {
                row["select"] = value(&"bearing")
            }
        } else {
            let low = cells.get(1).copied().unwrap_or("").to_lowercase();
            row["judge"] = if low.starts_with("act") {
                value(&"act")
            } else if low.contains("suite") {
                value(&"suite")
            } else {
                V::Null
            };
            row["judged_by_text"] = value(&judged)
        }
        rows.push(row);
    }
    Ok(header.then_some(rows))
}
