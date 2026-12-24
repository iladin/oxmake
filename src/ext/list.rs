//! Target listings.
use crate::state::*;

/// `--print-targets`: explicit, non-special targets, one per line.
pub fn print_targets(m: &mut Make) {
    let mut o = Vec::new();
    for f in &m.files {
        let special = f.name.first() == Some(&b'.')
            && (f.name.get(1).is_some_and(|c| c.is_ascii_uppercase()) || m.rules.iter().any(|_| false));
        if f.is_target && !f.builtin && !special && f.renamed.is_none() && !(f.name.starts_with(b".") && is_suffix_rule(m, &f.name)) {
            o.extend_from_slice(&f.name);
            o.push(b'\n')
        }
    }
    m.sout(&o)
}
fn is_suffix_rule(m: &Make, n: &[u8]) -> bool {
    let Some(sf) = m.lookup_file(b".SUFFIXES") else { return false };
    let s: Vec<&[u8]> = m.files[sf].deps.iter().map(|d| &d.name[..]).collect();
    s.iter().any(|a| n == *a || n.strip_prefix(*a).is_some_and(|r| s.contains(&r)))
}
