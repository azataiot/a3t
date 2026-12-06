use crate::{Error, Result};
use age::pq::{Identity, Recipient};
use std::io::{Read, Write};
use zeroize::Zeroizing;

const MAGIC: &str = "a3t1";

pub enum Payload {
    Value(Vec<u8>),
    File { name: String, bytes: Vec<u8> },
}

pub fn seal(recipients: &[Recipient], payload: &Payload) -> Result<Vec<u8>> {
    let plain = Zeroizing::new(match payload {
        Payload::Value(bytes) => [format!("{MAGIC} value\n").as_bytes(), bytes].concat(),
        Payload::File { name, bytes } => {
            [format!("{MAGIC} file {name}\n").as_bytes(), bytes].concat()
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
    let bytes = plain[split + 1..].to_vec();
    let mut parts = header.splitn(3, ' ');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(MAGIC), Some("value"), None) => Ok(Payload::Value(bytes)),
        (Some(MAGIC), Some("file"), Some(name)) => Ok(Payload::File {
            name: name.to_string(),
            bytes,
        }),
        _ => Err(Error::new("secret has an unknown a3t header")),
    }
}
