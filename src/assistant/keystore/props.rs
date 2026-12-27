//! Property tests of rules 171, 174 and 175. Same settings as [`crate::metrics::props`]; a failure writes
//! its seed to `proptest-regressions/assistant/keystore/props.txt`.
//!
//! - Any text as a host gives an id or [`KeyError::BadAddress`]; an id is the scheme, host and port as given,
//!   and has only characters of a fixed set.
//! - Two different services never have the same id. (That every checked address has an id is in the
//!   properties of [`crate::assistant::address`].)
//! - Any bytes in a store are a key that a header can carry, or an error.
//! - Any code and output of the three systems has a meaning, and no error has a text of theirs.

use super::*;
use crate::metrics::props::config;
use proptest::prelude::*;

/// Hosts that are nearly right, and any text.
fn host() -> impl Strategy<Value = String> {
    let piece = prop::sample::select(vec![
        "a", "b", "api", "example", "com", ".", ".", "-", "_", ":", "1", "80", "443", "127", "0", "0x7f", "::1", "[", "]", "[::1]", "/", "\\", "@", "%", "A", "ä", " ", "\0", "\n", "*", "?",
    ]);
    prop_oneof![
        3 => prop::collection::vec(piece, 0..8).prop_map(|p| p.concat()),
        3 => "[a-b]{1,2}(\\.[a-b0-1]{1,2}){0,2}",
        1 => any::<[u16; 8]>().prop_map(|p| format!("[{}]", Ipv6Addr::from(p))),
        1 => any::<[u8; 4]>().prop_map(|p| Ipv4Addr::from(p).to_string()),
        2 => any::<String>(),
    ]
}

/// Few ports, so that two of them are often the same.
fn port() -> impl Strategy<Value = u16> {
    prop_oneof![prop::sample::select(vec![0u16, 1, 8, 80, 443]), any::<u16>()]
}

proptest! {
    #![proptest_config(config(1024))]

    #[test]
    fn an_id_is_the_host_and_port_as_given_or_refused(https in any::<bool>(), host in host(), port in port()) {
        match KeyId::new(https, &host, port) {
            Ok(id) => {
                prop_assert_eq!(id.as_str(), format!("{}://{host}:{port}", if https { "https" } else { "http" }));
                prop_assert!(id.as_str().len() <= MAX_ID);
                prop_assert!(id.as_str().bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'_' | b':' | b'/' | b'[' | b']')));
                prop_assert!(id.as_str().starts_with("http"));
            }
            Err(e) => prop_assert_eq!(e, KeyError::BadAddress),
        }
    }

    #[test]
    fn two_services_never_share_an_id(a in (any::<bool>(), host(), port()), b in (any::<bool>(), host(), port())) {
        if let (Ok(x), Ok(y)) = (KeyId::new(a.0, &a.1, a.2), KeyId::new(b.0, &b.1, b.2)) {
            prop_assert_eq!(x == y, a == b);
        }
    }

    #[test]
    fn what_is_stored_is_a_key_or_an_error(bytes in prop_oneof![any::<Vec<u8>>(), "[ -~]{0,20}\\s?".prop_map(String::into_bytes)]) {
        match stored(&bytes) {
            Ok(key) => prop_assert!((1..=MAX_KEY_BYTES).contains(&key.expose().len()) && key.expose().bytes().all(|b| b.is_ascii_graphic())),
            Err(e) => prop_assert_eq!(e, KeyError::Unreadable),
        }
    }

    #[test]
    fn any_answer_of_a_system_has_a_meaning(code in any::<Option<i32>>(), out in any::<Vec<u8>>(), said in "\\PC{0,40}") {
        let said = format!("Zyxq{said}");
        let mut errors = vec![raw::secret_tool(code, said.as_bytes())];
        errors.extend(raw::windows(code.unwrap_or(0) as u32));
        errors.extend(raw::hresult(code.unwrap_or(0)));
        errors.push(raw::still_there(code, said.as_bytes()));
        errors.extend(raw::keychain(code.unwrap_or(0)));
        errors.extend(raw::found(code, &out, said.as_bytes()).err());
        for e in errors {
            let shown = format!("{e} {e:?}");
            prop_assert!(!shown.contains("Zyxq"));
        }
    }
}
