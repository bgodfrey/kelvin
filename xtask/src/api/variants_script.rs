use std::sync::{Arc, Mutex};

use kelvin_api::kiapi::common::commands as cmd;
use kelvin_api::kiapi::common::types as ct;
use kelvin_api::kiapi::common::{ApiResponse, ApiStatusCode};
use kelvin_api::nng::RequestClient;
use kelvin_api::server::ApiServer;

use super::common_script::{other_board, pcb_document};
use super::{error, ok, request, with_server, Snapshot, Tally};

const DEFAULT_NAME: &str = "< Default >";

pub fn run(tally: &mut Tally, client: &mut RequestClient, shared: &Arc<Mutex<Option<ApiServer>>>, name: &str, snapshot: &Snapshot, token: &str) {
    let mut send = |label: &str, bytes: Vec<u8>, expected: ApiResponse| {
        let got = client.request(&bytes).unwrap_or_else(|e| panic!("{name}: {label}: {e}"));
        tally.response(name, label, &got, &expected);
    };
    let document = pcb_document(snapshot);
    let other = other_board(&document);
    let original: Vec<(String, String)> = with_server(shared, |api| {
        api.engine.design().board.as_ref().expect("a board").1.variants.iter().map(|variant| (variant.name.clone(), variant.description.clone())).collect()
    });
    variants(&mut send, &document, &other, token, original);
}

fn variants(send: &mut impl FnMut(&str, Vec<u8>, ApiResponse), document: &ct::DocumentSpecifier, other: &ct::DocumentSpecifier, token: &str, original: Vec<(String, String)>) {
    let mut list = original.clone();
    let listed = |list: &[(String, String)]| cmd::VariantsResponse {
        document: Some(document.clone()),
        variants: list.iter().map(|(name, description)| ct::DesignVariant { name: name.clone(), description: description.clone() }).collect(),
    };
    let current = |name: Option<&str>| cmd::CurrentVariantResponse { name: name.map(str::to_string) };
    let invalid = |name: &str| error(token, ApiStatusCode::AsBadRequest, &format!("'{name}' is not a valid variant name"));
    let missing = |name: &str| error(token, ApiStatusCode::AsBadRequest, &format!("no variant named '{name}' exists"));
    let exists = |name: &str| error(token, ApiStatusCode::AsBadRequest, &format!("a variant named '{name}' already exists"));
    let elsewhere = error(token, ApiStatusCode::AsBadRequest, "the requested document other.kicad_pcb is not open");
    let get = || request(token, &cmd::GetVariants { document: Some(document.clone()) });
    let get_current = || request(token, &cmd::GetCurrentVariant { document: Some(document.clone()) });
    let add = |name: &str, description: Option<&str>| request(token, &cmd::AddVariant { document: Some(document.clone()), name: name.to_string(), description: description.map(str::to_string) });
    let set_current = |name: Option<&str>| request(token, &cmd::SetCurrentVariant { document: Some(document.clone()), name: name.map(str::to_string) });
    let describe = |name: &str, description: &str| request(token, &cmd::SetVariantDescription { document: Some(document.clone()), name: name.to_string(), description: description.to_string() });
    let copy = |from: &str, to: &str, description: Option<&str>| {
        request(token, &cmd::CopyVariant { document: Some(document.clone()), old_name: from.to_string(), new_name: to.to_string(), new_description: description.map(str::to_string) })
    };
    let rename = |from: &str, to: &str| request(token, &cmd::RenameVariant { document: Some(document.clone()), old_name: from.to_string(), new_name: to.to_string() });
    let delete = |name: &str| request(token, &cmd::DeleteVariant { document: Some(document.clone()), name: name.to_string() });

    send("GetCurrentVariant (none)", get_current(), ok(token, &current(None)));
    send("AddVariant (other board)", request(token, &cmd::AddVariant { document: Some(other.clone()), name: "x".to_string(), description: None }), elsewhere.clone());
    send("SetCurrentVariant (other board)", request(token, &cmd::SetCurrentVariant { document: Some(other.clone()), name: None }), elsewhere);

    send("AddVariant (empty name)", add("", None), invalid(""));
    send("AddVariant (the default name)", add("< default >", None), invalid("< default >"));
    send("AddVariant", add("ApiVariantA", Some("first")), ok(token, &()));
    list.push(("ApiVariantA".to_string(), "first".to_string()));
    send("GetVariants (added)", get(), ok(token, &listed(&list)));
    send("GetCurrentVariant (add leaves it)", get_current(), ok(token, &current(None)));
    send("AddVariant (same name, other case)", add("apivarianta", None), exists("apivarianta"));

    send("SetVariantDescription", describe("apivarianta", "  second "), ok(token, &()));
    list.last_mut().expect("a variant").1 = "  second ".to_string();
    send("GetVariants (described)", get(), ok(token, &listed(&list)));
    send("SetVariantDescription (missing)", describe("ApiMissing", "x"), missing("ApiMissing"));
    send("SetVariantDescription (default name)", describe(DEFAULT_NAME, "x"), missing(DEFAULT_NAME));
    send("SetVariantDescription (empty name)", describe("", "x"), missing(""));
    send("SetVariantDescription (cleared)", describe("ApiVariantA", ""), ok(token, &()));
    list.last_mut().expect("a variant").1 = String::new();
    send("GetVariants (cleared)", get(), ok(token, &listed(&list)));

    send("SetCurrentVariant (other case)", set_current(Some("apivarianta")), ok(token, &()));
    send("GetCurrentVariant", get_current(), ok(token, &current(Some("ApiVariantA"))));
    send("SetCurrentVariant (missing)", set_current(Some("ApiMissing")), missing("ApiMissing"));
    send("SetCurrentVariant (default name)", set_current(Some(DEFAULT_NAME)), missing(DEFAULT_NAME));
    send("GetCurrentVariant (kept)", get_current(), ok(token, &current(Some("ApiVariantA"))));
    send("SetCurrentVariant (no name)", set_current(None), ok(token, &()));
    send("GetCurrentVariant (cleared)", get_current(), ok(token, &current(None)));

    send("CopyVariant (default name, source)", copy(DEFAULT_NAME, "ApiVariantB", None), invalid(DEFAULT_NAME));
    send("CopyVariant (empty target)", copy("ApiVariantA", "", None), invalid(""));
    send("CopyVariant (missing source)", copy("ApiMissing", "ApiVariantB", None), missing("ApiMissing"));
    send("CopyVariant (target exists)", copy("ApiVariantA", "APIVARIANTA", None), exists("APIVARIANTA"));
    send("CopyVariant", copy("apivarianta", "ApiVariantB", Some(" copy ")), ok(token, &()));
    list.push(("ApiVariantB".to_string(), " copy ".to_string()));
    send("GetVariants (copied)", get(), ok(token, &listed(&list)));
    send("CopyVariant (description of the source)", copy("ApiVariantB", "ApiVariantC", None), ok(token, &()));
    list.push(("ApiVariantC".to_string(), " copy ".to_string()));
    send("GetVariants (copied again)", get(), ok(token, &listed(&list)));

    send("RenameVariant (default name, old)", rename(DEFAULT_NAME, "ApiVariantD"), invalid(DEFAULT_NAME));
    send("RenameVariant (empty new name)", rename("ApiVariantB", ""), invalid(""));
    send("RenameVariant (missing)", rename("ApiMissing", "ApiVariantD"), missing("ApiMissing"));
    send("RenameVariant (new name exists)", rename("ApiVariantB", "apivariantc"), exists("apivariantc"));
    send("SetCurrentVariant (before the rename)", set_current(Some("ApiVariantB")), ok(token, &()));
    send("RenameVariant (spaces are kept)", rename("apivariantb", " ApiVariantD "), ok(token, &()));
    let at = list.iter().position(|(name, _)| name == "ApiVariantB").expect("a variant");
    list[at].0 = " ApiVariantD ".to_string();
    send("GetVariants (renamed)", get(), ok(token, &listed(&list)));
    send("GetCurrentVariant (renamed)", get_current(), ok(token, &current(Some(" ApiVariantD "))));

    send("DeleteVariant (default name)", delete(DEFAULT_NAME), invalid(DEFAULT_NAME));
    send("DeleteVariant (missing)", delete("ApiMissing"), missing("ApiMissing"));
    send("DeleteVariant (the current one)", delete(" apivariantd "), ok(token, &()));
    list.remove(at);
    send("GetVariants (deleted)", get(), ok(token, &listed(&list)));
    send("GetCurrentVariant (deleted)", get_current(), ok(token, &current(None)));
    send("DeleteVariant (C)", delete("ApiVariantC"), ok(token, &()));
    send("DeleteVariant (A)", delete("ApiVariantA"), ok(token, &()));
    send("GetVariants (back to the file)", get(), ok(token, &listed(&original)));
}
