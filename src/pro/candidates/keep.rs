//! Names that mark data someone may still need (#339, rules 75 and 78). Only names from the scan
//! tree are looked at: none of these files is ever opened.

use crate::pro::diskspace::ext_of;

/// More personal files than this (photos, videos, documents, text and table files) at or below a
/// folder and it is no leftover; an app brings a few text files and pictures of its own.
pub const KEEP_DOCS: u32 = 5;

/// Sub-folder names (lower-case, whole name) of profiles, keys, saves, backups and environments.
const KEEP_DIRS: &[&str] = &[
    "profiles", "profile", ".ssh", "ssh", ".gnupg", "gnupg", "keys", "keyring", "keyrings", "vaults", "saves", "save", "saved", "savedata", "savegame", "savegames", "savedgames", "saved games",
    "my games", "mail", "imapmail", "local folders", "flexnet", "sentinel", "hasp", "codemeter", "certificates", "certs", "chaindata", "chainstate", "backup", "backups", "projects", "documents",
    "env", "venv", ".env", ".venv", "wireguard",
];

/// Keys, certificates, password databases, wallets, mail stores.
const SECRET_EXT: &[&str] = &[
    "kdbx", "kdb", "psafe3", "keyx", "pem", "key", "ppk", "pfx", "p12", "jks", "keystore", "gpg", "pgp", "asc", "kbx", "ovpn", "wallet", "1pux", "opvault", "agilekeychain", "pst", "ost", "mbox",
    "dbx", "msf", "eml",
];

/// Saves, licences, databases, backups, office documents.
const KEEP_EXT: &[&str] = &[
    "sav", "save", "lic", "license", "licence", "sqlite", "sqlite3", "db", "db3", "mdb", "accdb", "bak", "tib", "tibx", "vhd", "vhdx", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods",
    "odp",
];

const SECRET_FILES: &[&str] = &["id_rsa", "id_ed25519", "id_ecdsa", "id_dsa", "known_hosts", "authorized_keys", "key3.db", "key4.db", "logins.json", "cert9.db", "login data", ".env"];

/// Text and table files, counted with the personal files ([`super::is_personal`]'s extensions).
const TEXT_EXT: &[&str] = &["txt", "md", "csv", "tsv", "json5", "tex"];

fn starts_secret(n: &str) -> bool {
    ["wallet", "keystore", "seed", "vault"].iter().any(|p| n.starts_with(p))
}

/// `*licen[cs]e*`, `activation*`, or the word "lic" (`tool.lic`, `lic_2.dat`; not "client").
fn licence_like(n: &str) -> bool {
    n.contains("license") || n.contains("licence") || n.starts_with("activation") || super::names::words(n).iter().any(|w| w.strip_prefix("lic").is_some_and(|r| r.chars().all(|c| c.is_ascii_digit())))
}

/// A folder name that marks data someone may still need.
pub fn keep_worthy_dir(name: &str) -> bool {
    let n = name.trim().to_lowercase();
    KEEP_DIRS.contains(&n.as_str()) || starts_secret(&n) || licence_like(&n)
}

/// A file name that marks data someone may still need.
pub fn keep_worthy_file(name: &str) -> bool {
    let n = name.trim().to_lowercase();
    sensitive_file(&n) || KEEP_EXT.contains(&ext_of(&n).as_str()) || licence_like(&n) || (n.starts_with("slot") && n.ends_with(".dat"))
}

/// Keys, wallets, password databases and mail stores by name: never read by Compare (rule 78).
pub fn sensitive_file(name: &str) -> bool {
    let n = name.trim().to_lowercase();
    SECRET_FILES.contains(&n.as_str()) || SECRET_EXT.contains(&ext_of(&n).as_str()) || starts_secret(&n)
}

/// A folder whose files Compare never reads: key, wallet and mail folders.
pub fn sensitive_dir(name: &str) -> bool {
    let n = name.trim().to_lowercase();
    starts_secret(&n) || matches!(n.as_str(), ".ssh" | "ssh" | ".gnupg" | "gnupg" | "keys" | "keyring" | "keyrings" | "mail" | "imapmail" | "local folders" | "thunderbird" | "outlook files" | "wireguard")
}

/// A personal file by its extension, for the count against [`KEEP_DOCS`].
pub fn document_like(name: &str) -> bool {
    let e = ext_of(name);
    super::PERSONAL_EXT.contains(&e.as_str()) || TEXT_EXT.contains(&e.as_str())
}

/// The two halves of "a `.conf` beside a `wg*`" (WireGuard): (is a `.conf`, starts with "wg").
pub fn wireguard_parts(name: &str) -> (bool, bool) {
    let n = name.trim().to_lowercase();
    (n.ends_with(".conf"), n.starts_with("wg"))
}
