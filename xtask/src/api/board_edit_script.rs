use std::sync::{Arc, Mutex};

use kelvin_api::kiapi::board::commands as bc;
use kelvin_api::kiapi::common::commands as cmd;
use kelvin_api::kiapi::common::types as ct;
use kelvin_api::kiapi::common::ApiStatusCode;
use kelvin_api::nng::RequestClient;
use kelvin_api::server::ApiServer;
use kelvin_api::board::BoardCtx;
use kelvin_api::pcb::ItemRef;
use kelvin_engine::drawing_sheet::TitleBlock;
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::layer::{B_CU, F_CU};
use kelvin_engine::pcb::track::BoardTrack;

use super::common_script::{other_board, pcb_document};
use super::{error, ok, request, with_server, Snapshot, Tally};

pub(super) fn info(block: &TitleBlock) -> ct::TitleBlockInfo {
    let [comment1, comment2, comment3, comment4, comment5, comment6, comment7, comment8, comment9] = block.comments.clone();
    ct::TitleBlockInfo {
        title: block.title.clone(),
        date: block.date.clone(),
        revision: block.revision.clone(),
        company: block.company.clone(),
        comment1,
        comment2,
        comment3,
        comment4,
        comment5,
        comment6,
        comment7,
        comment8,
        comment9,
    }
}

fn origins(shared: &Arc<Mutex<Option<ApiServer>>>) -> (V2, V2, TitleBlock) {
    with_server(shared, |api| {
        let (_, board) = api.engine.design().board.as_ref().expect("the server holds a board");
        (board.design.grid_origin, board.design.aux_origin, board.title_block.clone())
    })
}

pub fn run(tally: &mut Tally, client: &mut RequestClient, shared: &Arc<Mutex<Option<ApiServer>>>, name: &str, snapshot: &Snapshot, token: &str) {
    let mut send = |label: &str, bytes: Vec<u8>, expected| {
        let got = client.request(&bytes).unwrap_or_else(|e| panic!("{name}: {label}: {e}"));
        tally.response(name, label, &got, &expected);
    };
    let document = pcb_document(snapshot);
    let (grid, drill, block) = origins(shared);
    let other = other_board(&document);
    let missing_document = "the requested document other.kicad_pcb is not open";

    let wanted = TitleBlock {
        title: "Gate title \u{e9}".to_string(),
        date: "2026-11-20".to_string(),
        revision: "R9".to_string(),
        company: "Gate & Co".to_string(),
        comments: std::array::from_fn(|index| if index == 4 { String::new() } else { format!("comment {}", index + 1) }),
    };
    let set = |block: &TitleBlock| cmd::SetTitleBlockInfo { document: Some(document.clone()), title_block: Some(info(block)) };
    send("SetTitleBlockInfo", request(token, &set(&wanted)), ok(token, &()));
    let now = origins(shared).2;
    let mut checks = vec![("SetTitleBlockInfo (stored)", now == wanted, format!("stored {now:?}, expected {wanted:?}"))];
    send("GetTitleBlockInfo (after set)", request(token, &cmd::GetTitleBlockInfo { document: Some(document.clone()) }), ok(token, &info(&wanted)));
    send(
        "SetTitleBlockInfo (no title block)",
        request(token, &cmd::SetTitleBlockInfo { document: Some(document.clone()), title_block: None }),
        error(token, ApiStatusCode::AsBadRequest, "SetTitleBlockInfo requires title_block"),
    );
    send(
        "SetTitleBlockInfo (other board)",
        request(token, &cmd::SetTitleBlockInfo { document: Some(other.clone()), title_block: Some(info(&wanted)) }),
        error(token, ApiStatusCode::AsBadRequest, missing_document),
    );
    send("SetTitleBlockInfo (restore)", request(token, &set(&block)), ok(token, &()));
    let now = origins(shared).2;
    checks.push(("SetTitleBlockInfo (restored)", now == block, format!("stored {now:?}, expected {block:?}")));

    let point = |x: i64, y: i64| Some(ct::Vector2 { x_nm: x, y_nm: y });
    let set_origin = |kind: bc::BoardOriginType, origin: Option<ct::Vector2>| bc::SetBoardOrigin { board: Some(document.clone()), r#type: kind as i32, origin };
    let get_origin = |kind: bc::BoardOriginType| bc::GetBoardOrigin { board: Some(document.clone()), r#type: kind as i32 };
    send("SetBoardOrigin (grid)", request(token, &set_origin(bc::BoardOriginType::BotGrid, point(1_234_567, -7_654_321))), ok(token, &()));
    send("GetBoardOrigin (grid, after set)", request(token, &get_origin(bc::BoardOriginType::BotGrid)), ok(token, &ct::Vector2 { x_nm: 1_234_567, y_nm: -7_654_321 }));
    send("SetBoardOrigin (drill)", request(token, &set_origin(bc::BoardOriginType::BotDrill, point(-2_000_000, 3_000_000))), ok(token, &()));
    send("GetBoardOrigin (drill, after set)", request(token, &get_origin(bc::BoardOriginType::BotDrill)), ok(token, &ct::Vector2 { x_nm: -2_000_000, y_nm: 3_000_000 }));
    let now = origins(shared);
    checks.push(("SetBoardOrigin (stored)", now.0 == V2::new(1_234_567, -7_654_321) && now.1 == V2::new(-2_000_000, 3_000_000), format!("grid {:?}, drill {:?}", now.0, now.1)));
    send(
        "SetBoardOrigin (unknown type)",
        request(token, &set_origin(bc::BoardOriginType::BotUnknown, point(1, 1))),
        error(token, ApiStatusCode::AsBadRequest, "Unexpected origin type"),
    );
    send(
        "SetBoardOrigin (other board)",
        request(token, &bc::SetBoardOrigin { board: Some(other.clone()), r#type: bc::BoardOriginType::BotGrid as i32, origin: point(1, 1) }),
        error(token, ApiStatusCode::AsBadRequest, missing_document),
    );
    send("SetBoardOrigin (restore grid)", request(token, &set_origin(bc::BoardOriginType::BotGrid, point(grid.x as i64, grid.y as i64))), ok(token, &()));
    send("SetBoardOrigin (restore drill)", request(token, &set_origin(bc::BoardOriginType::BotDrill, point(drill.x as i64, drill.y as i64))), ok(token, &()));
    let now = origins(shared);
    checks.push(("SetBoardOrigin (restored)", now.0 == grid && now.1 == drill, format!("grid {:?}, drill {:?}", now.0, now.1)));
    for (label, passed, detail) in checks {
        tally.check(name, label, passed, || detail);
    }
}

pub fn run_flip(tally: &mut Tally, client: &mut RequestClient, shared: &Arc<Mutex<Option<ApiServer>>>, name: &str, snapshot: &Snapshot, token: &str) {
    let mut send = |label: &str, bytes: Vec<u8>, expected| {
        let got = client.request(&bytes).unwrap_or_else(|e| panic!("{name}: {label}: {e}"));
        tally.response(name, label, &got, &expected);
    };
    let document = pcb_document(snapshot);
    let other = other_board(&document);
    let checks = flip_items(&mut send, shared, &document, &other, token);
    for (label, passed, detail) in checks {
        tally.check(name, label, passed, || detail);
    }
}

fn flip_items(
    send: &mut impl FnMut(&str, Vec<u8>, kelvin_api::kiapi::common::ApiResponse),
    shared: &Arc<Mutex<Option<ApiServer>>>,
    document: &ct::DocumentSpecifier,
    other: &ct::DocumentSpecifier,
    token: &str,
) -> Vec<(&'static str, bool, String)> {
    let live = || with_server(shared, |api| api.engine.design().board.clone().expect("a board").1);
    let board_uuid = with_server(shared, |api| api.board_uuid().expect("a board has a handler"));
    let header = Some(ct::ItemHeader { document: Some(document.clone()), container: None, field_mask: None });
    let board = live();
    let mut seen = std::collections::BTreeSet::new();
    let mut shared_ids = std::collections::BTreeSet::new();
    for track in &board.tracks {
        if !seen.insert(track.uuid()) {
            shared_ids.insert(track.uuid());
        }
    }
    let segments: Vec<kelvin_engine::pcb::track::Track> = board
        .tracks
        .iter()
        .filter_map(|track| match track {
            BoardTrack::Track(segment) if segment.mid.is_none() && (segment.layer == F_CU || segment.layer == B_CU) && !shared_ids.contains(&segment.uuid) => {
                Some(segment.clone())
            }
            _ => None,
        })
        .take(5)
        .collect();
    let opposite = |layer| if layer == F_CU { B_CU } else { F_CU };
    let same_but_net = |a: &BoardTrack, b: &BoardTrack| match (a, b) {
        (BoardTrack::Track(a), BoardTrack::Track(b)) => kelvin_engine::pcb::track::Track { net: b.net, ..a.clone() } == *b,
        _ => false,
    };
    let result = |track: &kelvin_engine::pcb::track::Track, ctx: &BoardCtx| bc::FlipItemsResponse {
        header: header.clone(),
        status: ct::ItemRequestStatus::IrsOk as i32,
        flipped_items: vec![bc::ItemFlipResult {
            status: Some(cmd::ItemStatus { code: cmd::ItemStatusCode::IscOk as i32, error_message: String::new() }),
            item: Some(ItemRef::Track(&BoardTrack::Track(track.clone())).pack(ctx)),
        }],
    };
    let mut checks = Vec::new();
    for original in &segments {
        for (direction, label) in [(bc::BoardFlipDirection::BfdTopBottom, "top to bottom"), (bc::BoardFlipDirection::BfdLeftRight, "left to right"), (bc::BoardFlipDirection::BfdUnknown, "unspecified")] {
            let board = live();
            let Some(BoardTrack::Track(before)) = board.tracks.iter().find(|track| track.uuid() == original.uuid).cloned() else { continue };
            let ctx = BoardCtx::new(&board, board_uuid);
            let mut flipped = before.clone();
            if direction == bc::BoardFlipDirection::BfdLeftRight {
                flipped.end.x = 2 * before.start.x - before.end.x;
            } else {
                flipped.end.y = 2 * before.start.y - before.end.y;
            }
            flipped.layer = opposite(before.layer);
            let flip = bc::FlipItems { header: header.clone(), items: vec![ct::Kiid { value: before.uuid.to_string() }], direction: direction as i32 };
            send(&format!("FlipItems ({label})"), request(token, &flip), ok(token, &result(&flipped, &ctx)));
            let board = live();
            let stored = board.tracks.iter().find(|track| track.uuid() == before.uuid).cloned().expect("the flipped track stays");
            checks.push(("FlipItems (stored track)", same_but_net(&BoardTrack::Track(flipped.clone()), &stored), format!("stored {stored:?}, expected {flipped:?}")));
            let BoardTrack::Track(stored_segment) = stored else { continue };
            let ctx = BoardCtx::new(&board, board_uuid);
            let mut back = stored_segment.clone();
            back.layer = before.layer;
            if direction == bc::BoardFlipDirection::BfdLeftRight {
                back.end.x = before.end.x;
            } else {
                back.end.y = before.end.y;
            }
            send("FlipItems (back)", request(token, &flip), ok(token, &result(&back, &ctx)));
            let restored = live().tracks.iter().find(|track| track.uuid() == before.uuid).cloned().expect("the flipped track stays");
            checks.push(("FlipItems (restored track)", same_but_net(&BoardTrack::Track(before.clone()), &restored), format!("stored {restored:?}, expected {before:?}")));
        }
    }
    let children = super::flip_children_script::run(send, shared, &header, token, board_uuid);
    eprintln!("flip children: {} checks ({})", children.len(), children.iter().map(|(label, ..)| *label).collect::<Vec<_>>().join(", "));
    checks.extend(children);
    if let Some(original) = segments.first() {
        let board = live();
        let Some(BoardTrack::Track(before)) = board.tracks.iter().find(|track| track.uuid() == original.uuid).cloned() else { return checks };
        let ctx = BoardCtx::new(&board, board_uuid);
        let (dx, dy) = (1_234_567, -765_431);
        let mut moved = before.clone();
        moved.start = V2 { x: before.start.x + dx, y: before.start.y + dy };
        moved.end = V2 { x: before.end.x + dx, y: before.end.y + dy };
        let shift = bc::KelvinMoveItems {
            header: header.clone(),
            items: vec![ct::Kiid { value: before.uuid.to_string() }],
            delta: Some(ct::Vector2 { x_nm: i64::from(dx), y_nm: i64::from(dy) }),
        };
        let expected = bc::KelvinMoveItemsResponse {
            header: header.clone(),
            status: ct::ItemRequestStatus::IrsOk as i32,
            moved_items: vec![bc::KelvinItemMoveResult {
                status: Some(cmd::ItemStatus { code: cmd::ItemStatusCode::IscOk as i32, error_message: String::new() }),
                item: Some(ItemRef::Track(&BoardTrack::Track(moved.clone())).pack(&ctx)),
            }],
        };
        send("KelvinMoveItems (track)", request(token, &shift), ok(token, &expected));
        let stored = live().tracks.iter().find(|track| track.uuid() == before.uuid).cloned().expect("the moved track stays");
        checks.push(("KelvinMoveItems (stored track)", same_but_net(&BoardTrack::Track(moved.clone()), &stored), format!("stored {stored:?}, expected {moved:?}")));
    }
    let missing = bc::FlipItems { header: header.clone(), items: vec![ct::Kiid { value: Kiid::random().to_string() }], direction: 0 };
    let nonexistent = |id: &str| bc::FlipItemsResponse {
        header: header.clone(),
        status: ct::ItemRequestStatus::IrsOk as i32,
        flipped_items: vec![bc::ItemFlipResult {
            status: Some(cmd::ItemStatus { code: cmd::ItemStatusCode::IscNonexistent as i32, error_message: format!("an item with UUID {id} does not exist") }),
            item: None,
        }],
    };
    send("FlipItems (unknown id)", request(token, &missing), ok(token, &nonexistent(&missing.items[0].value)));
    let elsewhere = bc::FlipItems { header: Some(ct::ItemHeader { document: Some(other.clone()), container: None, field_mask: None }), ..missing };
    send("FlipItems (other board)", request(token, &elsewhere), error(token, ApiStatusCode::AsUnhandled, "no handler available for request of type kiapi.board.commands.FlipItems"));
    checks
}
