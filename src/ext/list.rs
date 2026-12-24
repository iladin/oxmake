//! Target listings: `--print-targets` and the self-documenting `--list`.
use crate::state::*;
use crate::util::*;

fn special(m: &Make, n: &[u8]) -> bool {
    n.first() == Some(&b'.') && (n.get(1).is_some_and(|c| c.is_ascii_uppercase()) || is_suffix_rule(m, n))
}
/// Explicit targets a person might ask for, in definition order.
pub fn plain_targets(m: &Make) -> Vec<FileId> {
    (0..m.files.len())
        .filter(|&i| {
            let f = &m.files[i];
            let first = f.dc_head.map_or(true, |h| h == i);
            f.is_target && !f.builtin && first && f.renamed.is_none() && !special(m, &f.name)
        })
        .collect()
}
fn is_suffix_rule(m: &Make, n: &[u8]) -> bool {
    let Some(sf) = m.lookup_file(b".SUFFIXES") else { return false };
    let s: Vec<&[u8]> = m.files[sf].deps.iter().map(|d| &d.name[..]).collect();
    s.iter().any(|a| n == *a || n.strip_prefix(*a).is_some_and(|r| s.contains(&r)))
}

/// `--print-targets`: explicit, non-special targets, one per line.
pub fn print_targets(m: &mut Make) {
    let mut o = Vec::new();
    for f in plain_targets(m) {
        o.extend_from_slice(&m.files[f].name);
        o.push(b'\n')
    }
    m.sout(&o)
}

/// `--list`: targets with their `##` descriptions, grouped by `##@` headings.
pub fn list(m: &mut Make) {
    let all = plain_targets(m);
    let mut docs: Vec<FileId> = all.iter().copied().filter(|f| m.files[*f].doc.is_some()).collect();
    if docs.is_empty() {
        // nothing is documented: fall back to everything runnable
        docs = all.into_iter().filter(|f| m.files[*f].cmds.is_some() || m.files[*f].phony).collect()
    }
    let tty = unsafe { libc::isatty(1) } == 1 && std::env::var_os("NO_COLOR").is_none();
    let (on, off) = if tty { ("\x1b[36m", "\x1b[0m") } else { ("", "") };
    let w = docs.iter().map(|f| lossy(&m.files[*f].name).chars().count()).max().unwrap_or(0).min(40);
    let mut o = String::new();
    let mut groups: Vec<Option<Str>> = Vec::new();
    for f in &docs {
        if !groups.contains(&m.files[*f].group) {
            groups.push(m.files[*f].group.clone())
        }
    }
    for g in groups {
        if let Some(g) = &g {
            o.push_str(&format!("{}{}:\n", if o.is_empty() { "" } else { "\n" }, lossy(g)))
        }
        for f in docs.iter().filter(|f| m.files[**f].group == g) {
            let f = &m.files[*f];
            let n = lossy(&f.name).into_owned();
            let pad = " ".repeat(w.saturating_sub(n.chars().count()));
            let d = f.doc.as_ref().map(|d| lossy(d).into_owned()).unwrap_or_default();
            o.push_str(format!("  {on}{n}{off}{pad}  {d}").trim_end());
            o.push('\n')
        }
    }
    m.sout(o.as_bytes())
}
