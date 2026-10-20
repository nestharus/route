use std::env;
fn run() -> Result<(), String> {
    let mut args = env::args().skip(1);
    let mut typ = None;
    let mut layer = None;
    let mut index = env::var("ROUTE_INDEX").ok();
    let mut reference = false;
    let mut json = false;
    while let Some(arg) = args.next() {
        let (flag, inline) = arg
            .split_once('=')
            .map(|(k, v)| (k, Some(v.to_owned())))
            .unwrap_or((&arg, None));
        match flag {
            "--help" | "-h" => {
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
            "--include-reference" => reference = true,
            "--json" => json = true,
            _ if !arg.starts_with('-') && typ.is_none() => typ = Some(arg),
            _ => return Err(format!("unrecognized argument: {arg}")),
        }
    }
    let typ = typ.ok_or("artifact type required")?;
    if layer
        .as_ref()
        .is_some_and(|l| !["artifact_quality", "alignment", "exploration"].contains(&l.as_str()))
    {
        return Err("invalid layer".into());
    }
    let index = index.ok_or("select --index or ROUTE_INDEX")?;
    let r = artifact_route::route(&typ, layer.as_deref(), &index, reference)?;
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
    let output = output.replace('\n', "\r\n");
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
