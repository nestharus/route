use artifact_route::pystring::PyString;
use std::env;
use std::io::Write;

struct RouteArgs {
    typ: PyString,
    layer: Option<PyString>,
    index: PyString,
    reference: bool,
    json: bool,
    dispatch: Option<PyString>,
}

fn parse_args(
    mut args: impl Iterator<Item = PyString>,
    mut index: Option<PyString>,
) -> Result<Option<RouteArgs>, String> {
    let mut typ = None;
    let mut layer = None;
    let mut reference = false;
    let mut json = false;
    let mut dispatch = None;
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
                return Ok(None);
            }
            "--index" => {
                index = Some(
                    inline
                        .or_else(|| args.next())
                        .ok_or("--index requires a value")?,
                )
            }
            "--dispatch-observer" => {
                if dispatch.is_some() {
                    return Err("select exactly one dispatch observer".into());
                }
                dispatch = Some(
                    inline
                        .or_else(|| args.next())
                        .filter(|id| !id.is_empty())
                        .ok_or("--dispatch-observer requires an ID")?,
                );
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
    Ok(Some(RouteArgs {
        typ,
        layer,
        index,
        reference,
        json,
        dispatch,
    }))
}

fn run() -> Result<(), String> {
    let args = env::args_os().skip(1).map(|arg| PyString::from_os(&arg));
    let default_index = env::var_os("ROUTE_INDEX").map(|path| PyString::from_os(&path));
    let Some(RouteArgs {
        typ,
        layer,
        index,
        reference,
        json,
        dispatch,
    }) = parse_args(args, default_index)?
    else {
        println!(
            "route TYPE [--index INDEX | ROUTE_INDEX] [--layer LAYER] [--include-reference] [--json | --dispatch-observer ID]"
        );
        return Ok(());
    };
    let layer = layer.as_ref().and_then(PyString::as_str);
    let r = if let Some(observer_id) = dispatch.as_ref() {
        artifact_route::dispatch_observer(&typ, layer, &index, observer_id)?
    } else {
        artifact_route::route_points(&typ, layer, &index, reference)?
    };
    let output = if json || dispatch.is_some() {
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
