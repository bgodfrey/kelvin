// Port of KiCad 10.0.8 common/embedded_files.cpp (EMBEDDED_FILES::CompressAndEncode, DecompressAndDecode, GetTemporaryFileName, UpdateFontFiles).

use std::fs;
use std::path::{Path, PathBuf};

use crate::font::add_font_files;
use crate::geom::mmh3_hash::Mmh3Hash;
use crate::project::backup::sha256_hex;
use crate::project::pcm::user_cache_path;
use crate::sch::items::base64_decode;

const EMBEDDED_FILES_SEED: u32 = 0xABBA2345;
const ZSTD_LEVEL: i32 = 15;
const MAX_DECOMPRESSED_SIZE: u64 = 1_000_000_000;
const SHA256_HEX_LENGTH: usize = 64;

fn data_hash(data: &[u8]) -> String {
    let mut hash = Mmh3Hash::new(EMBEDDED_FILES_SEED);
    if crate::backplane::compatible() {
        hash.add_data_exact(data);
    } else {
        hash.add_data(data);
    }
    hash.digest().to_string_hex()
}

fn legacy_data_hash(data: &[u8]) -> String {
    let mut hash = Mmh3Hash::new(EMBEDDED_FILES_SEED);
    hash.add_data(data);
    hash.digest().to_string_hex()
}

pub fn compress_and_encode(data: &[u8]) -> (String, String) {
    let mut compressed = vec![0u8; zstd_safe::compress_bound(data.len())];
    let size = zstd_safe::compress(&mut compressed[..], data, ZSTD_LEVEL).expect("the buffer holds the compress bound");
    compressed.truncate(size);
    (base64_encode(&compressed), data_hash(data))
}

pub fn decompress_and_decode(compressed_encoded_data: &str, stored_hash: &str, allow_empty_hash: bool) -> Option<(Vec<u8>, String)> {
    let compressed = base64_decode(compressed_encoded_data)?;
    let size = zstd_safe::get_frame_content_size(&compressed).ok().flatten().filter(|&size| size <= MAX_DECOMPRESSED_SIZE)?;
    let mut data = vec![0u8; size as usize];
    let written = zstd_safe::decompress(&mut data[..], &compressed).ok()?;
    data.truncate(written);
    let new_hash = data_hash(&data);
    let test_hash = if allow_empty_hash && stored_hash.is_empty() {
        String::new()
    } else if stored_hash.len() == SHA256_HEX_LENGTH {
        sha256_hex(&data)
    } else {
        new_hash.clone()
    };
    (test_hash == stored_hash || crate::backplane::compatible() && legacy_data_hash(&data) == stored_hash).then_some((data, new_hash))
}

pub fn upgrade_legacy_hash(compressed_encoded_data: &str, stored_hash: &mut String) {
    if (stored_hash.len() == SHA256_HEX_LENGTH || crate::backplane::compatible()) && let Some((_, digest)) = decompress_and_decode(compressed_encoded_data, stored_hash, false) {
        *stored_hash = digest;
    }
}

fn temporary_file_name(cache_directory: &Path, name: &str, data: &[u8], hash: &str) -> Option<PathBuf> {
    let directory = cache_directory.join("embed");
    let directory = if fs::create_dir_all(&directory).is_ok() { directory } else { std::env::temp_dir() };
    let extension = Path::new(name).extension().and_then(|extension| extension.to_str()).unwrap_or_default();
    let file = directory.join(format!("kicad_embedded_{hash}.{extension}"));
    if file.is_file() && fs::File::open(&file).is_ok() {
        return Some(file);
    }
    fs::write(&file, data).ok()?;
    Some(file)
}

pub fn update_font_files<'a>(fonts: impl Iterator<Item = (&'a str, &'a str, &'a str)>, cache_directory: &Path) -> Vec<PathBuf> {
    fonts
        .filter_map(|(name, compressed_encoded_data, stored_hash)| {
            let (data, hash) = decompress_and_decode(compressed_encoded_data, stored_hash, false)?;
            temporary_file_name(cache_directory, name, &data, &hash)
        })
        .collect()
}

pub fn register_font_files<'a>(fonts: impl Iterator<Item = (&'a str, &'a str, &'a str)>) {
    let Some(cache_directory) = user_cache_path() else { return };
    add_font_files(&update_font_files(fonts, &cache_directory));
}

fn base64_encode(data: &[u8]) -> String {
    crate::project::drawing_sheet::base64::encode(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_font_file_is_written_to_the_embed_folder_under_its_hash() {
        let directory = crate::test_ref::scratch("embedded-fonts");
        let data: Vec<u8> = (0..5000u32).map(|index| (index * 7 % 251) as u8).collect();
        let (encoded, hash) = compress_and_encode(&data);
        assert_eq!(decompress_and_decode(&encoded, &hash, false), Some((data.clone(), hash.clone())));
        assert_eq!(decompress_and_decode(&encoded, "0123456789abcdef0123456789abcdef", false), None);
        assert_eq!(decompress_and_decode(&encoded, "", false), None);
        assert_eq!(decompress_and_decode(&encoded, "", true), Some((data.clone(), hash.clone())));
        let files = update_font_files([("Face-Regular.otf", encoded.as_str(), hash.as_str())].into_iter(), &directory);
        assert_eq!(files, vec![directory.join("embed").join(format!("kicad_embedded_{hash}.otf"))]);
        assert_eq!(fs::read(&files[0]).expect("the cache file exists"), data);
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn data_of_every_kind_compresses_and_decompresses_to_itself() {
        let repeated: Vec<u8> = "Hello, World!".repeat(100_000).into_bytes();
        let sequential: Vec<u8> = (0..100_000u32).map(|index| (index % 256) as u8).collect();
        let mut state = 12345u32;
        let noise: Vec<u8> = (0..100_000).map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 24) as u8
        }).collect();
        for data in [b"Hello, World!".to_vec(), repeated, sequential, noise] {
            let (encoded, hash) = compress_and_encode(&data);
            assert_eq!(decompress_and_decode(&encoded, &hash, false), Some((data, hash)));
        }
    }
}
