// Port of KiCad 10.0.8 api/CMakeLists.txt: the message code from the schema in proto/.

const PROTOS: &[&str] = &[
    "backplane/apply_routing.proto",
    "backplane/capabilities.proto",
    "backplane/coedit.proto",
    "backplane/embed.proto",
    "backplane/footprint_library.proto",
    "backplane/lifecycle.proto",
    "backplane/match_lengths.proto",
    "backplane/multiboard.proto",
    "backplane/openems.proto",
    "backplane/optimize_tracks.proto",
    "backplane/plan.proto",
    "backplane/sim.proto",
    "backplane/sketch_route.proto",
    "common/envelope.proto",
    "common/types/base_types.proto",
    "common/types/embedded_files.proto",
    "common/types/enums.proto",
    "common/types/library_types.proto",
    "common/types/project_settings.proto",
    "common/types/variants.proto",
    "common/commands/base_commands.proto",
    "common/commands/editor_commands.proto",
    "common/commands/library_commands.proto",
    "common/commands/project_commands.proto",
    "common/commands/variant_commands.proto",
    "board/board.proto",
    "board/board_commands.proto",
    "board/board_rules.proto",
    "board/board_types.proto",
    "schematic/schematic_types.proto",
    "schematic/schematic_commands.proto",
];

fn main() {
    drop_the_pdb_of_debug_builds();
    println!("cargo:rerun-if-changed=../../build/drop_pdb.rs");
    println!("cargo:rerun-if-changed=proto");
    let files = protox::compile(PROTOS, ["proto"]).expect("the API schema compiles");
    let out = std::path::Path::new(&std::env::var_os("OUT_DIR").expect("cargo names the folder")).join("schema.bin");
    std::fs::write(out, prost::Message::encode_to_vec(&files)).expect("the schema is written");
    prost_build::Config::new()
        .enable_type_names()
        .type_name_domain(["."], "type.googleapis.com")
        .btree_map(["."])
        .compile_fds(files)
        .expect("the message code generates");
}

include!("../../build/drop_pdb.rs");
