use artifact_route::pystring::PyString;
use std::env;
fn run() -> Result<(), String> {
    let mut args = env::args_os().skip(1).map(|s| PyString::from_os(&s));
    let mut typ = None;
    let mut layer = None;
    let mut index = env::var_os("ROUTE_INDEX").map(|s| PyString::from_os(&s));
    let mut reference = false;
    let mut json = false;
    while let Some(arg) = args.next() {
        let (flag, inline) = arg
            .find('=')
            .map(|i| (arg.slice(0..i), Some(arg.slice(i + 1..arg.len()))))
            .unwrap_or((arg.clone(), None));
        match flag.as_str().unwrap_or("") {
            "--help" | "-h" => {
                if inline.is_some() {
                    return Err(format!("flag does not take a value: {}", arg.quote(true)));
                }
                println!(
                    "route TYPE [--index INDEX | ROUTE_INDEX] [--layer LAYER] [--include-reference] [--json]"
                );
                return Ok(());
            }
            "--index" => {
                index = Some(
                    inline
                        .or_else(|| args.next())
                        .ok_or("--index requires a value")?,
                )
            }
            "--layer" => {
                layer = Some(
                    inline
                        .or_else(|| args.next())
                        .ok_or("--layer requires a value")?,
                )
            }
            "--include-reference" => {
                if inline.is_some() {
                    return Err(format!("flag does not take a value: {}", arg.quote(true)));
                }
                reference = true;
            }
            "--json" => {
                if inline.is_some() {
                    return Err(format!("flag does not take a value: {}", arg.quote(true)));
                }
                json = true;
            }
            _ if !arg.starts_scalar("-") && typ.is_none() => typ = Some(arg),
            _ => return Err(format!("unrecognized argument: {}", arg.quote(true))),
        }
    }
    let typ = typ.ok_or("artifact type required")?;
    if layer.as_ref().is_some_and(|l| {
        ![
            Some("artifact_quality"),
            Some("alignment"),
            Some("exploration"),
        ]
        .contains(&l.as_str())
    }) {
        return Err("invalid layer".into());
    }
    let index = index.ok_or("select --index or ROUTE_INDEX")?;
    let r = artifact_route::route_points(
        &typ,
        layer.as_ref().and_then(PyString::as_str),
        &index,
        reference,
    )?;
    let output = if json {
        if r.has_lone() {
            return Err("UnicodeEncodeError: utf-8 cannot encode isolated surrogate".into());
        }
        r.pretty(false)
    } else {
        let text = artifact_route::text(&r);
        if text.has_lone() {
            return Err("UnicodeEncodeError: utf-8 cannot encode isolated surrogate".into());
        }
        text.to_string()
    };
    let output = format!("{output}\n");
    #[cfg(windows)]
    let output = output.replace("\r\n", "\n").replace('\n', "\r\n");
    use std::io::Write;
    std::io::stdout()
        .lock()
        .write_all(output.as_bytes())
        .map_err(|e| e.to_string())?;
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        eprintln!("route: {e}");
        std::process::exit(if e.starts_with("UnicodeEncodeError:") {
            1
        } else {
            2
        })
    }
}
