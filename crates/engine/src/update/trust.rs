use std::io::Read;
use std::path::Path;

use ed25519_compact::{KeyPair, PublicKey, Seed, Signature};
use sha2::{Digest, Sha256};

pub(super) const PUBLIC_KEY: &str = "b02910e854247bc4f03bff3b89c7d3badef37402326c8836818777f56233f670";
pub(super) const SUMS: &str = "SHA256SUMS";
pub(super) const SIGNATURE: &str = "SHA256SUMS.sig";

fn from_hex(text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    if text.len() % 2 != 0 || !text.is_ascii() {
        return None;
    }
    (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok()).collect()
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(super) fn public_key(hex: &str) -> Result<PublicKey, String> {
    let bytes = from_hex(hex).ok_or("the update key is not hexadecimal")?;
    PublicKey::from_slice(&bytes).map_err(|_| "the update key has the wrong length".to_owned())
}

pub(super) fn compiled_key() -> PublicKey {
    public_key(PUBLIC_KEY).expect("the compiled update key is valid")
}

pub(super) fn verify_sums(sums: &[u8], signature: &[u8], key: &PublicKey) -> Result<(), String> {
    let text = std::str::from_utf8(signature).map_err(|_| "the signature file is not text".to_owned())?;
    let bytes = from_hex(text).ok_or("the signature file is not hexadecimal")?;
    let signature = Signature::from_slice(&bytes).map_err(|_| "the signature file has the wrong length".to_owned())?;
    key.verify(sums, &signature).map_err(|_| "the signature of SHA256SUMS does not match Kelvin's update key".to_owned())
}

pub fn sign_sums(sums: &[u8], seed_hex: &str) -> Result<String, String> {
    let seed = from_hex(seed_hex).ok_or("the signing key is not hexadecimal")?;
    let pair = KeyPair::from_seed(Seed::from_slice(&seed).map_err(|_| "the signing key has the wrong length".to_owned())?);
    if to_hex(&pair.pk[..]) != PUBLIC_KEY {
        return Err("the signing key is not the key that Kelvin trusts".to_owned());
    }
    Ok(format!("{}\n", to_hex(&pair.sk.sign(sums, None)[..])))
}

pub(super) fn expected_hash(sums: &str, name: &str) -> Result<String, String> {
    sums.lines()
        .filter_map(|line| {
            let (hash, file) = line.split_once(char::is_whitespace)?;
            let file = file.trim_start().trim_start_matches('*');
            (file == name && hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())).then(|| hash.to_ascii_lowercase())
        })
        .next()
        .ok_or_else(|| format!("SHA256SUMS does not list {name}"))
}

pub(super) fn hash_of(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut chunk = vec![0u8; 1 << 20];
    loop {
        let count = file.read(&mut chunk).map_err(|error| format!("{}: {error}", path.display()))?;
        if count == 0 {
            return Ok(to_hex(&hasher.finalize()));
        }
        hasher.update(&chunk[..count]);
    }
}

pub(super) fn copy_hashed(from: &Path, to: &Path) -> Result<String, String> {
    use std::io::Write;
    let named = |path: &Path, error: std::io::Error| format!("{}: {error}", path.display());
    let mut input = std::fs::File::open(from).map_err(|error| named(from, error))?;
    let mut output = std::fs::OpenOptions::new().write(true).create_new(true).open(to).map_err(|error| named(to, error))?;
    let mut hasher = Sha256::new();
    let mut chunk = vec![0u8; 1 << 20];
    loop {
        let count = input.read(&mut chunk).map_err(|error| named(from, error))?;
        if count == 0 {
            output.sync_all().map_err(|error| named(to, error))?;
            return Ok(to_hex(&hasher.finalize()));
        }
        hasher.update(&chunk[..count]);
        output.write_all(&chunk[..count]).map_err(|error| named(to, error))?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUMS_TEXT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  Kelvin-windows-x64.exe\nbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb *Kelvin-linux-x86_64.tar.xz\n";

    #[test]
    fn a_signature_that_the_owners_vault_key_made_with_openssl_verifies_with_the_compiled_key() {
        let signature = "15ad486e17592833f69e246e73ef5eaa45d41af79d10066582998e0ec084c63b09874bd64d6c2c874e736bf487be6963c950df81d6de730213425558f032f609";
        verify_sums(b"kelvin update key check 1\n", signature.as_bytes(), &compiled_key()).unwrap();
        assert!(verify_sums(b"kelvin update key check 2\n", signature.as_bytes(), &compiled_key()).is_err());
    }

    #[test]
    fn the_compiled_key_is_a_valid_key_and_a_signing_key_of_another_pair_is_refused() {
        compiled_key();
        let error = sign_sums(b"x", &to_hex(&[3u8; 32])).unwrap_err();
        assert!(error.contains("not the key that Kelvin trusts"), "{error}");
        assert!(sign_sums(b"x", "zz").is_err());
    }

    #[test]
    fn the_hash_of_a_name_is_read_from_both_spellings_of_a_sums_line_and_a_missing_name_is_an_error() {
        assert_eq!(expected_hash(SUMS_TEXT, "Kelvin-windows-x64.exe").unwrap(), "a".repeat(64));
        assert_eq!(expected_hash(SUMS_TEXT, "Kelvin-linux-x86_64.tar.xz").unwrap(), "b".repeat(64));
        assert!(expected_hash(SUMS_TEXT, "Kelvin-macos-arm64.dmg").unwrap_err().contains("does not list"));
        assert!(expected_hash("short  Kelvin-windows-x64.exe\n", "Kelvin-windows-x64.exe").is_err());
        assert!(expected_hash("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  ../Kelvin-windows-x64.exe\n", "Kelvin-windows-x64.exe").is_err());
    }

    #[test]
    fn the_hash_of_a_file_matches_the_published_vector_and_a_changed_byte_changes_it() {
        let folder = std::env::temp_dir().join(format!("kelvin-trust-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("abc");
        std::fs::write(&file, b"abc").unwrap();
        assert_eq!(hash_of(&file).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        std::fs::write(&file, b"abd").unwrap();
        assert_ne!(hash_of(&file).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let big = folder.join("big");
        std::fs::write(&big, vec![b'a'; 3_000_000]).unwrap();
        assert_eq!(hash_of(&big).unwrap(), crate::vcs::sha256::hash256_hex_string(&vec![b'a'; 3_000_000]), "a file longer than one read chunk hashes like the same bytes in memory");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
