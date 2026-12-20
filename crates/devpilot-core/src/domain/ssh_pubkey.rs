//! Strict validation of OpenSSH public-key files (`*.pub`).
//!
//! A `.pub` path is attacker-influenced input: it can be a symlink to the
//! private key, an arbitrary file, or garbage. Nothing read from such a file
//! is ever returned to callers unless it is exactly one well-formed public
//! key line. The returned value is *re-serialised* from the validated parts,
//! never the raw file text.

/// Key types OpenSSH writes to `.pub` files (plain and certificate forms).
const KEY_TYPES: &[&str] = &[
    "ssh-ed25519",
    "ssh-rsa",
    "ssh-dss",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "ecdsa-sha2-nistp521",
    "sk-ssh-ed25519@openssh.com",
    "sk-ecdsa-sha2-nistp256@openssh.com",
    "ssh-ed25519-cert-v01@openssh.com",
    "ssh-rsa-cert-v01@openssh.com",
    "ssh-dss-cert-v01@openssh.com",
    "ecdsa-sha2-nistp256-cert-v01@openssh.com",
    "ecdsa-sha2-nistp384-cert-v01@openssh.com",
    "ecdsa-sha2-nistp521-cert-v01@openssh.com",
    "sk-ssh-ed25519-cert-v01@openssh.com",
    "sk-ecdsa-sha2-nistp256-cert-v01@openssh.com",
];

/// Upper bound for a public key blob (largest realistic RSA certificates
/// stay far below this); the file itself is separately capped at 16 KiB.
const MAX_BLOB_CHARS: usize = 12 * 1024;
const MAX_COMMENT_CHARS: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicKeyLine {
    pub key_type: String,
    pub blob: String,
    pub comment: Option<String>,
}

impl PublicKeyLine {
    /// Canonical one-line form built only from validated parts.
    pub fn to_line(&self) -> String {
        match &self.comment {
            Some(comment) => format!("{} {} {}", self.key_type, self.blob, comment),
            None => format!("{} {}", self.key_type, self.blob),
        }
    }
}

fn b64_value(c: u8) -> Option<u32> {
    match c {
        b'A'..=b'Z' => Some((c - b'A') as u32),
        b'a'..=b'z' => Some((c - b'a' + 26) as u32),
        b'0'..=b'9' => Some((c - b'0' + 52) as u32),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Strict standard base64 (padded) decoding.
fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    if bytes.is_empty() || bytes.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let chunks = bytes.len() / 4;
    for (index, chunk) in bytes.chunks(4).enumerate() {
        let last = index + 1 == chunks;
        let pad = chunk.iter().rev().take_while(|&&c| c == b'=').count();
        if pad > 2 || (pad > 0 && !last) {
            return None;
        }
        let mut acc = 0u32;
        for &c in &chunk[..4 - pad] {
            acc = (acc << 6) | b64_value(c)?;
        }
        acc <<= 6 * pad as u32;
        let decoded = [(acc >> 16) as u8, (acc >> 8) as u8, acc as u8];
        out.extend_from_slice(&decoded[..3 - pad]);
    }
    Some(out)
}

/// The blob must be valid base64 whose SSH wire encoding starts with the
/// declared key type (`uint32 len || type`), as every OpenSSH key does.
fn blob_matches_type(blob: &str, key_type: &str) -> bool {
    if blob.len() > MAX_BLOB_CHARS {
        return false;
    }
    let Some(raw) = decode_base64(blob) else {
        return false;
    };
    if raw.len() < 4 {
        return false;
    }
    let len = u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]) as usize;
    len == key_type.len() && raw.len() > 4 + len && &raw[4..4 + len] == key_type.as_bytes()
}

/// Parse the text of a `.pub` file. Accepts exactly one key line (blank and
/// `#` comment lines are ignored). Anything else — private keys, multiple
/// keys, unknown types, malformed or mismatched blobs, control characters —
/// yields `None`.
pub fn parse_public_key_file(text: &str) -> Option<PublicKeyLine> {
    // Belt and braces: never treat anything that looks like private key
    // material as a public key, whatever else the file contains.
    if text.contains("PRIVATE KEY") || text.contains('\0') {
        return None;
    }
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'));
    let line = lines.next()?;
    if lines.next().is_some() {
        return None;
    }
    let mut parts = line.splitn(3, char::is_whitespace);
    let key_type = parts.next()?;
    let blob = parts.next()?.trim();
    let comment = parts.next().map(str::trim).filter(|c| !c.is_empty());
    if !KEY_TYPES.contains(&key_type) || !blob_matches_type(blob, key_type) {
        return None;
    }
    if let Some(comment) = comment
        && (comment.chars().count() > MAX_COMMENT_CHARS || comment.chars().any(char::is_control))
    {
        return None;
    }
    Some(PublicKeyLine {
        key_type: key_type.to_string(),
        blob: blob.to_string(),
        comment: comment.map(str::to_string),
    })
}

#[cfg(test)]
pub(crate) mod test_support {
    /// Minimal base64 encoder so tests can build structurally valid keys.
    pub fn encode_base64(data: &[u8]) -> String {
        const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in data.chunks(3) {
            let b = [
                chunk[0],
                *chunk.get(1).unwrap_or(&0),
                *chunk.get(2).unwrap_or(&0),
            ];
            let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
            for i in 0..4 {
                if i <= chunk.len() {
                    out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    /// A syntactically valid public key line; `seed` varies the key bytes.
    pub fn valid_pubkey(key_type: &str, seed: u8, comment: &str) -> String {
        let mut wire = (key_type.len() as u32).to_be_bytes().to_vec();
        wire.extend_from_slice(key_type.as_bytes());
        wire.extend_from_slice(&32u32.to_be_bytes());
        wire.extend((0..32u8).map(|i| i.wrapping_mul(7).wrapping_add(seed)));
        let blob = encode_base64(&wire);
        if comment.is_empty() {
            format!("{key_type} {blob}\n")
        } else {
            format!("{key_type} {blob} {comment}\n")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{encode_base64, valid_pubkey};
    use super::*;

    #[test]
    fn accepts_valid_keys_and_reserialises_from_parts() {
        let text = valid_pubkey("ssh-ed25519", 1, "dev@example.com");
        let key = parse_public_key_file(&text).expect("valid");
        assert_eq!(key.key_type, "ssh-ed25519");
        assert_eq!(key.comment.as_deref(), Some("dev@example.com"));
        assert_eq!(key.to_line(), text.trim());
        let rsa = valid_pubkey("ssh-rsa", 9, "");
        assert!(parse_public_key_file(&format!("# comment\n\n{rsa}\n")).is_some());
    }

    #[test]
    fn rejects_private_keys_and_arbitrary_text() {
        let private = "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAABG5vbmU=\n-----END OPENSSH PRIVATE KEY-----\n";
        assert_eq!(parse_public_key_file(private), None);
        let pem = "-----BEGIN RSA PRIVATE KEY-----\nMIIEow==\n-----END RSA PRIVATE KEY-----\n";
        assert_eq!(parse_public_key_file(pem), None);
        // A valid public key line followed by private material is still refused.
        let mixed = format!("{}{private}", valid_pubkey("ssh-ed25519", 2, "x"));
        assert_eq!(parse_public_key_file(&mixed), None);
        assert_eq!(parse_public_key_file("password=hunter2\n"), None);
        assert_eq!(parse_public_key_file(""), None);
    }

    #[test]
    fn rejects_malformed_or_mismatched_blobs() {
        assert_eq!(parse_public_key_file("ssh-ed25519 AAAAC3valid x\n"), None);
        assert_eq!(parse_public_key_file("ssh-ed25519 not*base64 x\n"), None);
        // Blob declares ssh-rsa but the line says ssh-ed25519.
        let rsa = valid_pubkey("ssh-rsa", 3, "");
        let blob = rsa.split_whitespace().nth(1).unwrap();
        assert_eq!(
            parse_public_key_file(&format!("ssh-ed25519 {blob}\n")),
            None
        );
        // Unknown type, two keys, control characters in the comment.
        let unknown_blob = encode_base64(b"\0\0\0\x07ssh-foo\0\0\0\x01x");
        assert_eq!(
            parse_public_key_file(&format!("ssh-foo {unknown_blob}\n")),
            None
        );
        let two = format!(
            "{}{}",
            valid_pubkey("ssh-ed25519", 4, "a"),
            valid_pubkey("ssh-ed25519", 5, "b")
        );
        assert_eq!(parse_public_key_file(&two), None);
        let ctl = valid_pubkey("ssh-ed25519", 6, "evil\u{1b}[2J");
        assert_eq!(parse_public_key_file(&ctl), None);
    }

    #[test]
    fn base64_decoder_is_strict() {
        assert_eq!(decode_base64("TWFu"), Some(b"Man".to_vec()));
        assert_eq!(decode_base64("TWE="), Some(b"Ma".to_vec()));
        assert_eq!(decode_base64("TQ=="), Some(b"M".to_vec()));
        assert_eq!(decode_base64("TQ==TWFu"), None, "padding mid-stream");
        assert_eq!(decode_base64("TWF"), None, "length not multiple of 4");
        assert_eq!(decode_base64("T==="), None);
    }
}
