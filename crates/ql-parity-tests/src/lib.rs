//! ql-parity-tests: QuantLib C++ v1.38 Parity Oracle & Scorecard harness.
//!
//! Runs all 7 numerical parity suites against QuantLib C++ when `--features build-ql`
//! is active, and against closed-form/cross-engine invariants in Rust-only mode.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuiteScore {
    pub suite: String,
    pub mode: String,
    pub cases: usize,
    pub max_abs_err: f64,
    pub max_rel_err: f64,
    pub tolerance: f64,
    pub passed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParityScorecard {
    pub quantlib_cpp_linked: bool,
    pub suites: Vec<SuiteScore>,
}

impl ParityScorecard {
    pub fn to_markdown(&self) -> String {
        let mut md = String::new();
        md.push_str("# QuantLib C++ Parity Scorecard\n\n");
        md.push_str(&format!(
            "- **Mode:** {}\n\n",
            if self.quantlib_cpp_linked {
                "QuantLib C++ v1.38 (`build-ql`)"
            } else {
                "Rust-only invariants (enable `--features build-ql` with `QUANTLIB_PREFIX` for C++ parity)"
            }
        ));
        md.push_str("| Suite | Mode | Cases | Max Abs Err | Max Rel Err | Tolerance | Status |\n");
        md.push_str("|---|---|---:|---:|---:|---:|---|\n");
        for s in &self.suites {
            md.push_str(&format!(
                "| {} | {} | {} | {:.3e} | {:.3e} | {:.1e} | {} |\n",
                s.suite,
                s.mode,
                s.cases,
                s.max_abs_err,
                s.max_rel_err,
                s.tolerance,
                if s.passed { "PASS" } else { "FAIL" }
            ));
        }
        md
    }

    pub fn write_artifacts(&self) -> std::io::Result<(PathBuf, PathBuf)> {
        let dir = std::env::var("QL_PARITY_REPORT_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("target/ql-parity"));
        std::fs::create_dir_all(&dir)?;
        let json_path = dir.join("scorecard.json");
        let md_path = dir.join("scorecard.md");
        std::fs::write(&json_path, serde_json::to_string_pretty(self).unwrap())?;
        std::fs::write(&md_path, self.to_markdown())?;
        Ok((json_path, md_path))
    }
}
