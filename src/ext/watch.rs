//! `--watch`
use crate::state::*;
use crate::util::*;
pub fn supervise(_m: &mut Make, _a: &[Bytes]) -> ! {
    std::process::exit(0)
}
