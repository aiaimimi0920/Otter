//! Public CLI argument parser for `otter-native` (`capture`, `pin`, `ocr`, `history`).
use super::{
    CaptureMode, CaptureReq, CliRequest, HistoryReq, OcrReq, PinReq, DEFAULT_HISTORY_LIMIT,
};

/// Parse public CLI arguments. Returns `None` if `args[0]` is not one of the 4 public subcommands.
pub fn parse_cli_args(args: &[String]) -> Option<Result<CliRequest, String>> {
    let sub = args.first()?.as_str();
    let rest = &args[1..];
    if matches!(sub, "capture" | "pin" | "ocr" | "history") {
        let mut seen = std::collections::HashSet::new();
        let mut tokens = rest.iter();
        while let Some(token) = tokens.next() {
            let key = token.split_once('=').map_or(token.as_str(), |(k, _)| k);
            if key.starts_with("--") && !seen.insert(key) {
                return Some(Err("Duplicate CLI option".into()));
            }
            if matches!(
                token.as_str(),
                "--group" | "--search" | "--x" | "--y" | "--limit" | "--mode" | "--out"
            ) {
                tokens.next();
            }
        }
    }
    let parsed = match sub {
        "capture" => parse_capture(rest),
        "pin" => parse_pin(rest),
        "ocr" => parse_ocr(rest),
        "history" => parse_history(rest),
        _ => return None,
    };
    Some(parsed.and_then(|req| req.validate().map(|()| req).map_err(str::to_owned)))
}

fn next_val<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str, String> {
    *i += 1;
    args.get(*i)
        .map(String::as_str)
        .filter(|v| match flag {
            "--search" => !matches!(*v, "--json" | "--limit" | "--search"),
            "--group" => !matches!(*v, "--json" | "--group" | "--x" | "--y"),
            _ => !v.starts_with("--"),
        })
        .ok_or_else(|| format!("Missing value for {flag}"))
}

fn parse_capture(args: &[String]) -> Result<CliRequest, String> {
    let mut mode: Option<CaptureMode> = None;
    let (mut copy, mut quick_access, mut ocr, mut redact, mut json) =
        (false, false, false, false, false);
    let mut out = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--mode" => {
                let v = next_val(args, &mut i, "--mode")?;
                mode = Some(match v {
                    "region" => CaptureMode::Region,
                    "window" => CaptureMode::Window,
                    "screen" => CaptureMode::Screen,
                    "last" => CaptureMode::Last,
                    _ => return Err(format!("Invalid capture mode: {v}")),
                });
            }
            "--copy" => copy = true,
            "--quick-access" => quick_access = true,
            "--ocr" => ocr = true,
            "--redact" => redact = true,
            "--json" => json = true,
            "--out" => out = Some(next_val(args, &mut i, "--out")?.to_owned()),
            other => return Err(format!("Unknown capture argument: {other}")),
        }
        i += 1;
    }
    Ok(CliRequest::Capture(CaptureReq {
        mode: mode.ok_or("Missing required --mode region|window|screen|last")?,
        copy,
        quick_access,
        ocr,
        redact,
        out,
        json,
    }))
}

fn parse_pin(args: &[String]) -> Result<CliRequest, String> {
    let mut image_path = None;
    let mut group = None;
    let mut x = None;
    let mut y = None;
    let mut json = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--group" => group = Some(next_val(args, &mut i, "--group")?.to_owned()),
            arg if arg.starts_with("--group=") => group = Some(arg[8..].to_owned()),
            "--x" => {
                x = Some(
                    next_val(args, &mut i, "--x")?
                        .parse::<i32>()
                        .map_err(|_| "Invalid --x integer")?,
                );
            }
            "--y" => {
                y = Some(
                    next_val(args, &mut i, "--y")?
                        .parse::<i32>()
                        .map_err(|_| "Invalid --y integer")?,
                );
            }
            "--json" => json = true,
            arg if !arg.starts_with('-') && image_path.is_none() => {
                image_path = Some(arg.to_owned())
            }
            other => return Err(format!("Unknown pin argument: {other}")),
        }
        i += 1;
    }
    Ok(CliRequest::Pin(PinReq {
        image_path: image_path.ok_or("Missing required <image_path>")?,
        group,
        x,
        y,
        json,
    }))
}

fn parse_ocr(args: &[String]) -> Result<CliRequest, String> {
    let mut image_path = None;
    let mut json = false;
    for arg in args {
        if arg == "--json" {
            json = true;
        } else if !arg.starts_with('-') && image_path.is_none() {
            image_path = Some(arg.clone());
        } else {
            return Err(format!("Unknown ocr argument: {arg}"));
        }
    }
    Ok(CliRequest::Ocr(OcrReq {
        image_path: image_path.ok_or("Missing required <image_path>")?,
        json,
    }))
}

fn parse_history(args: &[String]) -> Result<CliRequest, String> {
    let mut search = None;
    let mut limit = DEFAULT_HISTORY_LIMIT;
    let mut json = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--search" => search = Some(next_val(args, &mut i, "--search")?.to_owned()),
            arg if arg.starts_with("--search=") => search = Some(arg[9..].to_owned()),
            "--limit" => {
                limit = next_val(args, &mut i, "--limit")?
                    .parse::<usize>()
                    .map_err(|_| "Invalid --limit integer")?;
            }
            "--json" => json = true,
            other => return Err(format!("Unknown history argument: {other}")),
        }
        i += 1;
    }
    Ok(CliRequest::History(HistoryReq {
        search: search.ok_or("Missing required --search <query>")?,
        limit,
        json,
    }))
}
