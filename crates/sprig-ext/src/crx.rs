use rsa::pkcs8::DecodePublicKey;
use rsa::{Pkcs1v15Sign, RsaPublicKey};
use sha2::{Digest, Sha256};

use crate::id::{id_from_bytes, id_from_public_key};
use crate::{Error, Result};

pub struct Crx {
    pub id: String,
    /// DER SubjectPublicKeyInfo of the developer key that signed the package.
    pub public_key: Vec<u8>,
    pub zip: Vec<u8>,
}

const SIGNED_DATA_PREFIX: &[u8] = b"CRX3 SignedData\x00";

fn crx_err(m: impl Into<String>) -> Error {
    Error::Crx(m.into())
}

/// Minimal protobuf wire-format reader: enough for CrxFileHeader and SignedData.
struct Proto<'a> {
    buf: &'a [u8],
    pos: usize,
}

enum Value<'a> {
    Varint,
    Bytes(&'a [u8]),
}

impl<'a> Proto<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Proto { buf, pos: 0 }
    }

    fn varint(&mut self) -> Result<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let b = *self.buf.get(self.pos).ok_or_else(|| crx_err("truncated varint"))?;
            self.pos += 1;
            v |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err(crx_err("varint too long"))
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).filter(|&e| e <= self.buf.len());
        let end = end.ok_or_else(|| crx_err("truncated protobuf field"))?;
        let s = &self.buf[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    /// Next (field number, value); fixed-width fields are skipped and reported as `Varint`.
    fn next(&mut self) -> Result<Option<(u64, Value<'a>)>> {
        if self.pos >= self.buf.len() {
            return Ok(None);
        }
        let key = self.varint()?;
        let field = key >> 3;
        let value = match key & 7 {
            0 => {
                self.varint()?;
                Value::Varint
            }
            1 => {
                self.take(8)?;
                Value::Varint
            }
            2 => {
                let len = usize::try_from(self.varint()?).map_err(|_| crx_err("field too long"))?;
                Value::Bytes(self.take(len)?)
            }
            5 => {
                self.take(4)?;
                Value::Varint
            }
            w => return Err(crx_err(format!("unsupported protobuf wire type {w}"))),
        };
        Ok(Some((field, value)))
    }
}

struct Proof<'a> {
    public_key: &'a [u8],
    signature: &'a [u8],
}

fn parse_proof(buf: &[u8]) -> Result<Proof<'_>> {
    let mut p = Proto::new(buf);
    let (mut public_key, mut signature) = (None, None);
    while let Some((field, value)) = p.next()? {
        match (field, value) {
            (1, Value::Bytes(b)) => public_key = Some(b),
            (2, Value::Bytes(b)) => signature = Some(b),
            _ => {}
        }
    }
    Ok(Proof {
        public_key: public_key.ok_or_else(|| crx_err("key proof without public key"))?,
        signature: signature.ok_or_else(|| crx_err("key proof without signature"))?,
    })
}

/// Parses and verifies a CRX3 package. The developer RSA proof matching the
/// signed crx_id must verify over the signed header data and the archive.
pub fn parse_crx(bytes: &[u8], expected_id: Option<&str>) -> Result<Crx> {
    if bytes.len() < 12 || &bytes[..4] != b"Cr24" {
        return Err(crx_err("missing Cr24 magic"));
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    match version {
        3 => {}
        2 => {
            return Err(Error::Unsupported(
                "CRX2 packages are no longer accepted; only CRX3 is supported".into(),
            ))
        }
        v => return Err(crx_err(format!("unknown CRX version {v}"))),
    }
    let header_len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let header_end = 12usize
        .checked_add(header_len)
        .filter(|&e| e <= bytes.len())
        .ok_or_else(|| crx_err("header length exceeds file size"))?;
    let header = &bytes[12..header_end];
    let zip = &bytes[header_end..];

    let mut rsa_proofs = Vec::new();
    let mut signed_header_data = None;
    let mut p = Proto::new(header);
    while let Some((field, value)) = p.next()? {
        match (field, value) {
            (2, Value::Bytes(b)) => rsa_proofs.push(parse_proof(b)?),
            (10000, Value::Bytes(b)) => signed_header_data = Some(b),
            _ => {}
        }
    }
    let signed_header_data = signed_header_data.ok_or_else(|| crx_err("missing signed header data"))?;

    let mut crx_id = None;
    let mut p = Proto::new(signed_header_data);
    while let Some((field, value)) = p.next()? {
        if let (1, Value::Bytes(b)) = (field, value) {
            crx_id = Some(b);
        }
    }
    let crx_id = crx_id.filter(|b| b.len() == 16).ok_or_else(|| crx_err("missing or malformed crx_id"))?;
    let id = id_from_bytes(crx_id);

    let proof = rsa_proofs
        .iter()
        .find(|pr| id_from_public_key(pr.public_key) == id)
        .ok_or_else(|| crx_err("no RSA key proof matches the crx_id"))?;

    let key = RsaPublicKey::from_public_key_der(proof.public_key)
        .map_err(|e| crx_err(format!("bad public key: {e}")))?;
    let mut h = Sha256::new();
    h.update(SIGNED_DATA_PREFIX);
    h.update((signed_header_data.len() as u32).to_le_bytes());
    h.update(signed_header_data);
    h.update(zip);
    key.verify(Pkcs1v15Sign::new::<Sha256>(), &h.finalize(), proof.signature)
        .map_err(|_| crx_err("signature verification failed"))?;

    if let Some(expected) = expected_id {
        if !expected.eq_ignore_ascii_case(&id) {
            return Err(Error::IdMismatch { expected: expected.to_owned(), actual: id });
        }
    }
    Ok(Crx { id, public_key: proof.public_key.to_vec(), zip: zip.to_vec() })
}
