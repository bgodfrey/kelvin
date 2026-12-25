use std::sync::{Arc, Mutex};

use kelvin_api::kiapi::board::commands as bc;
use kelvin_api::kiapi::common::types as ct;
use kelvin_api::kiapi::common::{ApiResponse, ApiStatusCode};
use kelvin_api::nng::RequestClient;
use kelvin_api::server::ApiServer;
use kelvin_engine::import::common::embedded_files::compress_and_encode;
use kelvin_engine::pcb::embedded::EmbeddedFileType;
use kelvin_engine::project::backup::sha256_hex;
use kelvin_engine::sch::connectivity::graph::wx_cmp;

use super::common_script::{other_board, pcb_document};
use super::{error, ok, request, with_server, Snapshot, Tally};

const FAILED: &str = "embedded file validation failed";

fn file(name: &str, kind: ct::EmbeddedFileType, data: &str, hash: &str) -> ct::EmbeddedFile {
    ct::EmbeddedFile { name: name.to_string(), r#type: kind as i32, data: data.as_bytes().to_vec(), data_hash: hash.to_string() }
}

fn listed(mut files: Vec<ct::EmbeddedFile>) -> ct::EmbeddedFiles {
    files.sort_by(|a, b| wx_cmp(&a.name, &b.name));
    ct::EmbeddedFiles { files }
}

fn merged(base: &[ct::EmbeddedFile], added: &[ct::EmbeddedFile]) -> ct::EmbeddedFiles {
    let mut files = base.to_vec();
    for new in added {
        if !files.iter().any(|old| old.name == new.name) {
            files.push(new.clone());
        }
    }
    listed(files)
}

fn proto_type(kind: EmbeddedFileType) -> ct::EmbeddedFileType {
    match kind {
        EmbeddedFileType::Datasheet => ct::EmbeddedFileType::EftDatasheet,
        EmbeddedFileType::Font => ct::EmbeddedFileType::EftFont,
        EmbeddedFileType::Model => ct::EmbeddedFileType::EftModel,
        EmbeddedFileType::Worksheet => ct::EmbeddedFileType::EftWorksheet,
        EmbeddedFileType::Other => ct::EmbeddedFileType::EftOther,
    }
}

pub fn run(tally: &mut Tally, client: &mut RequestClient, shared: &Arc<Mutex<Option<ApiServer>>>, name: &str, snapshot: &Snapshot, token: &str) {
    let mut send = |label: &str, bytes: Vec<u8>, expected: ApiResponse| {
        let got = client.request(&bytes).unwrap_or_else(|e| panic!("{name}: {label}: {e}"));
        tally.response(name, label, &got, &expected);
    };
    let document = pcb_document(snapshot);
    let other = other_board(&document);
    let original: Vec<ct::EmbeddedFile> = with_server(shared, |api| {
        let board = &api.engine.design().board.as_ref().expect("a board").1;
        board
            .embedded_files
            .values()
            .filter(|stored| !stored.compressed_encoded_data.is_empty())
            .map(|stored| file(&stored.name, proto_type(stored.file_type), &stored.compressed_encoded_data, &stored.data_hash))
            .collect()
    });
    let sha_hashes = original.iter().any(|stored| stored.data_hash.len() == 64);

    let get = || request(token, &bc::GetEmbeddedFiles { board: Some(document.clone()) });
    let add = |files: Vec<ct::EmbeddedFile>| request(token, &bc::AddEmbeddedFiles { board: Some(document.clone()), files: Some(ct::EmbeddedFiles { files }) });
    let set = |files: Vec<ct::EmbeddedFile>| request(token, &bc::SetEmbeddedFiles { board: Some(document.clone()), files: Some(ct::EmbeddedFiles { files }) });
    let failed = error(token, ApiStatusCode::AsBadRequest, FAILED);
    let elsewhere = error(token, ApiStatusCode::AsBadRequest, "the requested document other.kicad_pcb is not open");

    let (text_a, text_b) = ("embedded text of the api gate", "a second embedded text, with another size");
    let (data_a, hash_a) = compress_and_encode(text_a.as_bytes());
    let (data_b, hash_b) = compress_and_encode(text_b.as_bytes());
    let a = file("api_gate_a.txt", ct::EmbeddedFileType::EftOther, &data_a, &hash_a);
    let b = file("api_gate_b.pdf", ct::EmbeddedFileType::EftDatasheet, &data_b, &hash_b);
    let a_empty_hash = ct::EmbeddedFile { data_hash: String::new(), ..a.clone() };
    let b_sha = ct::EmbeddedFile { data_hash: sha256_hex(text_b.as_bytes()), ..b.clone() };
    let a_wrong_hash = ct::EmbeddedFile { data_hash: hash_b.clone(), ..a.clone() };
    let a_not_base64 = ct::EmbeddedFile { data: b"not base64 !!".to_vec(), ..a.clone() };
    let a_not_zstd = ct::EmbeddedFile { data: b"AAAAAAAA".to_vec(), ..a.clone() };
    let a_not_text = ct::EmbeddedFile { data: vec![0xff, 0xfe], ..a.clone() };
    let a_empty_data = ct::EmbeddedFile { data: Vec::new(), ..a.clone() };
    let a_other_data = ct::EmbeddedFile { data: data_b.clone().into_bytes(), data_hash: hash_b.clone(), ..a.clone() };

    send("GetEmbeddedFiles", get(), ok(token, &listed(original.clone())));
    send("GetEmbeddedFiles (other board)", request(token, &bc::GetEmbeddedFiles { board: Some(other.clone()) }), elsewhere.clone());
    send("AddEmbeddedFiles (other board)", request(token, &bc::AddEmbeddedFiles { board: Some(other.clone()), files: None }), elsewhere.clone());
    send("SetEmbeddedFiles (other board)", request(token, &bc::SetEmbeddedFiles { board: Some(other.clone()), files: None }), elsewhere);

    send("AddEmbeddedFiles (the files of the board again)", add(original.clone()), ok(token, &()));
    if !sha_hashes {
        send("GetEmbeddedFiles (after adding them again)", get(), ok(token, &listed(original.clone())));
    }

    send("AddEmbeddedFiles (wrong hash)", add(vec![a_wrong_hash.clone()]), failed.clone());
    send("AddEmbeddedFiles (not base64)", add(vec![a_not_base64]), failed.clone());
    send("AddEmbeddedFiles (not zstd)", add(vec![a_not_zstd.clone()]), failed.clone());
    send("AddEmbeddedFiles (not text)", add(vec![a_not_text]), failed.clone());
    send("AddEmbeddedFiles (no data)", add(vec![a_empty_data]), failed.clone());
    send("AddEmbeddedFiles (one bad file refuses all)", add(vec![a.clone(), a_wrong_hash]), failed.clone());
    if !sha_hashes {
        send("GetEmbeddedFiles (nothing added)", get(), ok(token, &listed(original.clone())));
    }

    send("AddEmbeddedFiles", add(vec![a.clone(), b.clone()]), ok(token, &()));
    let with_both = merged(&original, &[a.clone(), b.clone()]);
    if !sha_hashes {
        send("GetEmbeddedFiles (added)", get(), ok(token, &with_both));
    }
    send("AddEmbeddedFiles (names exist, first one stays)", add(vec![a_other_data.clone()]), ok(token, &()));
    if !sha_hashes {
        send("GetEmbeddedFiles (kept)", get(), ok(token, &with_both));
    }

    send("SetEmbeddedFiles (wrong data)", set(vec![a_not_zstd]), failed);
    if !sha_hashes {
        send("GetEmbeddedFiles (a refused set keeps the files)", get(), ok(token, &with_both));
    }
    send("SetEmbeddedFiles (empty hash, sha-256 hash)", set(vec![a_empty_hash, b_sha]), ok(token, &()));
    send("GetEmbeddedFiles (hashes filled in)", get(), ok(token, &listed(vec![a.clone(), b])));
    send("SetEmbeddedFiles (the same name twice, first one stays)", set(vec![a.clone(), a_other_data]), ok(token, &()));
    send("GetEmbeddedFiles (one file)", get(), ok(token, &listed(vec![a])));
    send("SetEmbeddedFiles (none)", set(Vec::new()), ok(token, &()));
    send("GetEmbeddedFiles (none)", get(), ok(token, &listed(Vec::new())));
    send("SetEmbeddedFiles (no files message)", request(token, &bc::SetEmbeddedFiles { board: Some(document.clone()), files: None }), ok(token, &()));

    send("SetEmbeddedFiles (back to the files of the board)", set(original.clone()), ok(token, &()));
    if !sha_hashes {
        send("GetEmbeddedFiles (restored)", get(), ok(token, &listed(original)));
    }
}
