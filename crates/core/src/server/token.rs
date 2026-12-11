// Tokens of the ag server. A token is shown once, when it is made, and the
// server keeps only its SHA-256, so a copy of the database lets no one in.

use crate::{Error, Result};
use sha2::{Digest, Sha256};

// A person's token, and the short-lived token of one agent session.
pub const PERSON_PREFIX: &str = "agp_";
pub const AGENT_PREFIX: &str = "aga_";
// The cookie of a browser that signed in with a person's token.
pub const WEB_PREFIX: &str = "agw_";
const SECRET_BYTES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Person,
    Agent,
    Web,
}

impl Kind {
    fn prefix(self) -> &'static str {
        match self {
            Kind::Person => PERSON_PREFIX,
            Kind::Agent => AGENT_PREFIX,
            Kind::Web => WEB_PREFIX,
        }
    }
}

pub fn generate(kind: Kind) -> Result<String> {
    let mut bytes = [0u8; SECRET_BYTES];
    getrandom::fill(&mut bytes)
        .map_err(|e| Error::new(format!("cannot read random bytes for a token: {e}")))?;
    let mut token = String::with_capacity(kind.prefix().len() + SECRET_BYTES * 2);
    token.push_str(kind.prefix());
    for b in bytes {
        token.push_str(&format!("{b:02x}"));
    }
    zeroize::Zeroize::zeroize(&mut bytes);
    Ok(token)
}

pub fn digest(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

// Only the shape that `generate` makes is looked up, so a guess of another
// shape never reaches the database.
pub fn kind_of(token: &str) -> Option<Kind> {
    let (kind, rest) = if let Some(rest) = token.strip_prefix(PERSON_PREFIX) {
        (Kind::Person, rest)
    } else if let Some(rest) = token.strip_prefix(WEB_PREFIX) {
        (Kind::Web, rest)
    } else {
        (Kind::Agent, token.strip_prefix(AGENT_PREFIX)?)
    };
    (rest.len() == SECRET_BYTES * 2 && rest.bytes().all(|b| b.is_ascii_hexdigit())).then_some(kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_have_their_kind_and_differ() {
        let a = generate(Kind::Person).unwrap();
        let b = generate(Kind::Person).unwrap();
        assert_ne!(a, b);
        assert_eq!(kind_of(&a), Some(Kind::Person));
        let agent = generate(Kind::Agent).unwrap();
        assert_eq!(kind_of(&agent), Some(Kind::Agent));
        assert_eq!(kind_of("agp_short"), None);
        assert_eq!(kind_of(&a.replace("agp_", "xyz_")), None);
        assert_ne!(digest(&a), digest(&b));
    }
}
