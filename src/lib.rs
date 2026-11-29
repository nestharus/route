//! Read-only family routing in manifest order.
use fancy_regex::Regex;
pub mod pystring;
pub mod value;
use std::{
    collections::BTreeSet,
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
    sync::OnceLock,
};
use value::{PyString, Value as V};

pub type Result<T> = std::result::Result<T, String>;
pub const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
pub fn matches(t: &str, q: &str) -> bool {
    t == "*"
        || q == "*"
        || t == q
        || t.starts_with(&format!("{q}/"))
        || q.starts_with(&format!("{t}/"))
}
fn string(v: &V) -> PyString {
    match v {
        V::String(s) => s.clone(),
        V::Null => "None".into(),
        V::Bool(b) => if *b { "True" } else { "False" }.into(),
        _ => v.to_string().into(),
    }
}
fn truth(v: &V) -> bool {
    match v {
        V::Null => false,
        V::Bool(b) => *b,
        V::String(s) => !s.is_empty(),
        V::Array(a) => !a.is_empty(),
        V::Object(m) => !m.is_empty(),
        V::Number(n) => n.as_f64() != Some(0.0),
    }
}
fn arr(v: &V) -> Vec<V> {
    v.as_array().cloned().unwrap_or_default()
}
fn default(v: &V, k: &str, d: V) -> V {
    v.get(k).cloned().unwrap_or(d)
}
fn heading_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    RX.get_or_init(|| Regex::new(r"(?m)^#+\s*\d*\.?\s*Hand-offs.*?$").expect("constant pattern"))
}
fn next_heading_rx() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    RX.get_or_init(|| Regex::new(r"^#+\s").expect("constant pattern"))
}
fn line_suffix_rx() -> &'static python_codepoints::regex::Regex {
    static RX: OnceLock<python_codepoints::regex::Regex> = OnceLock::new();
    RX.get_or_init(|| python_codepoints::regex::Regex::new(r":\d+$").expect("constant pattern"))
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
fn clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            _ => out.push(part.as_os_str()),
        }
    }
    out
}
fn resolve(root: &Path, rel: &PyString) -> Result<PathBuf> {
    if rel.points().contains(&0) {
        return Err("family path contains embedded NUL".into());
    }
    let end = rel.find('#').unwrap_or(rel.len());
    let end = line_suffix_rx()
        .find(&rel.slice(0..end))?
        .map_or(end, |m| m.start);
    let sliced = rel.slice(0..end);
    let pts = sliced.points();
    if pts.is_empty() {
        return Ok(root.to_owned());
    }
    // Enforce platform-independent containment on both Windows and Unix/Linux:
    // reject leading `/` or `\`, and reject ASCII drive prefixes (`X:...`) even on POSIX
    // where `std::path::Path` treats `\` and `X:` as ordinary filename bytes.
    if pts[0] == u32::from(b'/') || pts[0] == u32::from(b'\\') {
        return Err("family path must be relative to manifest root".into());
    }
    if pts.len() >= 2
        && u8::try_from(pts[0]).is_ok_and(|b| b.is_ascii_alphabetic())
        && pts[1] == u32::from(b':')
    {
        return Err("family path must be relative to manifest root".into());
    }
    let normalized = sliced.slashes();
    let rel_os = normalized.to_os();
    let rel_path = Path::new(&rel_os);
    if rel_path.is_absolute() {
        return Err("family path must be relative to manifest root".into());
    }
    let mut segments = Vec::new();
    for part in rel_path.components() {
        match part {
            Component::CurDir => {}
            Component::Normal(seg) => segments.push(seg),
            Component::ParentDir => {
                if segments.pop().is_none() {
                    return Err("family path escapes manifest root".into());
                }
            }
            Component::Prefix(_) | Component::RootDir => {
                return Err("family path must be relative to manifest root".into());
            }
        }
    }
    let mut out = clean(root);
    for seg in segments {
        out.push(seg);
    }
    Ok(out)
}
fn slash(p: &Path) -> PyString {
    PyString::from_os(p.as_os_str()).slashes()
}
fn read_bounded(p: &Path) -> std::io::Result<Vec<u8>> {
    let file = fs::File::open(p)?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("file exceeds {MAX_FILE_BYTES} bytes"),
        ));
    }
    Ok(bytes)
}
fn load(p: &Path) -> Result<V> {
    let bytes = read_bounded(p).map_err(|e| e.to_string())?;
    value::from_slice(&bytes).map_err(|e| e.to_string())
}
fn brief(key: &PyString, f: &V) -> V {
    json!({"id":key,"name":default(f,"name",json!("")),"kind":default(f,"kind",json!("observer")),"layer":f["layer"],"status":default(f,"status",json!("active")),"artifact_types":default(f,"artifact_types",json!([])),"path":f["_path"],"calibration":f["calibration"]["status"]})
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

/// Read the existing prose API; the routing entry also preserves checked-regex errors.
pub fn prose(path: &Path) -> Option<Vec<V>> {
    read_prose(path, None).ok().flatten()
}
fn read_prose(path: &Path, root: Option<&Path>) -> Result<Option<Vec<V>>> {
    if let Some(root) = root
        && let Ok(canon_path) = fs::canonicalize(path)
    {
        let canon_root = fs::canonicalize(root).map_err(|e| e.to_string())?;
        if !canon_path.starts_with(&canon_root) {
            return Err("family path escapes manifest root via symlink".into());
        }
    }
    let bytes = match read_bounded(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => return Err(e.to_string()),
        Err(_) => return Ok(None),
    };
    match String::from_utf8(bytes) {
        Ok(text) => prose_rows(&text),
        Err(_) => Ok(None),
    }
}
fn prose_rows(text: &str) -> Result<Option<Vec<V>>> {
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
        let mut row = json!({"interim":cells[0],"passes_when":cells.get(2),"source":"prose table"});
        if !notes.is_empty() {
            row["range_limits"] = json!(notes);
        }
        if !obs.is_empty() {
            let mut seen = BTreeSet::new();
            obs.retain(|x| seen.insert(x.clone()));
            row["observers"] = json!(obs);
            if cells.get(1).is_some_and(|s| s.contains("bear on")) {
                row["select"] = json!("bearing")
            }
        } else {
            let low = cells.get(1).copied().unwrap_or("").to_lowercase();
            row["judge"] = if low.starts_with("act") {
                json!("act")
            } else if low.contains("suite") {
                json!("suite")
            } else {
                V::Null
            };
            row["judged_by_text"] = json!(judged)
        }
        rows.push(row);
    }
    Ok(header.then_some(rows))
}

pub fn route(typ: &str, layer: Option<&str>, index: &str, include_reference: bool) -> Result<V> {
    route_points(&typ.into(), layer, &index.into(), include_reference)
}
pub fn route_points(
    typ: &PyString,
    layer: Option<&str>,
    index: &PyString,
    include_reference: bool,
) -> Result<V> {
    route_points_from_index(typ, layer, index, include_reference, false)
}

fn route_points_from_index(
    typ: &PyString,
    layer: Option<&str>,
    index: &PyString,
    include_reference: bool,
    require_unique_families: bool,
) -> Result<V> {
    let index_os = index.to_os();
    let input = load(Path::new(&index_os))?;
    if input.as_object().is_none() {
        return Err("index must be object".into());
    }
    if !input["manifests"].is_array() {
        return Err("index manifests must be array".into());
    }
    let absolute = std::path::absolute(&index_os).map_err(|e| e.to_string())?;
    let base = absolute.parent().ok_or("index parent missing")?;
    let mut families: Vec<(PyString, PathBuf, V)> = Vec::new();
    let mut limits = Vec::<PyString>::new();
    for entry in arr(&input["manifests"]) {
        let path = entry["path"]
            .as_pystr()
            .ok_or("manifest entry path must be a string")?;
        let path = path.to_os();
        let mp = if Path::new(&path).is_absolute() {
            PathBuf::from(&path)
        } else {
            clean(&base.join(&path))
        };
        let manifest = match load(&mp) {
            Ok(v) => v,
            Err(e) => {
                limits.push(if !mp.exists() {
                    PyString::format(
                        "manifest not found: {} ({})",
                        &[
                            PyString::from_os(mp.as_os_str()),
                            string(&default(&entry, "repo", json!("?"))),
                        ],
                    )
                } else {
                    PyString::format(
                        "manifest unreadable: {} ({})",
                        &[PyString::from_os(mp.as_os_str()), e.into()],
                    )
                });
                continue;
            }
        };
        let Some(entries) = manifest["families"].as_array() else {
            limits.push(PyString::format(
                "manifest families must be an array: {}",
                &[PyString::from_os(mp.as_os_str())],
            ));
            continue;
        };
        let repo = string(&default(
            &manifest,
            "repo",
            default(&entry, "repo", json!("?")),
        ));
        let root = default(&manifest, "root", json!("."));
        let root = root
            .as_pystr()
            .ok_or("manifest root must be string")?
            .to_os();
        let root = Path::new(&root);
        let root = if root.is_absolute() {
            root.to_owned()
        } else {
            clean(&mp.parent().ok_or("manifest parent missing")?.join(root))
        };
        for mut f in entries.iter().cloned() {
            if f.as_object().is_none() {
                return Err("family must be object".into());
            }
            let Some(id) = f["id"].as_pystr().filter(|id| !id.is_empty()) else {
                limits.push(PyString::format(
                    "manifest family has no nonempty string ID: {}",
                    &[PyString::from_os(mp.as_os_str())],
                ));
                continue;
            };
            let key = PyString::format("{}/{}", &[repo.clone(), id.clone()]);
            f["_path"] = json!(slash(&resolve(
                &root,
                f["path"].as_pystr().unwrap_or(&PyString::default())
            )?));
            if let Some((_, old_root, old)) = families.iter_mut().find(|(k, _, _)| k == &key) {
                if require_unique_families {
                    return Err("manifest declares a duplicate family ID".into());
                }
                *old_root = root.clone();
                *old = f
            } else {
                families.push((key, root.clone(), f))
            }
        }
    }
    let usable = |f: &V| include_reference || f["status"] != "reference";
    let matching = |f: &V| {
        arr(&f["artifact_types"]).iter().any(|v| {
            v.as_pystr().is_some_and(|t| {
                t == "*"
                    || typ == "*"
                    || t == typ
                    || t.starts_with(&PyString::format("{}/", std::slice::from_ref(typ)))
                    || typ.starts_with(&PyString::format("{}/", std::slice::from_ref(t)))
            })
        })
    };
    let drawn = |kind: &str| {
        families
            .iter()
            .filter(|(_, _, f)| {
                default(f, "kind", json!("observer")) == kind
                    && usable(f)
                    && layer.is_none_or(|l| f["layer"] == l)
                    && matching(f)
            })
            .collect::<Vec<_>>()
    };
    let mut assemblers = Vec::new();
    let mut observers: Vec<(PyString, V, BTreeSet<PyString>)> = Vec::new();
    for (key, fam_root, f) in families
        .iter()
        .filter(|(_, _, f)| f["kind"] == "assembler" && usable(f) && matching(f))
    {
        let (rows, source) = if f["hand_offs"].is_null() {
            (
                read_prose(
                    Path::new(
                        &f["_path"]
                            .as_pystr()
                            .unwrap_or(&PyString::default())
                            .to_os(),
                    ),
                    Some(fam_root),
                )?
                .unwrap_or_else(|| {
                    limits.push(PyString::format(
                        "{}: no hand_offs field and no readable section 6 table in {}",
                        &[key.clone(), string(&f["_path"])],
                    ));
                    vec![]
                }),
                "prose table",
            )
        } else {
            let rows = f["hand_offs"]
                .as_array()
                .ok_or("hand_offs must be an array")?;
            (rows.clone(), "declared")
        };
        let mut out_rows = Vec::new();
        for r in rows {
            if source == "prose table" {
                for note in arr(&r["range_limits"]) {
                    limits.push(PyString::format(
                        "{}: hand-off '{}': {}",
                        &[key.clone(), string(&r["interim"]), string(&note)],
                    ));
                }
            }
            if !r.is_null() && r.as_object().is_none() {
                return Err("hand-off must be object".into());
            }
            let mut row = r.clone();
            row["select"] = if truth(&r["observers"]) {
                default(&r, "select", json!("all"))
            } else {
                r["select"].clone()
            };
            row["source"] = default(&r, "source", json!(source));
            row["observers"] = json!([]);
            if !truth(&r["observers"]) && !truth(&r["judge"]) && !truth(&r["judged_by_text"]) {
                limits.push(PyString::format(
                    "{}: hand-off '{}' names neither observers nor a judge",
                    &[key.clone(), string(&r["interim"])],
                ))
            }
            if !r["observers"].is_null() && !r["observers"].is_array() {
                return Err("hand-off observers must be an array".into());
            }
            for oid in arr(&r["observers"]) {
                row["observers"].as_array_mut().unwrap().push(oid.clone());
                let oid = oid.as_pystr().ok_or("observer id must be string")?;
                let Some((_, _, o)) = families.iter().find(|(k, _, _)| k == oid) else {
                    limits.push(PyString::format(
                        "{}: hand-off '{}' names {}, which is not in the index",
                        &[key.clone(), string(&r["interim"]), oid.clone()],
                    ));
                    continue;
                };
                if default(o, "kind", json!("observer")) != "observer" {
                    limits.push(PyString::format(
                        "{}: hand-off '{}' names {}, whose kind is not observer",
                        &[key.clone(), string(&r["interim"]), oid.clone()],
                    ));
                    continue;
                }
                if o["status"] == "reference" {
                    limits.push(PyString::format(
                        "{} is a reference family (a source copy kept for lineage), named by {}",
                        &[oid.clone(), key.clone()],
                    ))
                }
                let pos = if let Some(i) = observers.iter().position(|(k, _, _)| k == oid) {
                    i
                } else {
                    let mut b = brief(oid, o);
                    b["packet_builder"] = o["assembler"].clone();
                    b["named_by"] = json!([]);
                    observers.push((oid.to_owned(), b, BTreeSet::new()));
                    observers.len() - 1
                };
                observers[pos].1["named_by"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"assembler":key,"interim":r["interim"],"select":row["select"]}));
                observers[pos].2.insert(string(&row["source"]));
            }
            row.as_object_mut()
                .ok_or("hand-off must be object")?
                .retain(|_, v| !v.is_null());
            out_rows.push(row);
        }
        let mut b = brief(key, f);
        b["runs"] = f["assembler"].clone();
        b["hand_offs_source"] = json!(source);
        b["hand_offs"] = json!(out_rows);
        assemblers.push(b);
    }
    let obs: Vec<V> = if assemblers.is_empty() {
        drawn("observer")
            .iter()
            .map(|(k, _, f)| {
                let mut b = brief(k, f);
                b["packet_builder"] = f["assembler"].clone();
                b["named_by"] = json!([]);
                b["source"] = json!(["artifact type draw (no assembler for this type)"]);
                b
            })
            .collect()
    } else {
        observers
            .into_iter()
            .map(|(_, mut b, s)| {
                b["source"] = json!(s);
                b
            })
            .collect()
    };
    let producers: Vec<_> = drawn("producer")
        .iter()
        .map(|(k, _, f)| brief(k, f))
        .collect();
    let packets: Vec<_> = drawn("packet-builder")
        .iter()
        .map(|(k, _, f)| {
            let mut b = brief(k, f);
            b["runs"] = f["assembler"].clone();
            b
        })
        .collect();
    Ok(
        json!({"artifact_type":typ,"layer":layer,"index":index.clone().slashes(),"assemblers":assemblers,"observers":obs,"producers":producers,"packet_builders":packets,"limits":limits}),
    )
}
/// Read the selected route afresh and authorize only an active observer on a
/// route with unique family IDs and no manifest or hand-off limits.
pub fn dispatch_observer(
    typ: &PyString,
    layer: Option<&str>,
    index: &PyString,
    observer_id: &PyString,
) -> Result<V> {
    let route = route_points_from_index(typ, layer, index, false, true)?;
    let limits = route["limits"].as_array().expect("route emits limits");
    if !limits.is_empty() {
        let detail = limits
            .iter()
            .map(string)
            .map(|s| s.to_string())
            .collect::<Vec<_>>();
        return Err(format!("incomplete route: {}", detail.join("; ")));
    }
    let observer = route["observers"]
        .as_array()
        .expect("route emits observers")
        .iter()
        .find(|row| {
            row["id"].as_pystr() == Some(observer_id)
                && row["kind"] == "observer"
                && row["status"] == "active"
        })
        .ok_or("selected observer is not eligible")?;
    Ok(json!({
        "schema": "artifact-route/observer-dispatch/v1",
        "completion": "complete",
        "artifact_type": typ,
        "layer": layer,
        "index": route["index"],
        "observer": observer,
    }))
}

pub fn text(r: &V) -> PyString {
    let f = PyString::format;
    let mut out = vec![f(
        "artifact type {}{}:",
        &[
            string(&r["artifact_type"]),
            if truth(&r["layer"]) {
                f(", layer {}", &[string(&r["layer"])])
            } else {
                "".into()
            },
        ],
    )];
    for a in arr(&r["assemblers"]) {
        out.push(f(
            "  assembler {} ({}; hand-offs {})",
            &[
                string(&a["id"]),
                string(&a["status"]),
                string(&a["hand_offs_source"]),
            ],
        ));
        for h in arr(&a["hand_offs"]) {
            let join = |v: &V| PyString::join(&arr(v).iter().map(string).collect::<Vec<_>>(), ", ");
            let mut who = if truth(&h["observers"]) {
                join(&h["observers"])
            } else {
                f(
                    "judge: {}",
                    &[string(if truth(&h["judge"]) {
                        &h["judge"]
                    } else {
                        &h["judged_by_text"]
                    })],
                )
            };
            if truth(&h["tool"]) {
                who.append(&f(" ({})", &[string(&h["tool"])]))
            }
            if truth(&h["perspectives"]) {
                who.append(&f(" [perspectives {}]", &[join(&h["perspectives"])]))
            }
            out.push(f(
                "    {}: {}{}{}",
                &[
                    string(&h["interim"]),
                    who,
                    if h["select"] == "bearing" {
                        " [select bearing]".into()
                    } else {
                        "".into()
                    },
                    if h["source"] != "declared" {
                        f(" ({})", &[string(&h["source"])])
                    } else {
                        "".into()
                    },
                ],
            ));
        }
    }
    if arr(&r["assemblers"]).is_empty() {
        out.push("  no assembler for this type; observers drawn by artifact type".into())
    }
    out.push(
        format!(
            "  observers: {}; producers: {}; packet builders: {}",
            arr(&r["observers"]).len(),
            arr(&r["producers"]).len(),
            arr(&r["packet_builders"]).len()
        )
        .into(),
    );
    for limit in arr(&r["limits"]) {
        out.push(f("  limit: {}", &[string(&limit)]))
    }
    PyString::join(&out, "\n")
}
