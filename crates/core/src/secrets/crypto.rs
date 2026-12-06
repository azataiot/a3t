use crate::{Error, Result};
use age::pq::{Identity, Recipient};
use std::io::{Read, Write};
use zeroize::Zeroizing;

const MAGIC: &str = "a3t1";

pub enum Payload {
    Value(Zeroizing<Vec<u8>>),
    File {
        name: String,
        bytes: Zeroizing<Vec<u8>>,
    },
}

impl Payload {
    pub fn value(bytes: Vec<u8>) -> Self {
        Payload::Value(Zeroizing::new(bytes))
    }

    pub fn file(name: String, bytes: Vec<u8>) -> Self {
        Payload::File {
            name,
            bytes: Zeroizing::new(bytes),
        }
    }
}

fn check_file_name(name: &str) -> Result<()> {
    if name.is_empty() || name.chars().any(char::is_control) {
        return Err(Error::invalid(
            "file secret name must not be empty or hold control characters",
        ));
    }
    Ok(())
}

pub fn seal(recipients: &[Recipient], payload: &Payload) -> Result<Vec<u8>> {
    let plain = Zeroizing::new(match payload {
        Payload::Value(bytes) => [format!("{MAGIC} value\n").as_bytes(), bytes.as_slice()].concat(),
        Payload::File { name, bytes } => {
            check_file_name(name)?;
            [
                format!("{MAGIC} file {name}\n").as_bytes(),
                bytes.as_slice(),
            ]
            .concat()
        }
    });
    let encryptor =
        age::Encryptor::with_recipients(recipients.iter().map(|r| r as &dyn age::Recipient))
            .map_err(|e| Error::new(format!("cannot encrypt: {e}")))?;
    let mut out = Vec::new();
    let mut writer = encryptor.wrap_output(&mut out)?;
    writer.write_all(&plain)?;
    writer.finish()?;
    Ok(out)
}

pub fn open(identity: &Identity, ciphertext: &[u8]) -> Result<Payload> {
    let decryptor =
        age::Decryptor::new(ciphertext).map_err(|e| Error::new(format!("not an age file: {e}")))?;
    let mut reader = decryptor
        .decrypt(std::iter::once(identity as &dyn age::Identity))
        .map_err(|e| Error::new(format!("cannot decrypt with this machine's key: {e}")))?;
    let mut plain = Zeroizing::new(Vec::new());
    reader.read_to_end(&mut plain)?;
    let split = plain
        .iter()
        .position(|b| *b == b'\n')
        .ok_or_else(|| Error::new("secret has no a3t header"))?;
    let header = String::from_utf8_lossy(&plain[..split]).to_string();
    let bytes = Zeroizing::new(plain[split + 1..].to_vec());
    let mut parts = header.splitn(3, ' ');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(MAGIC), Some("value"), None) => Ok(Payload::Value(bytes)),
        (Some(MAGIC), Some("file"), Some(name)) => {
            check_file_name(name)?;
            Ok(Payload::File {
                name: name.to_string(),
                bytes,
            })
        }
        _ => Err(Error::new("secret has an unknown a3t header")),
    }
}

#[cfg(test)]
mod tests {
    use super::{Payload, open, seal};
    use age::pq::Identity;

    #[test]
    fn seal_rejects_empty_or_control_char_file_names() {
        let id = Identity::generate();
        let rec = id.to_public();
        for bad in ["", "a\nb", "a\rb", "a\0b"] {
            let payload = Payload::file(bad.to_string(), b"secret".to_vec());
            assert!(
                seal(std::slice::from_ref(&rec), &payload).is_err(),
                "{bad:?}"
            );
        }
        let ok = Payload::file("cert.pem".to_string(), b"pem-data".to_vec());
        let sealed = seal(std::slice::from_ref(&rec), &ok).unwrap();
        match open(&id, &sealed).unwrap() {
            Payload::File { name, bytes } => {
                assert_eq!(name, "cert.pem");
                assert_eq!(bytes.as_slice(), b"pem-data");
            }
            _ => panic!("expected file payload"),
        }
    }
}
