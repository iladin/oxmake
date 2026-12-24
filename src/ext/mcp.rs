//! `--mcp`: a Model Context Protocol server on stdio, so an AI tool can query and run the build.
//!
//! Speaks the stateless 2026-07-28 revision and, for older clients, the `initialize` handshake.
//! Every call runs this program again as a child, so a broken makefile can't take the server down.
use super::json::{parse, J};
use super::funcs::shquote;
use crate::state::Make;
use crate::util::*;
use std::io::{BufRead, Write};
use std::process::{Command, Stdio};

const MODERN: &str = "2026-07-28";
const LEGACY: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const META: &str = "io.modelcontextprotocol/";
const MAX_TEXT: usize = 24_000;

const INSTRUCTIONS: &str = "Tools for the makefile in this directory. Start with list_targets. Use explain before build to see what \
is stale. After a failed build, use rewind to inspect that build step by step: variables, commands, output and file contents at any moment.";

/// (name, title, description, input properties, required, changes things)
const TOOLS: &[(&str, &str, &str, &str, &str, bool)] = &[
    ("list_targets", "List targets", "Targets a person might build, with their descriptions when the makefile documents them.", "", "", false),
    ("explain", "Explain staleness", "What would be rebuilt and why, as JSON. Runs no recipes.", GOALS, "", false),
    ("dependency_tree", "Dependency tree", "Prerequisites of the goals as an indented tree.",
        r#""goals":{"type":"array","items":{"type":"string"},"description":"Targets; empty means the default goal"},"depth":{"type":"integer","minimum":1,"description":"Levels to show (default 3)"}"#, "", false),
    ("why", "Path to a target", "The chain of prerequisites that leads from the goals to one file or target.",
        r#""target":{"type":"string"},"goals":{"type":"array","items":{"type":"string"}}"#, r#""target""#, false),
    ("affected", "Affected targets", "Targets that depend on the given files, for deciding what an edit will rebuild.",
        r#""files":{"type":"array","items":{"type":"string"},"minItems":1}"#, r#""files""#, false),
    ("variables", "Variables", "Makefile variables with their values and where each was set.",
        r#""pattern":{"type":"string","description":"Shell-style pattern such as CFLAGS or *FLAGS"}"#, "", false),
    ("lint", "Lint", "Likely mistakes in the makefile: undefined variables, missing .PHONY, cycles, lost cd.", "", "", false),
    ("build", "Build", "Run the build and record it. Returns the output's tail, failures and timing. Recipes can run any command.",
        r#""goals":{"type":"array","items":{"type":"string"},"description":"Targets; empty means the default goal"},"jobs":{"type":"integer","minimum":1},"variables":{"type":"object","additionalProperties":{"type":"string"},"description":"Overrides such as {\"CFLAGS\":\"-O2\"}"},"keep_going":{"type":"boolean"},"dry_run":{"type":"boolean","description":"Print commands without running them"},"timeout_seconds":{"type":"integer","minimum":1,"maximum":86400,"description":"Default 600"}"#, "", true),
    ("rewind", "Time travel", "Inspect a recorded build. Commands: fail, next, back, goto N, list, print VAR, history NAME, output [TARGET], command [TARGET], cat FILE, diff FILE, vars, files, builds, compare N. Starts at the first failure.",
        r#""commands":{"type":"array","items":{"type":"string"},"minItems":1},"build":{"type":"integer","description":"Recording number; the latest by default"}"#, r#""commands""#, false),
];
const GOALS: &str = r#""goals":{"type":"array","items":{"type":"string"},"description":"Targets; empty means the default goal"}"#;

fn st(s: impl Into<String>) -> J {
    J::Str(s.into())
}
fn obj(v: Vec<(&str, J)>) -> J {
    J::Obj(v.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}
fn tool_list(readonly: bool) -> J {
    let v = TOOLS.iter().filter(|t| !(readonly && t.5)).map(|(name, title, desc, props, req, writes)| {
        let schema = format!(r#"{{"type":"object","properties":{{{props}}},"required":[{req}],"additionalProperties":false}}"#);
        obj(vec![
            ("name", st(*name)),
            ("title", st(*title)),
            ("description", st(*desc)),
            ("inputSchema", parse(&schema).expect("tool schema")),
            (
                "annotations",
                obj(vec![("readOnlyHint", J::Bool(!writes)), ("destructiveHint", J::Bool(*writes)), ("openWorldHint", J::Bool(*writes))]),
            ),
        ])
    });
    J::Arr(v.collect())
}

struct Out {
    code: i32,
    text: String,
}
fn child(args: &[String], stdin: Option<&str>, both: bool) -> Out {
    let exe = std::env::current_exe().unwrap_or_else(|_| "oxmake".into());
    let mut c = Command::new(exe);
    c.args(args).stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    c.env_remove("MAKEFLAGS").env_remove("MAKELEVEL").env("OXMAKE_REWIND_READONLY", "1").env("OXMAKE_HINTS", "1").env("NO_COLOR", "1");
    let r = c.spawn().and_then(|mut p| {
        if let (Some(t), Some(mut i)) = (stdin, p.stdin.take()) {
            let _ = i.write_all(t.as_bytes());
        }
        p.wait_with_output()
    });
    match r {
        Ok(o) => {
            let code = o.status.code().unwrap_or(2);
            let mut t = String::from_utf8_lossy(&o.stdout).into_owned();
            if both || code != 0 {
                t.push_str(&String::from_utf8_lossy(&o.stderr))
            }
            Out { code, text: t }
        }
        Err(e) => Out { code: 127, text: format!("cannot start oxmake: {e}") },
    }
}
/// Keep the start and, mostly, the end: errors come last.
fn trim_text(t: String) -> String {
    if t.len() <= MAX_TEXT {
        return t;
    }
    let cut = |mut i: usize| {
        while !t.is_char_boundary(i) {
            i += 1
        }
        i
    };
    let (a, b) = (cut(MAX_TEXT / 6), cut(t.len() - MAX_TEXT * 5 / 6));
    format!("{}\n... {} bytes left out ...\n{}", &t[..a], b - a, &t[b..])
}

type Args = Vec<String>;
/// Strings that will be used as goals or file names: nothing that could be read as an option or assignment.
fn names(a: &J, key: &str, assign_ok: bool) -> Result<Args, String> {
    let list = match a.get(key) {
        None | Some(J::Null) => return Ok(vec![]),
        Some(J::Arr(l)) => l,
        _ => return Err(format!("'{key}' must be a list of strings")),
    };
    list.iter()
        .map(|x| match x.str() {
            Some(t) if t.is_empty() || t.contains(['\n', '\0']) => Err(format!("'{key}' has an invalid entry")),
            Some(t) if !assign_ok && t.contains('=') => Err(format!("'{t}' is not a target; pass variables separately")),
            Some(t) => Ok(t.to_string()),
            None => Err(format!("'{key}' must be a list of strings")),
        })
        .collect()
}
fn int(a: &J, key: &str, max: u64) -> Result<Option<u64>, String> {
    match a.get(key) {
        None | Some(J::Null) => Ok(None),
        Some(J::Num(n)) => match n.parse::<u64>() {
            Ok(n) if n > 0 && n <= max => Ok(Some(n)),
            _ => Err(format!("'{key}' must be a whole number from 1 to {max}")),
        },
        _ => Err(format!("'{key}' must be a number")),
    }
}
fn flag(a: &J, key: &str) -> bool {
    a.get(key) == Some(&J::Bool(true))
}

fn call(name: &str, a: &J) -> Result<Out, String> {
    let known = TOOLS.iter().find(|t| t.0 == name).unwrap();
    let props = parse(&format!("{{{}}}", known.3)).unwrap();
    if let J::Obj(o) = a {
        if let Some((k, _)) = o.iter().find(|(k, _)| props.get(k).is_none()) {
            return Err(format!("{name} has no argument '{k}'"));
        }
    }
    let with = |mut v: Args, goals: Args| {
        v.push("--".into());
        v.extend(goals);
        v
    };
    let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Args>();
    Ok(match name {
        "list_targets" => child(&v(&["--list"]), None, false),
        "explain" => child(&with(v(&["--explain=json"]), names(a, "goals", false)?), None, false),
        "dependency_tree" => {
            let d = int(a, "depth", 1000)?.unwrap_or(3);
            child(&with(vec![format!("--tree={d}")], names(a, "goals", false)?), None, false)
        }
        "why" => {
            let t = a.get("target").and_then(J::str).filter(|t| !t.is_empty()).ok_or("'target' is required")?;
            child(&with(vec![format!("--why={t}")], names(a, "goals", false)?), None, false)
        }
        "affected" => {
            let f = names(a, "files", true)?;
            if f.is_empty() {
                return Err("'files' is required".into());
            }
            let mut o = child(&v(&["--affected=-"]), Some(&(f.join("\n") + "\n")), true);
            if o.text.trim().is_empty() {
                o.text = "nothing depends on those files\n".into()
            }
            o
        }
        "variables" => {
            let p = a.get("pattern").and_then(J::str).unwrap_or("*");
            child(&[format!("--vars={p}")], None, false)
        }
        "lint" => {
            // finding problems is this tool working, not failing
            let o = child(&v(&["--lint"]), None, true);
            Out { code: if o.code == 1 { 0 } else { o.code }, ..o }
        }
        "rewind" => {
            let c = names(a, "commands", true)?;
            if c.is_empty() {
                return Err("'commands' is required".into());
            }
            let n = int(a, "build", u32::MAX as u64)?;
            let arg = n.map_or("--rewind".to_string(), |n| format!("--rewind={n}"));
            child(&[arg], Some(&(c.join("\n") + "\n")), false)
        }
        "build" => {
            let mut x: Args = vec![];
            if flag(a, "dry_run") {
                x.push("-n".into())
            } else {
                x.extend(v(&["--record", "--summary"]))
            }
            if flag(a, "keep_going") {
                x.push("-k".into())
            }
            if let Some(j) = int(a, "jobs", 1024)? {
                x.push(format!("-j{j}"))
            }
            x.push(format!("--deadline={}s", int(a, "timeout_seconds", 86400)?.unwrap_or(600)));
            match a.get("variables") {
                None | Some(J::Null) => {}
                Some(J::Obj(o)) => {
                    for (k, v) in o {
                        let ok = !k.is_empty() && k.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-')) && !k.starts_with('-');
                        match (ok, v.str()) {
                            // := after doubling `$` passes the value through exactly as given
                            (true, Some(v)) if !v.contains('\0') => x.push(format!("{k}={}", v.replace('$', "$$"))),
                            _ => return Err(format!("invalid variable '{k}'")),
                        }
                    }
                }
                _ => return Err("'variables' must be an object of strings".into()),
            }
            let mut o = child(&with(x, names(a, "goals", false)?), None, true);
            let s = if o.code == 0 { "succeeded".to_string() } else { format!("failed with exit status {}", o.code) };
            o.text = format!("Build {s}.\n\n{}", o.text);
            if o.code != 0 {
                o.text.push_str("\nUse the rewind tool to look inside this build.\n")
            }
            o
        }
        _ => unreachable!(),
    })
}

struct Server {
    readonly: bool,
    legacy: bool,
}
type Reply = Result<J, (i64, String, Option<J>)>;
impl Server {
    fn result(&self, modern: bool, mut v: Vec<(&str, J)>, cache: bool) -> J {
        if modern {
            v.insert(0, ("resultType", st("complete")));
            if cache {
                v.push(("ttlMs", J::Num("3600000".into())));
                v.push(("cacheScope", st("private")))
            }
            v.push(("_meta", J::Obj(vec![(format!("{META}serverInfo"), info())])))
        }
        obj(v)
    }
    fn handle(&mut self, method: &str, p: &J) -> Reply {
        let asked = p.get("_meta").and_then(|m| m.get(&format!("{META}protocolVersion"))).and_then(J::str);
        let caps = || obj(vec![("tools", obj(vec![]))]);
        if let Some(v) = asked {
            if v != MODERN {
                let mut all = vec![st(MODERN)];
                all.extend(LEGACY.iter().map(|l| st(*l)));
                let d = obj(vec![("supported", J::Arr(all)), ("requested", st(v))]);
                return Err((-32022, "Unsupported protocol version".into(), Some(d)));
            }
        } else if method == "initialize" {
            self.legacy = true;
            let want = p.get("protocolVersion").and_then(J::str).unwrap_or("");
            let v = LEGACY.iter().find(|l| **l == want).unwrap_or(&LEGACY[0]);
            return Ok(obj(vec![("protocolVersion", st(*v)), ("capabilities", caps()), ("serverInfo", info()), ("instructions", st(INSTRUCTIONS))]));
        } else if !self.legacy && method != "ping" {
            return Err((-32602, format!("missing _meta[\"{META}protocolVersion\"]; or start with initialize"), None));
        }
        let modern = asked.is_some();
        match method {
            "server/discover" if modern => {
                let mut all = vec![st(MODERN)];
                all.extend(LEGACY.iter().map(|l| st(*l)));
                Ok(self.result(modern, vec![("supportedVersions", J::Arr(all)), ("capabilities", caps()), ("instructions", st(INSTRUCTIONS))], true))
            }
            "ping" => Ok(obj(vec![])),
            "tools/list" => Ok(self.result(modern, vec![("tools", tool_list(self.readonly))], true)),
            "tools/call" => {
                let n = p.get("name").and_then(J::str).unwrap_or("").to_string();
                if !TOOLS.iter().any(|t| t.0 == n && !(self.readonly && t.5)) {
                    return Err((-32602, format!("Unknown tool: {n}"), None));
                }
                let none = J::Obj(vec![]);
                let (text, bad) = match call(&n, p.get("arguments").unwrap_or(&none)) {
                    Ok(o) => (o.text, o.code != 0),
                    Err(e) => (e, true),
                };
                let text = trim_text(if text.trim().is_empty() { "(no output)".into() } else { text });
                let c = obj(vec![("type", st("text")), ("text", J::Str(text))]);
                Ok(self.result(modern, vec![("content", J::Arr(vec![c])), ("isError", J::Bool(bad))], false))
            }
            _ => Err((-32601, format!("Method not found: {method}"), None)),
        }
    }
    /// Answer one line of input; notifications get no answer.
    fn line(&mut self, l: &str) -> Option<String> {
        let fail = |id: J, (code, msg, data): (i64, String, Option<J>)| {
            let mut e = vec![("code", J::Num(code.to_string())), ("message", J::Str(msg))];
            if let Some(d) = data {
                e.push(("data", d))
            }
            Some(obj(vec![("jsonrpc", st("2.0")), ("id", id), ("error", obj(e))]).write())
        };
        let j = match parse(l) {
            Ok(j @ J::Obj(_)) => j,
            Ok(_) => return fail(J::Null, (-32600, "expected a request object".into(), None)),
            Err(e) => return fail(J::Null, (-32700, format!("not JSON: {e}"), None)),
        };
        let id = j.get("id").cloned();
        let Some(m) = j.get("method").and_then(J::str) else {
            return id.and_then(|i| fail(i, (-32600, "missing method".into(), None)));
        };
        let id = id?;
        let none = J::Obj(vec![]);
        match self.handle(m, j.get("params").unwrap_or(&none)) {
            Ok(r) => Some(obj(vec![("jsonrpc", st("2.0")), ("id", id), ("result", r)]).write()),
            Err(e) => fail(id, e),
        }
    }
}
fn info() -> J {
    obj(vec![("name", st("oxmake")), ("version", st(env!("CARGO_PKG_VERSION")))])
}

pub fn serve(m: &mut Make, mode: &str) -> ! {
    if !matches!(mode, "" | "readonly") {
        m.fatal(None, format!("--mcp: unknown mode '{mode}' (only readonly)"))
    }
    unsafe {
        for s in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGPIPE] {
            libc::signal(s, libc::SIG_DFL);
        }
    }
    if std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        let exe = std::env::current_exe().map(|p| os_bytes(p.as_os_str())).unwrap_or_default();
        let cwd = getcwd().unwrap_or_default();
        m.eout(&[&b"MCP server waiting for JSON-RPC on stdin. An MCP client starts it with:\n  "[..], &shquote(&exe), b" -C ", &shquote(&cwd), b" --mcp\n"].concat())
    }
    let mut s = Server { readonly: mode == "readonly", legacy: false };
    let stdin = std::io::stdin();
    for l in stdin.lock().lines() {
        let Ok(l) = l else { continue };
        if l.trim().is_empty() {
            continue;
        }
        if let Some(r) = s.line(&l) {
            println!("{r}");
            let _ = std::io::stdout().flush();
        }
    }
    std::process::exit(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn schemas_parse() {
        let t = tool_list(false);
        assert_eq!(t.arr().len(), TOOLS.len());
        assert_eq!(tool_list(true).arr().len(), TOOLS.len() - 1);
    }
    #[test]
    fn long_text_keeps_both_ends() {
        let t = trim_text(format!("START{}END", "é".repeat(30_000)));
        assert!(t.starts_with("START") && t.ends_with("END") && t.len() < MAX_TEXT + 100);
    }
}
