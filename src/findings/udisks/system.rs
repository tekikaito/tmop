//! The run of `busctl` (#343). What its answer means is decided in [`super::answer`].

use super::{answer, Failure, LIMIT};
use crate::findings::program;
use std::process::Command;

pub fn ask(arguments: Vec<String>) -> Result<String, Failure> {
    answer(program::run(Command::new("busctl").args(arguments), 1, LIMIT, |l| !l.is_empty()))
}

#[cfg(test)]
mod tests {
    use crate::findings::{now_secs, Source, SourceState};

    /// The real UDisks2, where there is one: its answer is understood. Only counts are printed.
    #[test]
    fn the_real_drives_are_understood() {
        let r = crate::findings::udisks::DriveHealth.read(now_secs());
        eprintln!("drives: {} read, {} found, {:?}, {:?}", r.examined, r.observations.len(), r.state, r.stopped);
        assert_ne!(r.state, SourceState::NotReadable("the reply could not be decoded".into()));
    }
}
