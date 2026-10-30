//! Read-only family routing in manifest order.
use fancy_regex::Regex;
pub mod pystring;
pub mod value;
use std::{
    collections::BTreeSet,
    fs,
    path::{Component, Path, PathBuf},
};
use value::{PyString, Value as V};

pub type Result<T> = std::result::Result<T, String>;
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
fn rx(s: &str) -> Regex {
    Regex::new(s).expect("constant pattern")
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
    let end = rel.find('#').unwrap_or(rel.len());
    let suffix = python_codepoints::regex::Regex::new(r":\d+$")?;
    let end = suffix.find(&rel.slice(0..end))?.map_or(end, |m| m.start);
    let rel = rel.slice(0..end).to_os();
    Ok(if rel.is_empty() {
        root.to_owned()
    } else if Path::new(&rel).is_absolute() {
        PathBuf::from(&rel)
    } else {
        clean(&root.join(&rel))
    })
}
fn slash(p: &Path) -> PyString {
    PyString::from_os(p.as_os_str()).slashes()
}
fn load(p: &Path) -> Result<V> {
    value::from_slice(&fs::read(p).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}
fn brief(key: &PyString, f: &V) -> V {
    json!({"id":key,"name":default(f,"name",json!("")),"kind":default(f,"kind",json!("observer")),"layer":f["layer"],"status":default(f,"status",json!("active")),"artifact_types":default(f,"artifact_types",json!([])),"path":f["_path"],"calibration":f["calibration"]["status"]})
}

pub fn prose(path: &Path) -> Option<Vec<V>> {
    let text = fs::read_to_string(path).ok()?;
    let heading = rx(r"(?m)^#+\s*\d*\.?\s*Hand-offs.*?$").find(&text).ok()??;
    let mut rows = Vec::new();
    let mut header = false;
    let range = rx(r"`([\w.-]+)/([A-Za-z.]*?)(\d+)`\s*(?:to|through|-|–)\s*`(?:[\w.-]+/)?\2(\d+)`");
    let token = rx(r"`([^`]+)`");
    let id = rx(r"^[\w.-]+/[\w.-]+$");
    for line in text[heading.end()..].lines() {
        if rx(r"^#+\s").is_match(line).unwrap_or(false) {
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
        let judged = cells.get(1).copied().unwrap_or("");
        let mut obs = Vec::new();
        let mut rest = judged.to_string();
        for c in range.captures_iter(judged).flatten() {
            let a = c[3].parse::<u64>().ok()?;
            let b = c[4].parse::<u64>().ok()?;
            for n in a..=b {
                obs.push(format!("{}/{}{n}", &c[1], &c[2]))
            }
            rest = rest.replace(c.get(0)?.as_str(), " ");
        }
        for c in token.captures_iter(&rest).flatten() {
            if id.is_match(&c[1]).unwrap_or(false) {
                obs.push(c[1].to_string())
            }
        }
        let mut row = json!({"interim":cells[0],"passes_when":cells.get(2),"source":"prose table"});
        if !obs.is_empty() {
            let mut seen = BTreeSet::new();
            obs.retain(|x| seen.insert(x.clone()));
            row["observers"] = json!(obs);
            if judged.contains("bear on") {
                row["select"] = json!("bearing")
            }
        } else {
            let low = judged.to_lowercase();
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
    header.then_some(rows)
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
    let index_os = index.to_os();
    let input = load(Path::new(&index_os))?;
    let absolute = std::path::absolute(&index_os).map_err(|e| e.to_string())?;
    let base = absolute.parent().ok_or("index parent missing")?;
    let mut families: Vec<(PyString, V)> = Vec::new();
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
        for mut f in arr(&manifest["families"]) {
            let key = PyString::format("{}/{}", &[repo.clone(), string(&f["id"])]);
            f["_path"] = json!(slash(&resolve(
                &root,
                f["path"].as_pystr().unwrap_or(&PyString::default())
            )?));
            if let Some((_, old)) = families.iter_mut().find(|(k, _)| k == &key) {
                *old = f
            } else {
                families.push((key, f))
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
            .filter(|(_, f)| {
                default(f, "kind", json!("observer")) == kind
                    && usable(f)
                    && layer.is_none_or(|l| f["layer"] == l)
                    && matching(f)
            })
            .collect::<Vec<_>>()
    };
    let mut assemblers = Vec::new();
    let mut observers: Vec<(PyString, V, BTreeSet<PyString>)> = Vec::new();
    for (key, f) in families
        .iter()
        .filter(|(_, f)| f["kind"] == "assembler" && usable(f) && matching(f))
    {
        let (rows, source) = if f["hand_offs"].is_null() {
            (
                prose(Path::new(
                    &f["_path"]
                        .as_pystr()
                        .unwrap_or(&PyString::default())
                        .to_os(),
                ))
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
            (arr(&f["hand_offs"]), "declared")
        };
        let mut out_rows = Vec::new();
        for r in rows {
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
            for oid in arr(&r["observers"]) {
                row["observers"].as_array_mut().unwrap().push(oid.clone());
                let oid = oid.as_pystr().ok_or("observer id must be string")?;
                let Some((_, o)) = families.iter().find(|(k, _)| k == oid) else {
                    limits.push(PyString::format(
                        "{}: hand-off '{}' names {}, which is not in the index",
                        &[key.clone(), string(&r["interim"]), oid.clone()],
                    ));
                    continue;
                };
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
            .map(|(k, f)| {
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
    let producers: Vec<_> = drawn("producer").iter().map(|(k, f)| brief(k, f)).collect();
    let packets: Vec<_> = drawn("packet-builder")
        .iter()
        .map(|(k, f)| {
            let mut b = brief(k, f);
            b["runs"] = f["assembler"].clone();
            b
        })
        .collect();
    Ok(
        json!({"artifact_type":typ,"layer":layer,"index":index.clone().slashes(),"assemblers":assemblers,"observers":obs,"producers":producers,"packet_builders":packets,"limits":limits}),
    )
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
