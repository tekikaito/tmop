//! Reading one message per line, with a limit on the line's length.
//!
//! stdio framing: "Messages are delimited by newlines, and MUST NOT contain embedded newlines."
//! (<https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/stdio>). A CR
//! directly before the newline is dropped, so a client that writes CRLF still works; a CR anywhere
//! else is left to the JSON parser (where it is white space between tokens, and an error inside a
//! string).

use std::io::{BufRead, ErrorKind};

/// What [`read_line`] found.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Line {
    /// A line is in the buffer: without its newline, possibly the last bytes before the end of
    /// input when they did not end with one.
    Message,
    /// The line was longer than the limit; its bytes were read and dropped up to its newline,
    /// except its first [`KEPT_OF_LONG`] bytes (at most the limit), left in the buffer so the
    /// request id can still be looked for.
    TooLong,
    /// The input ended (or failed) before another byte.
    End,
}

/// How much of an over-long line is kept for finding its id.
pub(crate) const KEPT_OF_LONG: usize = 64 * 1024;

/// Reads the next line of `reader` into `buf` (cleared first). Never holds more than `limit`
/// bytes of one line: a longer line is skipped to its end and reported as [`Line::TooLong`], with
/// its head in `buf`. A
/// read error other than an interruption counts as the end of input.
pub(crate) fn read_line(reader: &mut impl BufRead, buf: &mut Vec<u8>, limit: usize) -> Line {
    buf.clear();
    let mut started = false;
    let mut too_long = false;
    loop {
        let (used, newline) = {
            let avail = match reader.fill_buf() {
                Ok(avail) => avail,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => &[][..],
            };
            if avail.is_empty() {
                return match (started, too_long) {
                    (false, _) => Line::End,
                    (true, true) => Line::TooLong,
                    (true, false) => {
                        strip_cr(buf);
                        Line::Message
                    }
                };
            }
            started = true;
            let newline = avail.iter().position(|&b| b == b'\n');
            let chunk = &avail[..newline.unwrap_or(avail.len())];
            if !too_long {
                if buf.len() + chunk.len() > limit {
                    too_long = true;
                    let keep = limit.min(KEPT_OF_LONG);
                    let room = keep.saturating_sub(buf.len()).min(chunk.len());
                    buf.extend_from_slice(&chunk[..room]);
                    buf.truncate(keep);
                    buf.shrink_to(keep);
                } else {
                    buf.extend_from_slice(chunk);
                }
            }
            (newline.map_or(avail.len(), |i| i + 1), newline.is_some())
        };
        reader.consume(used);
        if newline {
            if too_long {
                return Line::TooLong;
            }
            strip_cr(buf);
            return Line::Message;
        }
    }
}

fn strip_cr(buf: &mut Vec<u8>) {
    if buf.last() == Some(&b'\r') {
        buf.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufReader, Cursor, Read};

    fn lines(input: &[u8], limit: usize) -> Vec<(Line, Vec<u8>)> {
        // A tiny buffer, so lines arrive in many pieces.
        let mut r = BufReader::with_capacity(3, Cursor::new(input.to_vec()));
        let mut buf = Vec::new();
        let mut out = Vec::new();
        loop {
            let l = read_line(&mut r, &mut buf, limit);
            if l == Line::End {
                return out;
            }
            out.push((l, buf.clone()));
        }
    }

    #[test]
    fn splits_on_newlines_and_drops_a_cr_before_one() {
        let got = lines(b"one\ntwo\r\n\r\nthree", 100);
        assert_eq!(
            got,
            vec![
                (Line::Message, b"one".to_vec()),
                (Line::Message, b"two".to_vec()),
                (Line::Message, b"".to_vec()),
                (Line::Message, b"three".to_vec()),
            ]
        );
    }

    #[test]
    fn a_lone_cr_is_not_a_line_break() {
        let got = lines(b"a\rb\n\r", 100);
        assert_eq!(got, vec![(Line::Message, b"a\rb".to_vec()), (Line::Message, b"".to_vec())]);
    }

    #[test]
    fn a_long_line_is_skipped_and_the_next_one_read() {
        let got = lines(b"12345\n123456\n1234567", 6);
        assert_eq!(
            got,
            vec![(Line::Message, b"12345".to_vec()), (Line::Message, b"123456".to_vec()), (Line::TooLong, b"123456".to_vec())]
        );
        let got = lines(b"1234567890\nok\n", 6);
        assert_eq!(got, vec![(Line::TooLong, b"123456".to_vec()), (Line::Message, b"ok".to_vec())]);
        // Of a line far over the limit only the head is kept.
        let mut long = vec![b'x'; KEPT_OF_LONG * 3];
        long.push(b'\n');
        let got = lines(&long, KEPT_OF_LONG * 2);
        assert_eq!(got.len(), 1);
        assert_eq!((&got[0].0, got[0].1.len()), (&Line::TooLong, KEPT_OF_LONG));
    }

    #[test]
    fn empty_input_is_the_end() {
        assert_eq!(lines(b"", 10), vec![]);
        assert_eq!(lines(b"\n", 10), vec![(Line::Message, vec![])]);
    }

    /// A reader that fails after its data.
    struct Failing(Cursor<Vec<u8>>);
    impl Read for Failing {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            match self.0.read(out)? {
                0 => Err(std::io::Error::other("gone")),
                n => Ok(n),
            }
        }
    }

    #[test]
    fn a_read_error_ends_the_input() {
        let mut r = BufReader::new(Failing(Cursor::new(b"x\ny".to_vec())));
        let mut buf = Vec::new();
        assert_eq!(read_line(&mut r, &mut buf, 10), Line::Message);
        assert_eq!(buf, b"x");
        assert_eq!(read_line(&mut r, &mut buf, 10), Line::Message);
        assert_eq!(buf, b"y");
        assert_eq!(read_line(&mut r, &mut buf, 10), Line::End);
    }
}
