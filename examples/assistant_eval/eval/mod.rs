//! The measurement of a local model for the assistant (#342, #344): made-up cases go through the same
//! request, adapter, transport and check of the answer that TMOP uses, and the answers are counted.
//!
//! This is no part of the library or of TMOP: the example `assistant_eval` and the test target
//! `tests/assistant_eval.rs` both include this folder. Rules 178 to 183 (TESTING.md).
//!
//! - [`target`]: which address is asked, only one on this PC.
//! - [`case`]: a case file, and the input TMOP would have made from it.
//! - [`run`]: asks the model about each case.
//! - [`score`]: the counting. Pure.
//! - [`report`]: the Markdown report and the JSON file. Pure.

pub mod case;
pub mod report;
pub mod run;
pub mod score;
pub mod target;
