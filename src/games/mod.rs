//! What was played, and how the PC did meanwhile (#338's history, read as evenings of play).
//!
//! Nothing asks the system "is this a game": no such question exists. TMOP goes by two things it can see without opening the
//! game's process, which anti-cheat drivers watch: whose window fills the screen in front, and how much that program uses the GPU.
//! [`watch`] decides that for each minute; the history keeps the program's name in the minute's row; [`sessions`] puts the
//! minutes together when the page is shown. So there is no second file: deleting the history deletes the reports, and they age
//! out with it.
//!
//! The rules (rules 305-307 of the numbered list in TESTING.md):
//!
//! * **Rule 305, a minute of play.** In at least half of the minute's samples one program had the screen to itself (or had been
//!   found playing before and is still running: a look at the other monitor is no break), and in those with a reading its GPU use
//!   was at least [`watch::MIN_GPU`] on average. Without a reading of its GPU use nothing is concluded. Programs that fill the
//!   screen with a film or a talk are left out by name ([`watch::NOT_GAMES`]).
//! * **Rule 306, an evening of play.** Minutes of the same program with at most [`sessions::GAP_SECS`] between them, and at least
//!   [`sessions::MIN_MINUTES`] of them. What lies between them (a loading screen, a menu) belongs to it.
//! * **Rule 307, the report says only what was read.** A figure no minute had is no reading, never 0; an average is over the
//!   minutes that had it, each as heavy as its samples. "Held back" is counted in minutes in which the system reported it, and
//!   not at all when it never told.

pub mod sessions;
pub mod watch;

pub use sessions::{Minute, Session};

use crate::history::GameRow;

/// What `game` is called: its name as the program file gives it, or the file name where it gives none.
pub fn name(game: &GameRow) -> &str {
    let exe = game.exe.as_str();
    match game.title.trim() {
        "" => exe.len().checked_sub(4).filter(|i| exe.is_char_boundary(*i) && exe[*i..].eq_ignore_ascii_case(".exe")).map_or(exe, |i| &exe[..i]),
        title => title,
    }
}

/// Whether two image names are the same program (Windows does not tell upper from lower case).
pub fn same_exe(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_without_a_name_has_that_of_its_file() {
        let called = |exe: &str, title: &str| name(&GameRow { exe: exe.into(), title: title.into() }).to_string();
        assert_eq!(called("GTA5.exe", "Grand Theft Auto V"), "Grand Theft Auto V");
        assert_eq!((called("Star.EXE", " "), called("game", ""), called("\u{fc}", ""), called(".exe", "")), ("Star".into(), "game".into(), "\u{fc}".into(), String::new()));
    }
}
