//! The address of the model: which ones are taken, where they lead, whether a key may go there and what
//! the notice says (#342). Pure: nothing is looked up and nothing is sent. Rules 162 to 165.
//!
//! The danger is an address that TMOP reads in one way and the program that sends reads in another
//! (WinHTTP on Windows, `curl` elsewhere): TMOP would say "this PC" while the data goes to another one. So
//! only plain forms are taken, each has one written form, and [`Address::as_str`], the text that was
//! judged, is the text to be sent to.

use crate::mcp::pctext::make_visible;
use std::fmt;
use std::net::{Ipv4Addr, Ipv6Addr};

/// The longest address that is taken, in bytes.
pub const MAX_ADDRESS: usize = 512;
/// The longest host name and the longest part of one between two dots (RFC 1035).
const MAX_NAME: usize = 253;
const MAX_LABEL: usize = 63;

/// Why an address is not taken. Nothing of what was typed is in it: that could be a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadAddress {
    Empty,
    TooLong,
    /// A space, a control character, a backslash or a character outside ASCII.
    Characters,
    /// A line break or other white space at the beginning or the end, as from a paste. Plain spaces there
    /// do not count.
    WhiteSpaceAround,
    /// Nothing like `http://` at the beginning, as in `localhost:11434`.
    NoScheme,
    /// Another beginning than `http://` or `https://`.
    Scheme,
    /// A user name or password before the host.
    UserInfo,
    /// A query, as in `?api-version=1`.
    Query,
    /// A fragment, as in `#top`.
    Fragment,
    /// No host, or one that is no plain name.
    Host,
    /// Numbers that some programs read as an IPv4 address and that are not four plain decimal ones.
    Ipv4,
    /// Brackets without a plain IPv6 address in them.
    Ipv6,
    /// An IPv4 address written as IPv6.
    Ipv4InIpv6,
    /// `0.0.0.0` or `[::]`: a server listens there, but it is no address to connect to.
    Unspecified,
    /// An address that does not belong to one computer, such as a multicast one.
    NotOneComputer,
    Port,
    Path,
}

impl fmt::Display for BadAddress {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            BadAddress::Empty => "There is no address",
            BadAddress::TooLong => "The address is too long",
            BadAddress::Characters => "The address has a character in it that is not allowed, such as a space, a backslash or a letter outside A to Z",
            BadAddress::WhiteSpaceAround => "The address has a line break or other white space at its beginning or end",
            BadAddress::NoScheme => "The address must begin with http:// or https://",
            BadAddress::Scheme => "The address must begin with exactly http:// or https://, not with something else",
            BadAddress::UserInfo => "The address must not have a user name or a password in it",
            BadAddress::Query => "The address must not have a query (? and what follows) in it",
            BadAddress::Fragment => "The address must not have a fragment (# and what follows) in it",
            BadAddress::Host => "The name of the computer in the address is missing or not a plain name",
            BadAddress::Ipv4 => "An IPv4 address must be four numbers from 0 to 255 without leading zeros",
            BadAddress::Ipv6 => "An IPv6 address must be complete, in [ ] and without a zone",
            BadAddress::Ipv4InIpv6 => "Write the IPv4 address itself, not its IPv6 form",
            BadAddress::Unspecified => "0.0.0.0 and [::] are for a server to listen on, not to connect to",
            BadAddress::NotOneComputer => "The address does not belong to one computer",
            BadAddress::Port => "The port must be a number from 1 to 65535",
            BadAddress::Path => "The path in the address has a part or a character that is not allowed",
        })
    }
}

impl std::error::Error for BadAddress {}

/// Where an address leads (rule 163), as far as its text says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// `127.0.0.0/8`, `::1` or the name `localhost`.
    ThisPc,
    /// A private or link-local address.
    YourNetwork,
    /// Everything else. A name that leads to a computer in the own network is here too: TMOP asks no
    /// name server.
    Internet,
}

/// Whether a key may be sent to an address (rule 164).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyRule {
    Allowed,
    /// Allowed, but others in the network can read it on the way: say so.
    Warn,
    Refused,
}

/// What the permanent notice says while data leaves this PC (rule 165).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// The host in its one written form, safe to show. The end of a name says whose it is, so a short
    /// place must not cut the end off.
    pub host: String,
    /// Never [`Place::ThisPc`].
    pub place: Place,
}

/// An address that was checked (rule 162). Made only by [`Address::parse`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    url: String,
    host: String,
    port: u16,
    https: bool,
    place: Place,
}

impl Address {
    /// Reads what a person typed. Spaces around it do not count.
    pub fn parse(text: &str) -> Result<Address, BadAddress> {
        let text = text.trim_matches(' ');
        if text.is_empty() {
            return Err(BadAddress::Empty);
        }
        if text.trim() != text {
            return Err(BadAddress::WhiteSpaceAround);
        }
        if text.len() > MAX_ADDRESS {
            return Err(BadAddress::TooLong);
        }
        if !text.bytes().all(|b| b.is_ascii_graphic() && b != b'\\') {
            return Err(BadAddress::Characters);
        }
        let Some((scheme, rest)) = text.split_once("://") else {
            // `http:/x` has the beginning, only wrong; putting one in front would not help.
            let begun = ["http", "https"].iter().any(|s| text.split(':').next().is_some_and(|t| t.eq_ignore_ascii_case(s)));
            return Err(if begun { BadAddress::Scheme } else { BadAddress::NoScheme });
        };
        let https = match scheme.to_ascii_lowercase().as_str() {
            "http" => false,
            "https" => true,
            _ => return Err(BadAddress::Scheme),
        };
        // Whichever comes first: a `?` after a `#` is a part of the fragment.
        match rest.chars().find(|c| matches!(c, '?' | '#')) {
            Some('?') => return Err(BadAddress::Query),
            Some(_) => return Err(BadAddress::Fragment),
            None => {}
        }
        let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        if authority.contains('@') {
            return Err(BadAddress::UserInfo);
        }
        let (host, place, port) = if let Some(inside) = authority.strip_prefix('[') {
            let (ip, port) = inside.split_once(']').ok_or(BadAddress::Ipv6)?;
            let (host, place) = ipv6(ip)?;
            (host, place, port)
        } else {
            let (name, port) = authority.split_at(authority.find(':').unwrap_or(authority.len()));
            let (host, place) = name_or_ipv4(name)?;
            (host, place, port)
        };
        let (scheme, usual) = if https { ("https", 443) } else { ("http", 80) };
        let port = port_number(port)?.unwrap_or(usual);
        let shown = if port == usual { String::new() } else { format!(":{port}") };
        let path = plain_path(path)?;
        Ok(Address { url: format!("{scheme}://{host}{shown}{path}"), host, port, https, place })
    }

    /// The one written form: scheme and host in small letters, no default port, no slash at the end. This,
    /// not what was typed, is what a request goes to ([`super::provider::Endpoint`]).
    pub fn as_str(&self) -> &str {
        &self.url
    }

    /// The host in its written form: a name in small letters, an IPv4 address, or an IPv6 address in brackets.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The port, also when it is the default one of the scheme (80 or 443).
    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn is_https(&self) -> bool {
        self.https
    }

    pub fn place(&self) -> Place {
        self.place
    }

    /// Whether a key may be sent there (rule 164).
    pub fn key_rule(&self) -> KeyRule {
        match (self.https, self.place) {
            (true, _) | (false, Place::ThisPc) => KeyRule::Allowed,
            (false, Place::YourNetwork) => KeyRule::Warn,
            (false, Place::Internet) => KeyRule::Refused,
        }
    }

    /// What has to be shown all the time while this address is used (rule 165). `None`: the address is
    /// on this PC. TMOP sends nothing beyond it then; what the program there does is not known.
    pub fn notice(&self) -> Option<Notice> {
        // The host has nothing hidden in it. It is cleaned anyway, like any other text that is shown.
        (self.place != Place::ThisPc).then(|| Notice { host: make_visible(&self.host), place: self.place })
    }
}

/// `text` is what is after the host: nothing, or a colon and the port.
fn port_number(text: &str) -> Result<Option<u16>, BadAddress> {
    if text.is_empty() {
        return Ok(None);
    }
    // Digits only, since `parse` takes a plus sign too. Port 0 means the default port to WinHTTP.
    let digits = text.strip_prefix(':').filter(|d| d.bytes().all(|b| b.is_ascii_digit()) && !d.starts_with('0'));
    digits.and_then(|d| d.parse().ok()).map(Some).ok_or(BadAddress::Port)
}

/// A path of letters, digits and `-._~:`. The parts `.` and `..`, an empty part and a percent sign are
/// refused, since the programs that send change some of them on the way.
fn plain_path(path: &str) -> Result<&str, BadAddress> {
    let path = path.strip_suffix('/').unwrap_or(path);
    let plain = |part: &str| !matches!(part, "" | "." | "..") && part.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b':'));
    if path.split('/').skip(1).all(plain) {
        Ok(path)
    } else {
        Err(BadAddress::Path)
    }
}

fn name_or_ipv4(host: &str) -> Result<(String, Place), BadAddress> {
    let host = host.to_ascii_lowercase();
    let last = host.rsplit('.').next().unwrap_or_default();
    // Programs read a name that ends in a number as an IPv4 address, in forms such as `127.1`,
    // `2130706433`, `0177.0.0.1` and `0x7f.1`.
    let number = match last.strip_prefix("0x") {
        Some(hex) => hex.bytes().all(|b| b.is_ascii_hexdigit()),
        None => !last.is_empty() && last.bytes().all(|b| b.is_ascii_digit()),
    };
    if number {
        // Takes four decimal numbers without leading zeros and nothing else.
        let ip: Ipv4Addr = host.parse().map_err(|_| BadAddress::Ipv4)?;
        return Ok((ip.to_string(), ipv4_place(ip)?));
    }
    let label = |l: &str| (1..=MAX_LABEL).contains(&l.len()) && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    // A dot at the end leaves an empty label, so `localhost.` is refused here.
    if host.len() > MAX_NAME || !host.split('.').all(label) {
        return Err(BadAddress::Host);
    }
    if host == "localhost" {
        return Ok((host, Place::ThisPc));
    }
    // Some systems take `a.localhost` for this PC, others ask a name server.
    if last == "localhost" {
        return Err(BadAddress::Host);
    }
    Ok((host, Place::Internet))
}

fn ipv4_place(ip: Ipv4Addr) -> Result<Place, BadAddress> {
    match ip.octets() {
        // Linux takes it for this PC, other systems do not.
        [0, 0, 0, 0] => Err(BadAddress::Unspecified),
        // "This network"; multicast, reserved and broadcast.
        [0, ..] | [224..=255, ..] => Err(BadAddress::NotOneComputer),
        [127, ..] => Ok(Place::ThisPc),
        [10, ..] | [172, 16..=31, ..] | [192, 168, ..] | [169, 254, ..] => Ok(Place::YourNetwork),
        // 100.64.0.0/10 too: an internet provider shares it between its customers, so it can be a
        // stranger's computer. A private overlay network that uses it cannot be told from that. The
        // Connections page says "LAN" for it (`crate::pro::connections::classify`): that is only a label, and
        // here it decides whether a key may go over plain http.
        _ => Ok(Place::Internet),
    }
}

fn ipv6(text: &str) -> Result<(String, Place), BadAddress> {
    // The parser takes no zone, but it takes an IPv4 address at the end.
    let ip: Ipv6Addr = text.parse().map_err(|_| BadAddress::Ipv6)?;
    let place = match ip.segments() {
        [0, 0, 0, 0, 0, 0, 0, 1] => Place::ThisPc,
        [0, 0, 0, 0, 0, 0, 0, 0] => return Err(BadAddress::Unspecified),
        [0xff00..=0xffff, ..] => return Err(BadAddress::NotOneComputer),
        // `::ffff:127.0.0.1` and the old `::127.0.0.1`: whether they lead to that IPv4 address is up to
        // the system, and each has a plain form.
        [0, 0, 0, 0, 0, 0 | 0xffff, ..] => return Err(BadAddress::Ipv4InIpv6),
        _ if text.contains('.') => return Err(BadAddress::Ipv4InIpv6),
        [0xfc00..=0xfdff, ..] | [0xfe80..=0xfebf, ..] => Place::YourNetwork,
        _ => Place::Internet,
    };
    Ok((format!("[{ip}]"), place))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::keystore::KeyId;
    use crate::assistant::provider::{Capabilities, Endpoint};
    use crate::findings::clean;
    use crate::mcp::pctext::hidden;
    use BadAddress as B;
    use Place::*;

    fn refused(cases: &[(&str, BadAddress)]) {
        for (text, why) in cases {
            assert_eq!(Address::parse(text), Err(*why), "{text:?}");
        }
    }

    /// Rules 162 and 163: what is taken, its one written form and its place.
    #[test]
    fn plain_addresses_have_one_written_form_and_a_place() {
        for (text, form, place) in [
            ("http://localhost:11434/v1", "http://localhost:11434/v1", ThisPc),
            ("http://127.0.0.1:1234/v1", "http://127.0.0.1:1234/v1", ThisPc),
            ("https://api.example.com/v1", "https://api.example.com/v1", Internet),
            ("http://192.168.1.20:8080/v1", "http://192.168.1.20:8080/v1", YourNetwork),
            ("http://[::1]:11434/v1", "http://[::1]:11434/v1", ThisPc),
            // Letter case, spaces around it, slashes at the end, default ports.
            ("HTTP://LocalHost:11434/V1/", "http://localhost:11434/V1", ThisPc),
            ("  HTTPS://API.Example.COM  ", "https://api.example.com", Internet),
            ("http://localhost", "http://localhost", ThisPc),
            ("http://localhost/", "http://localhost", ThisPc),
            ("http://localhost:80/v1", "http://localhost/v1", ThisPc),
            ("https://localhost:443", "https://localhost", ThisPc),
            ("https://localhost:80", "https://localhost:80", ThisPc),
            ("http://localhost:443", "http://localhost:443", ThisPc),
            ("http://localhost:1", "http://localhost:1", ThisPc),
            ("http://localhost:65535", "http://localhost:65535", ThisPc),
            ("http://[0:0:0:0:0:0:0:1]", "http://[::1]", ThisPc),
            ("http://[FD00::0:A]", "http://[fd00::a]", YourNetwork),
            // Names: none but `localhost` alone is this PC, and none is known to be in the network.
            ("http://localhost.evil.example/v1", "http://localhost.evil.example/v1", Internet),
            ("http://127.0.0.1.evil.example", "http://127.0.0.1.evil.example", Internet),
            ("http://localhost.localdomain", "http://localhost.localdomain", Internet),
            ("http://localhost4", "http://localhost4", Internet),
            ("http://xn--lcalhost-n0a", "http://xn--lcalhost-n0a", Internet),
            ("http://my_nas:11434", "http://my_nas:11434", Internet),
            ("http://nas.local", "http://nas.local", Internet),
            ("http://0x7f.example", "http://0x7f.example", Internet),
            ("http://a.0x7g", "http://a.0x7g", Internet),
            // Paths.
            ("https://example.com/v1/projects/a-b/x_y~z:1/openai.v2", "https://example.com/v1/projects/a-b/x_y~z:1/openai.v2", Internet),
            ("https://example.com/...", "https://example.com/...", Internet),
        ] {
            let a = Address::parse(text).unwrap_or_else(|e| panic!("{text}: {e:?}"));
            assert_eq!((a.as_str(), a.place()), (form, place), "{text}");
            assert_eq!(Address::parse(form).as_ref(), Ok(&a), "{form}");
        }
    }

    /// Rule 163: both ends of every range.
    #[test]
    fn the_ranges_end_where_they_end() {
        for (hosts, place) in [
            (&["127.0.0.0", "127.255.255.255", "[::1]"][..], ThisPc),
            (&["10.0.0.0", "10.255.255.255", "172.16.0.0", "172.31.255.255", "192.168.0.0", "192.168.255.255", "169.254.0.0", "169.254.255.255"], YourNetwork),
            (&["[fc00::]", "[fdff:ffff::1]", "[fe80::1]", "[febf:ffff::1]"], YourNetwork),
            (&["126.255.255.255", "128.0.0.0", "9.255.255.255", "11.0.0.0", "172.15.255.255", "172.32.0.0", "192.167.255.255", "192.169.0.0", "169.253.255.255", "169.255.0.0", "1.0.0.0", "223.255.255.255"], Internet),
            (&["100.63.255.255", "100.64.0.0", "100.127.255.255", "100.128.0.0"], Internet),
            (&["[fbff:ffff::1]", "[fe00::1]", "[fe7f:ffff::1]", "[fec0::1]", "[feff::1]", "[2001:db8::1]", "[1::]", "[64:ff9b::7f00:1]", "[2002:7f00:1::1]", "[::1:0:0:1]"], Internet),
        ] {
            for host in hosts {
                let a = Address::parse(&format!("http://{host}:8080")).unwrap_or_else(|e| panic!("{host}: {e:?}"));
                assert_eq!((a.place(), a.as_str()), (place, format!("http://{host}:8080").as_str()));
            }
        }
        for host in ["0.0.0.1", "0.255.255.255", "224.0.0.0", "239.1.1.1", "240.0.0.1", "255.255.255.255", "[ff00::]", "[ff02::1]"] {
            assert_eq!(Address::parse(&format!("http://{host}")), Err(B::NotOneComputer), "{host}");
        }
    }

    /// Rule 162: a text two programs can read differently is refused, not repaired.
    #[test]
    fn odd_addresses_are_refused() {
        refused(&[
            ("", B::Empty),
            ("   ", B::Empty),
            ("localhost:11434", B::NoScheme),
            ("localhost", B::NoScheme),
            ("127.0.0.1:11434/v1", B::NoScheme),
            ("httpd:8080", B::NoScheme),
            ("//localhost", B::NoScheme),
            ("http:/localhost", B::Scheme),
            ("http:localhost", B::Scheme),
            ("HTTPS:/localhost", B::Scheme),
            ("ftp://localhost", B::Scheme),
            ("file:///etc/passwd", B::Scheme),
            ("httpss://localhost", B::Scheme),
            ("://localhost", B::Scheme),
            // What a server listens on.
            ("http://0.0.0.0:11434", B::Unspecified),
            ("http://0.0.0.0", B::Unspecified),
            ("http://[::]:11434/v1", B::Unspecified),
            ("http://[0:0:0:0:0:0:0:0]", B::Unspecified),
            // Somebody else's computer behind something that looks like this PC.
            ("http://localhost:11434@evil.example/", B::UserInfo),
            ("http://127.0.0.1@evil.example", B::UserInfo),
            ("http://user:pass@localhost", B::UserInfo),
            ("http://@localhost", B::UserInfo),
            ("http://evil.example#@localhost/", B::Fragment),
            ("http://localhost?@evil.example/", B::Query),
            ("http://localhost\\@evil.example", B::Characters),
            ("http:\\\\localhost", B::Characters),
            ("http://localhost/v1\\..", B::Characters),
            ("http://localhost/v1?key=abc", B::Query),
            ("https://api.example.com/openai?api-version=2024-10-21", B::Query),
            ("http://localhost?", B::Query),
            ("http://localhost/v1?a#b", B::Query),
            ("http://localhost/v1#a?b", B::Fragment),
            ("http://localhost/v1#x", B::Fragment),
            ("http://localhost/a@b", B::Path),
            // Characters.
            ("http://local host", B::Characters),
            ("http://local\thost", B::Characters),
            ("http://localhost\t", B::WhiteSpaceAround),
            ("http://localhost:11434/v1\r\n", B::WhiteSpaceAround),
            ("\nhttp://localhost", B::WhiteSpaceAround),
            ("  \thttp://localhost  ", B::WhiteSpaceAround),
            ("http://localhost\n  ", B::WhiteSpaceAround),
            ("http://localhost\u{a0}", B::WhiteSpaceAround),
            ("\n", B::WhiteSpaceAround),
            ("http://localhost\r\nX: y", B::Characters),
            ("\u{0}http://localhost", B::Characters),
            ("http://localhost\u{7f}", B::Characters),
            ("http://l\u{43e}calhost", B::Characters),
            ("http://\u{ff4c}ocalhost", B::Characters),
            ("http://127\u{3002}0.0.1", B::Characters),
            ("http://\u{2460}27.0.0.1", B::Characters),
            ("http://localhost\u{202e}", B::Characters),
            ("http://local\u{200b}host", B::Characters),
            ("http://b\u{fc}ro.example", B::Characters),
            // No host, or no plain one.
            ("http://", B::Host),
            ("http:///x", B::Host),
            ("http://:11434", B::Host),
            ("http://::1", B::Host),
            ("http://localhost.", B::Host),
            ("http://api.example.com.", B::Host),
            ("http://evil.localhost", B::Host),
            ("http://.localhost", B::Host),
            ("http://a..b", B::Host),
            ("http://-a.example", B::Host),
            ("http://a-.example", B::Host),
            ("http://%6cocalhost", B::Host),
            ("http://127.0.0.1%2eevil.example", B::Host),
            ("http://127.0.0.1.", B::Host),
            ("http://local{host}", B::Host),
            ("http://localhost,evil.example", B::Host),
            ("http://localhost;evil.example", B::Host),
            ("http://localhost]", B::Host),
            // Numbers.
            ("http://0x7f.1", B::Ipv4),
            ("http://0x7f000001", B::Ipv4),
            ("http://0X7F000001", B::Ipv4),
            ("http://127.0.0.0x1", B::Ipv4),
            ("http://127.0.0.0x", B::Ipv4),
            ("http://2130706433", B::Ipv4),
            ("http://127.1", B::Ipv4),
            ("http://127.0.1", B::Ipv4),
            ("http://0177.0.0.1", B::Ipv4),
            ("http://127.0.0.01", B::Ipv4),
            ("http://010.0.0.1", B::Ipv4),
            ("http://127.0.0.256", B::Ipv4),
            ("http://127.0.0.1.1", B::Ipv4),
            ("http://1.2.3.4.5", B::Ipv4),
            ("http://evil.example.1", B::Ipv4),
            ("http://0", B::Ipv4),
            // IPv6.
            ("http://[::1", B::Ipv6),
            ("http://[]", B::Ipv6),
            ("http://[::1%25eth0]", B::Ipv6),
            ("http://[fe80::1%eth0]", B::Ipv6),
            ("http://[::1::]", B::Ipv6),
            ("http://[127.0.0.1]", B::Ipv6),
            ("http://[localhost]", B::Ipv6),
            ("http://[[::1]]", B::Ipv6),
            ("http://[::00001]", B::Ipv6),
            ("http://[v1.a]", B::Ipv6),
            ("http://[::ffff:127.0.0.1]", B::Ipv4InIpv6),
            ("http://[::ffff:10.0.0.1]", B::Ipv4InIpv6),
            ("http://[::ffff:7f00:1]", B::Ipv4InIpv6),
            ("http://[::127.0.0.1]", B::Ipv4InIpv6),
            ("http://[::2]", B::Ipv4InIpv6),
            ("http://[fd00::10.0.0.1]", B::Ipv4InIpv6),
            // Ports.
            ("http://localhost:", B::Port),
            ("http://localhost:/v1", B::Port),
            ("http://localhost:0", B::Port),
            ("http://localhost:080", B::Port),
            ("http://localhost:65536", B::Port),
            ("http://localhost:+80", B::Port),
            ("http://localhost:-1", B::Port),
            ("http://localhost:80:80", B::Port),
            ("http://localhost:99999999999999999999", B::Port),
            ("http://localhost:0x50", B::Port),
            ("http://[::1]80", B::Port),
            ("http://[::1].evil.example", B::Port),
            // Paths.
            ("http://localhost//", B::Path),
            ("http://localhost//evil.example/v1", B::Path),
            ("http://localhost/v1//", B::Path),
            ("http://localhost/a//b", B::Path),
            ("http://localhost/../v1", B::Path),
            ("http://localhost/./v1", B::Path),
            ("http://localhost/v1/..", B::Path),
            ("http://localhost/%2e%2e/v1", B::Path),
            ("http://localhost/a%20b", B::Path),
            ("http://localhost/{a,b}", B::Path),
            ("http://localhost/[1-9]", B::Path),
            ("http://localhost/\"x\"", B::Path),
        ]);
    }

    #[test]
    fn lengths_have_limits() {
        let fill = |n: usize| format!("http://localhost/{}", "a".repeat(n - "http://localhost/".len()));
        assert_eq!(Address::parse(&fill(MAX_ADDRESS)).unwrap().as_str().len(), MAX_ADDRESS);
        assert_eq!(Address::parse(&fill(MAX_ADDRESS + 1)), Err(B::TooLong));
        assert_eq!(Address::parse(&"http://".repeat(1_000_000)), Err(B::TooLong));
        let label = |n: usize| Address::parse(&format!("http://{}.example", "a".repeat(n))).map(|a| a.place());
        assert_eq!((label(63), label(64)), (Ok(Internet), Err(B::Host)));
        // Labels of 49 letters and a dot: 5 are 249 characters, and a last one fills up.
        let name = |last: usize| Address::parse(&format!("http://{}{}", format!("{}.", "a".repeat(49)).repeat(5), "b".repeat(last))).map(|a| a.place());
        assert_eq!((name(3), name(4)), (Ok(Internet), Err(B::Host)));
    }

    /// Rule 164.
    #[test]
    fn a_key_goes_only_where_it_may() {
        for (text, rule) in [
            ("https://api.example.com", KeyRule::Allowed),
            ("https://192.168.1.20", KeyRule::Allowed),
            ("https://localhost", KeyRule::Allowed),
            ("http://localhost:11434", KeyRule::Allowed),
            ("http://127.0.0.1", KeyRule::Allowed),
            ("http://[::1]", KeyRule::Allowed),
            ("http://192.168.1.20", KeyRule::Warn),
            ("http://[fd00::1]", KeyRule::Warn),
            ("http://api.example.com", KeyRule::Refused),
            ("http://nas.local", KeyRule::Refused),
            ("http://100.64.0.1", KeyRule::Refused),
            ("http://8.8.8.8", KeyRule::Refused),
            ("http://api.example.com:443", KeyRule::Refused),
        ] {
            assert_eq!(Address::parse(text).unwrap().key_rule(), rule, "{text}");
        }
    }

    /// Rule 165: the notice has the host without port and path, and only when data leaves this PC.
    #[test]
    fn the_notice_names_the_host_when_data_leaves_this_pc() {
        let notice = |t: &str| Address::parse(t).unwrap().notice();
        for here in ["http://localhost:11434/v1", "https://127.0.0.1", "http://[::1]"] {
            assert_eq!(notice(here), None, "{here}");
        }
        for (text, host, place) in [("https://API.example.com:8443/v1", "api.example.com", Internet), ("http://localhost.evil.example/localhost", "localhost.evil.example", Internet), ("http://192.168.1.20:8080/v1", "192.168.1.20", YourNetwork), ("http://[FE80::1]:8080", "[fe80::1]", YourNetwork)] {
            assert_eq!(notice(text), Some(Notice { host: host.into(), place }), "{text}");
        }
    }

    /// The reasons are fixed words, one for each.
    #[test]
    fn every_reason_has_its_own_words() {
        let all = [B::Empty, B::TooLong, B::Characters, B::WhiteSpaceAround, B::NoScheme, B::Scheme, B::UserInfo, B::Query, B::Fragment, B::Host, B::Ipv4, B::Ipv6, B::Ipv4InIpv6, B::Unspecified, B::NotOneComputer, B::Port, B::Path];
        let words: std::collections::HashSet<String> = all.iter().map(|b| b.to_string()).collect();
        assert_eq!(words.len(), all.len());
    }

    /// What was judged is what an endpoint sends to.
    pub(super) fn is_sound(a: &Address) -> Result<(), String> {
        let form = a.as_str();
        let e = Endpoint::new(a, "m", None, Capabilities::default()).map_err(|e| format!("{form}: {e}"))?;
        let id = KeyId::for_address(a).map_err(|e| format!("{form}: {e}"))?;
        let shown = a.notice().map(|n| n.host);
        let rules = [
            ("the endpoint keeps the form", e.base() == form),
            ("the form reads back", Address::parse(form).as_ref() == Ok(a)),
            ("the id of its key is scheme, host and port", id.as_str() == format!("{}://{}:{}", if form.starts_with("https:") { "https" } else { "http" }, a.host, a.port)),
            ("plain characters", form.bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b'@' | b'\\' | b'%' | b'?' | b'#'))),
            ("the host is in the form", form.split('/').nth(2).is_some_and(|h| h.starts_with(&a.host))),
            ("the host is shown as it is", shown.is_none_or(|h| h == a.host && clean(&h) == h && !h.chars().any(hidden))),
            ("only this PC is this PC", a.place != ThisPc || a.host == "localhost" || a.host.trim_matches(['[', ']']).parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())),
            ("this PC is always this PC", a.place == ThisPc || (a.host != "localhost" && !a.host.trim_matches(['[', ']']).parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback()))),
        ];
        rules.iter().find(|(_, ok)| !ok).map_or(Ok(()), |(what, _)| Err(format!("{what}: {a:?}")))
    }
}

#[cfg(test)]
mod props {
    //! Rules 162 to 165 for any text: no panic, and what is taken has one written form that reads back as
    //! the same address and the same place. Run by `scripts/property-tests.sh` with the other `props`
    //! modules.

    use super::tests::is_sound;
    use super::*;
    use proptest::prelude::*;

    /// Texts made of the parts an address has, plain and odd ones.
    fn near_address() -> impl Strategy<Value = String> {
        let part = prop::sample::select(vec![
            "http://",
            "HTTPS://",
            "localhost",
            "LOCALHOST",
            "127.0.0.1",
            "127.1",
            "0x7f",
            "0177",
            "10.0.0.1",
            "192.168.1.20",
            "100.64.0.1",
            "[::1]",
            "[fd00::1]",
            "[::ffff:127.0.0.1]",
            "::",
            "[",
            "]",
            "evil.example",
            "api",
            ".",
            "..",
            ":",
            ":80",
            ":443",
            ":11434",
            ":0",
            "/",
            "//",
            "/v1",
            "@",
            "\\",
            "%2e",
            "%",
            "?",
            "#",
            " ",
            "\t",
            "\n",
            "\u{202e}",
            "\u{43e}",
            "1",
            "0",
            "-",
            "_",
            "a",
        ]);
        let part = prop_oneof![8 => part.prop_map(String::from), 1 => any::<String>()];
        let scheme = prop::sample::select(vec!["http://", "https://", "HTTP://", ""]);
        (scheme, prop::collection::vec(part, 0..6)).prop_map(|(s, p)| format!("{s}{}", p.concat()))
    }

    /// Addresses with a host of every kind.
    fn with_host() -> impl Strategy<Value = String> {
        let host = prop_oneof![any::<[u8; 4]>().prop_map(|o| Ipv4Addr::from(o).to_string()), any::<[u16; 8]>().prop_map(|s| format!("[{}]", Ipv6Addr::from(s))), "[a-zA-Z0-9_-]{1,9}(\\.[a-zA-Z0-9]{1,9}){0,3}", Just("LocalHost".to_string()),];
        (prop::sample::select(vec!["http", "Https"]), host, prop::option::of(any::<u16>()), "(/[a-z0-9.:~]{0,4}){0,3}").prop_map(|(s, h, p, path)| format!("{s}://{h}{}{path}", p.map(|p| format!(":{p}")).unwrap_or_default()))
    }

    proptest! {
        #![proptest_config(crate::metrics::props::config(1024))]

        #[test]
        fn any_text_is_a_sound_address_or_refused(any in any::<String>(), near in near_address(), host in with_host()) {
            for text in [any, near, host] {
                if let Ok(a) = Address::parse(&text) {
                    prop_assert_eq!(is_sound(&a), Ok(()), "{:?}", text);
                    prop_assert!(text.is_ascii() && !text.contains(['@', '\\']) && !text.chars().any(char::is_control), "{:?}", text);
                }
            }
        }

        /// Every address of an IPv4 host keeps that host, or is refused as no computer's.
        #[test]
        fn any_ipv4_address_keeps_its_host(o in any::<[u8; 4]>()) {
            let ip = Ipv4Addr::from(o);
            match Address::parse(&format!("http://{ip}")) {
                Ok(a) => {
                    let want = if ip.is_loopback() { Place::ThisPc } else if ip.is_private() || ip.is_link_local() { Place::YourNetwork } else { Place::Internet };
                    prop_assert_eq!((a.host, a.place), (ip.to_string(), want));
                }
                Err(e) => {
                    let want = if ip.is_unspecified() { BadAddress::Unspecified } else { BadAddress::NotOneComputer };
                    prop_assert!(e == want && (o[0] == 0 || o[0] >= 224));
                }
            }
        }
    }
}
