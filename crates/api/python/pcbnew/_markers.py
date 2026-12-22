import json
import os

from . import _constants as C
from ._geometry import VECTOR2I
from ._layers import canonical_layer_name, layer_id_from_canonical_name

NIL = "00000000-0000-0000-0000-000000000000"
SCALING_FACTOR = 162500
MARKER_DRC, MARKER_RATSNEST, MARKER_PARITY, MARKER_DRAWING_SHEET = 2, 3, 4, 5

SETTINGS_KEYS = (
    "unconnected_items shorting_items items_not_allowed text_on_edge_cuts clearance creepage tracks_crossing copper_edge_clearance zones_intersect isolated_copper "
    "starved_thermal via_dangling track_dangling hole_clearance hole_to_hole holes_co_located connection_width track_width track_angle track_segment_length annular_width "
    "drill_out_of_range via_diameter padstack padstack_invalid microvia_drill_out_of_range courtyards_overlap missing_courtyard malformed_courtyard pth_inside_courtyard "
    "npth_inside_courtyard item_on_disabled_layer invalid_outline duplicate_footprints missing_footprint extra_footprint net_conflict footprint_symbol_mismatch "
    "footprint_filters_mismatch footprint_symbol_field_mismatch lib_footprint_issues lib_footprint_mismatch unresolved_variable assertion_failure generic_warning generic_error "
    "copper_sliver solder_mask_bridge silk_over_copper silk_edge_clearance silk_overlap text_height text_thickness length_out_of_range skew_out_of_range too_many_vias "
    "diff_pair_gap_out_of_range diff_pair_uncoupled_length_too_long footprint footprint_type_mismatch through_hole_pad_without_hole mirrored_text_on_front_layer "
    "nonmirrored_text_on_back_layer missing_tuning_profile tuning_profile_track_geometries track_on_post_machined_layer track_not_centered_on_via"
).split()
PARITY_KEYS = {"missing_footprint", "duplicate_footprints", "extra_footprint", "net_conflict", "footprint_symbol_mismatch", "footprint_symbol_field_mismatch", "footprint_filters_mismatch"}
SINGLE_ID_KEYS = {"copper_sliver", "generic_warning", "generic_error"}


def project_exclusions(board):
    session = board._session
    if session is None or not session.filename:
        return [], {}
    path = os.path.splitext(session.filename)[0] + ".kicad_pro"
    try:
        with open(path, encoding="utf-8") as handle:
            settings = json.load(handle).get("board", {}).get("design_settings", {})
    except (OSError, ValueError):
        return [], {}
    exclusions, comments = [], dict(settings.get("drc_exclusion_comments", {}))
    for entry in settings.get("drc_exclusions", []):
        serialized, comment = (*entry, "", "")[:2] if isinstance(entry, list) else (entry, None)
        if not isinstance(serialized, str):
            continue
        exclusions.append(serialized)
        if isinstance(comment, str):
            comments[serialized] = comment
    return exclusions, comments


def marker_layer(name):
    layer = layer_id_from_canonical_name(name) if name else C.UNDEFINED_LAYER
    return C.F_Cu if layer == C.UNDEFINED_LAYER else layer


def deserialize(data):
    props = data.split("|")
    key = props[0]
    if key not in SETTINGS_KEYS or len(props) < 3:
        return None
    try:
        position = VECTOR2I(int(props[1]), int(props[2]))
    except ValueError:
        return None

    def field(index):
        return props[index] if index < len(props) else ""

    layer = C.F_Cu
    if key in SINGLE_ID_KEYS:
        ids = [field(3)]
        layer = marker_layer(field(4))
    elif key == "unconnected_items":
        ids = [field(3), field(4)] if len(props) < 6 else [field(5), field(6)]
    elif key == "starved_thermal":
        ids = [field(3), field(4)]
        if len(props) == 6:
            layer = marker_layer(field(5))
    elif key == "unresolved_variable" and field(3) == "" and field(4) == "":
        ids = []
        layer = C.LAYER_DRAWINGSHEET
    else:
        ids = [field(3), field(4)]
    return key, position, layer, ids


def resolve_exclusions(board):
    from ._containers import PCB_MARKER

    exclusions, comments = project_exclusions(board)
    markers, kept, kept_comments = [], [], {}
    for serialized in sorted(set(exclusions)):
        parsed = deserialize(serialized)
        if parsed is None:
            continue
        key, position, layer, ids = parsed
        if any(identity not in ("", NIL) and board.ResolveItem(_kiid(identity), True) is None for identity in ids):
            continue
        marker = PCB_MARKER._from_exclusion(board, key, position, layer, ids)
        marker.SetExcluded(True, comments.get(serialized, ""))
        markers.append(marker)
        kept.append(serialized)
        kept_comments[serialized] = comments.get(serialized, "")
    return markers, kept, kept_comments


def _kiid(text):
    from ._kiid import KIID

    return KIID(text)


def marker_kind(key, layer):
    if layer == C.LAYER_DRAWINGSHEET:
        return MARKER_DRAWING_SHEET
    if key == "unconnected_items":
        return MARKER_RATSNEST
    return MARKER_PARITY if key in PARITY_KEYS else MARKER_DRC


def serialize(marker):
    state = marker._marker_state()
    key, ids = state["key"], state["ids"]
    position = state["position"]
    layer = marker.GetLayer()
    main = ids[0] if ids else NIL
    aux = ids[1] if len(ids) > 1 else NIL
    main, aux = main or NIL, aux or NIL
    if key in SINGLE_ID_KEYS:
        return f"{key}|{position.x}|{position.y}|{main}|{canonical_layer_name(layer)}"
    if key == "unconnected_items":
        shown = C.F_Cu if layer == C.UNDEFINED_LAYER else layer
        return f"{key}|{position.x}|{position.y}|{canonical_layer_name(shown)}|{state['type']}|{main}|{aux}"
    if key == "starved_thermal":
        return f"{key}|{position.x}|{position.y}|{main}|{aux}|{canonical_layer_name(layer)}"
    if key == "unresolved_variable" and state["type"] == MARKER_DRAWING_SHEET:
        return f"{key}|{position.x}|{position.y}||"
    return f"{key}|{position.x}|{position.y}|{main}|{aux}"
