import atexit
import contextlib
import os
import shutil
import subprocess
import tempfile
import threading

from kipy import KiCad
from kipy.proto.board import board_types_pb2
from kipy.proto.common.commands import base_commands_pb2, editor_commands_pb2
from kipy.proto.common.types import KiCadObjectType as KOT
from kipy.proto.common.types import base_types_pb2

from . import _host, _table_proto, _wire  # noqa: E402

ITEM_MESSAGES = {
    "kiapi.board.types.Track": board_types_pb2.Track,
    "kiapi.board.types.Arc": board_types_pb2.Arc,
    "kiapi.board.types.Via": board_types_pb2.Via,
    "kiapi.board.types.Pad": board_types_pb2.Pad,
    "kiapi.board.types.FootprintInstance": board_types_pb2.FootprintInstance,
    "kiapi.board.types.Field": board_types_pb2.Field,
    "kiapi.board.types.BoardGraphicShape": board_types_pb2.BoardGraphicShape,
    "kiapi.board.types.BoardText": board_types_pb2.BoardText,
    "kiapi.board.types.BoardTextBox": board_types_pb2.BoardTextBox,
    "kiapi.board.types.Zone": board_types_pb2.Zone,
    "kiapi.board.types.Group": board_types_pb2.Group,
    "kiapi.board.types.Dimension": board_types_pb2.Dimension,
    "kiapi.board.types.Barcode": board_types_pb2.Barcode,
    "kiapi.board.types.ReferenceImage": board_types_pb2.ReferenceImage,
    "kiapi.board.types.Table": _table_proto.Table,
}
from ._kelvin import KelvinTarget  # noqa: E402

ITEM_MESSAGES["kiapi.board.commands.KelvinTarget"] = KelvinTarget
MESSAGE_TYPE_URL = {message: name for name, message in ITEM_MESSAGES.items()}
DIMENSION_UNIT_OF_EDA_UNITS = {0: board_types_pb2.DU_INCHES, 5: board_types_pb2.DU_MILS, 1: board_types_pb2.DU_MILLIMETERS}

CACHED_QUERIES = ("pad.", "track.", "item.effective_shape", "item.hit_test", "item.own_clearance", "item.polygon")

_servers = []
_folders = []
_claims = {}


def _stop(process):
    if process.stdin is not None:
        process.stdin.close()
    elif process.poll() is None:
        process.terminate()
    if process.poll() is None:
        try:
            process.wait(5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
    if process.stdout is not None:
        process.stdout.close()


def _stop_servers():
    for process in list(_servers):
        _stop(process)
    for folder in _folders:
        shutil.rmtree(folder, ignore_errors=True)


atexit.register(_stop_servers)


def _claim_key(filename):
    project = os.path.splitext(filename)[0] + ".kicad_pro"
    return os.path.normcase(os.path.realpath(project if os.path.isfile(project) else filename))


def _check_items(results, verb, *tolerated):
    accepted = (editor_commands_pb2.ItemStatusCode.ISC_OK, *tolerated)
    for result in results:
        if result.status.code not in accepted:
            raise RuntimeError(f"Kelvin refused to {verb} an item: {result.status.error_message}")


class Session:
    def __init__(self, kicad, board, process=None):
        self.kicad = kicad
        self.board = board
        self.client = board._kicad
        self.document = board._doc
        self.process = process
        self.selection = None
        self.filename = ""
        self.shown_filename = None
        self.socket_folder = None
        self.claim = None
        self._reads = {}
        if process is not None:
            self._forget_reads_on_write()

    def _forget_reads_on_write(self):
        from ._kelvin import KelvinQuery

        forward, reads = self.client.send, self._reads

        def send(command, response_type):
            if not isinstance(command, KelvinQuery):
                reads.clear()
            return forward(command, response_type)

        self.client.send = send

    @staticmethod
    def attach():
        kicad = KiCad(timeout_ms=int(os.environ.get("KELVIN_API_TIMEOUT_MS", "120000")))
        board = kicad.get_board()
        session = Session(kicad, board)
        document = board._doc
        session.filename = os.path.join(document.project.path, document.board_filename)
        return session

    @staticmethod
    def serve(filename):
        binary = _host.program()
        budget = _host.time_left()
        if budget <= 0:
            raise TimeoutError("the run has no time left to start kelvin api serve")
        socket_folder = tempfile.mkdtemp(prefix="pcbnew-")
        _folders.append(socket_folder)
        error_log = os.path.join(socket_folder, "stderr.log")
        claim_key = _claim_key(filename)
        claim = _claims.get(claim_key)
        joined = claim is not None and claim["holder"].process.poll() is None
        arguments = [binary, "api", "serve", filename, "--keep-nets", "--exit-on-eof", "--socket", os.path.join(socket_folder, "api.sock")]
        with open(error_log, "wb") as errors:
            process = subprocess.Popen(
                arguments + ["--lock-held-by-parent"] * joined,
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=errors,
                text=True,
                encoding="utf-8",
                errors="replace",
            )
        timer = threading.Timer(budget, process.kill)
        timer.daemon = True
        timer.start()
        values = {}
        try:
            for _ in range(2):
                line = process.stdout.readline().strip()
                name, _, value = line.partition("=")
                values[name] = value
        finally:
            timer.cancel()
        if "KICAD_API_SOCKET" not in values:
            try:
                process.wait(1)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
            process.stdout.close()
            process.stdin.close()
            with open(error_log, "rb") as errors:
                cause = _host.last_lines(errors.read())
            shutil.rmtree(socket_folder, ignore_errors=True)
            raise RuntimeError(f"kelvin api serve did not print its socket ({binary}, exit {process.returncode}):\n{cause}".rstrip())
        _servers.append(process)
        kicad = KiCad(
            socket_path=values["KICAD_API_SOCKET"],
            kicad_token=values.get("KICAD_API_TOKEN"),
            timeout_ms=int(os.environ.get("KELVIN_API_TIMEOUT_MS", "120000")),
        )
        session = Session(kicad, kicad.get_board(), process)
        session.filename = filename
        session.socket_folder = socket_folder
        if not joined:
            claim = _claims[claim_key] = {"key": claim_key, "holder": session, "open": 0}
        claim["open"] += 1
        session.claim = claim
        return session

    def close(self):
        if self.process is None:
            return
        self._reads.clear()
        claim, self.claim = self.claim, None
        if claim is None:
            self._end()
            return
        claim["open"] -= 1
        if claim["open"] == 0:
            if _claims.get(claim["key"]) is claim:
                del _claims[claim["key"]]
            claim["holder"]._end()
        if claim["holder"] is not self:
            self._end()

    def _end(self):
        _stop(self.process)
        if self.process in _servers:
            _servers.remove(self.process)
        if self.socket_folder is not None:
            shutil.rmtree(self.socket_folder, ignore_errors=True)

    def send(self, command, response_type):
        if hasattr(command, "header"):
            command.header.document.CopyFrom(self.document)
        return self.client.send(command, response_type)

    @staticmethod
    def unpack(packed):
        message_class = ITEM_MESSAGES.get(packed.type_url.rsplit("/", 1)[-1])
        if message_class is None:
            return None
        message = message_class()
        packed.Unpack(message)
        return message

    def get_items(self, kinds):
        command = editor_commands_pb2.GetItems()
        command.types.extend(kinds)
        response = self.send(command, editor_commands_pb2.GetItemsResponse)
        return [message for message in map(self.unpack, response.items) if message is not None]

    def selected_ids(self):
        if self.process is not None:
            return set()
        response = self.send(editor_commands_pb2.GetSelection(), editor_commands_pb2.SelectionResponse)
        return {message.id.value for message in map(self.unpack, response.items) if message is not None}

    def change_selection(self, added, removed):
        for ids, message in ((added, editor_commands_pb2.AddToSelection), (removed, editor_commands_pb2.RemoveFromSelection)):
            if ids:
                command = message()
                command.items.extend(base_types_pb2.KIID(value=value) for value in sorted(ids))
                self.send(command, editor_commands_pb2.SelectionResponse)
        self.selection = (self.selection | added) - removed

    def bounding_boxes(self, ids, mode):
        command = editor_commands_pb2.GetBoundingBox()
        command.items.extend(ids)
        command.mode = mode
        response = self.send(command, editor_commands_pb2.GetBoundingBoxResponse)
        return {kiid.value: box for kiid, box in zip(response.items, response.boxes)}

    def text_shapes(self, text):
        command = base_commands_pb2.GetTextAsShapes()
        command.text.add().text.CopyFrom(text)
        response = self.client.send(command, base_commands_pb2.GetTextAsShapesResponse)
        return response.text_with_shapes[0].shapes

    def net_classes(self, net_names):
        from kipy.proto.board import board_commands_pb2 as board_commands
        from kipy.proto.common.types import base_types_pb2

        command = board_commands.GetNetClassForNets()
        for name in net_names:
            command.net.add().name = name
        response = self.client.send(command, board_commands.NetClassForNetsResponse)
        return dict(response.classes.items())

    def all_net_classes(self):
        from kipy.proto.common.commands import project_commands_pb2

        response = self.client.send(project_commands_pb2.GetNetClasses(), project_commands_pb2.NetClassesResponse)
        return list(response.net_classes)

    def move_items(self, ids, dx, dy):
        from ._kelvin import KelvinMoveItems, KelvinMoveItemsResponse

        command = KelvinMoveItems()
        for kiid in ids:
            command.items.add().value = kiid
        command.delta.x_nm, command.delta.y_nm = dx, dy
        return self.send(command, KelvinMoveItemsResponse)

    def rotate_items(self, ids, center, degrees, set_orientation=False):
        from ._kelvin import KelvinMoveItemsResponse, KelvinRotateItems

        command = KelvinRotateItems()
        for kiid in ids:
            command.items.add().value = kiid
        command.center.x_nm, command.center.y_nm = center
        command.angle.value_degrees = degrees
        command.set_orientation = set_orientation
        return self.send(command, KelvinMoveItemsResponse)

    def merge_primitives(self, pad_id, layer, error_outside):
        from ._kelvin import KelvinMergePrimitives, KelvinMergePrimitivesResponse

        command = KelvinMergePrimitives()
        command.pad.value = pad_id
        command.layer = layer
        command.error_outside = error_outside
        return self.send(command, KelvinMergePrimitivesResponse).merged

    def query(self, name, **arguments):
        import json

        from ._kelvin import KelvinQuery, KelvinQueryResponse

        command = KelvinQuery()
        command.name = name
        command.arguments = json.dumps(arguments)
        key = (name, command.arguments)
        result = self._reads.get(key)
        if result is None:
            result = self.send(command, KelvinQueryResponse).result
            if self.process is not None and name.startswith(CACHED_QUERIES):
                self._reads[key] = result
        return json.loads(result)

    def arc_centers(self):
        from ._kelvin import KelvinArcCentersResponse, KelvinGetArcCenters

        response = self.send(KelvinGetArcCenters(), KelvinArcCentersResponse)
        return {arc.id.value: (arc.center.x_nm, arc.center.y_nm) for arc in response.arcs}

    def flip_items(self, ids, left_right):
        from kipy.proto.board import board_commands_pb2

        command = board_commands_pb2.FlipItems()
        command.items.extend(ids)
        command.direction = (
            board_commands_pb2.BoardFlipDirection.BFD_LEFT_RIGHT
            if left_right
            else board_commands_pb2.BoardFlipDirection.BFD_TOP_BOTTOM
        )
        return self.send(command, board_commands_pb2.FlipItemsResponse)

    def refill_zones(self):
        from kipy.proto.board import board_commands_pb2

        from google.protobuf.empty_pb2 import Empty

        command = board_commands_pb2.RefillZones()
        command.board.CopyFrom(self.document)
        self.client.send(command, Empty)

    def fill_zones(self, zone_ids):
        from google.protobuf.empty_pb2 import Empty

        from ._kelvin import KelvinFillZones

        command = KelvinFillZones()
        for zone_id in zone_ids:
            command.zones.add().value = zone_id
        self.send(command, Empty)

    def set_item_settings(self, item_id, text_box=None, dimension_units=None):
        from google.protobuf.empty_pb2 import Empty

        from ._kelvin import KelvinSetItemSettings

        command = KelvinSetItemSettings()
        command.item.value = item_id
        if text_box is not None:
            command.text_box.border_enabled = text_box["border"]
            command.text_box.border_width.value_nm = text_box["width"]
            for field, value in zip(("margin_left", "margin_top", "margin_right", "margin_bottom"), text_box["margins"]):
                getattr(command.text_box, field).value_nm = value
        if dimension_units is not None:
            command.dimension_units = DIMENSION_UNIT_OF_EDA_UNITS.get(dimension_units, board_types_pb2.DU_UNKNOWN)
        self.send(command, Empty)

    def command(self, name, **arguments):
        import json

        from google.protobuf.empty_pb2 import Empty

        from ._kelvin import KelvinCommand

        command = KelvinCommand()
        command.name = name
        command.arguments = json.dumps(arguments)
        self.send(command, Empty)

    def export_specctra_dsn(self, path):
        from ._kelvin import KelvinExportSpecctraDsn, KelvinSpecctraDsnResponse

        command = KelvinExportSpecctraDsn()
        command.path = path
        return self.send(command, KelvinSpecctraDsnResponse).text

    def import_specctra_session(self, text):
        from google.protobuf.empty_pb2 import Empty

        from ._kelvin import KelvinImportSpecctraSession

        command = KelvinImportSpecctraSession()
        command.text = text
        self.send(command, Empty)

    def update_items(self, messages):
        if not messages:
            return
        response = self._send_items(editor_commands_pb2.UpdateItems, editor_commands_pb2.UpdateItemsResponse, messages)
        _check_items(response.updated_items, "update", editor_commands_pb2.ItemStatusCode.ISC_NONEXISTENT)

    def create_items(self, messages):
        if not messages:
            return None
        response = self._send_items(editor_commands_pb2.CreateItems, editor_commands_pb2.CreateItemsResponse, messages)
        _check_items(response.created_items, "create")
        return response

    def _send_items(self, command_type, response_type, messages):
        command = command_type()
        for message in messages:
            command.items.add().Pack(message)
        return self.send(command, response_type)

    def delete_items(self, ids):
        if not ids:
            return
        command = editor_commands_pb2.DeleteItems()
        command.item_ids.extend(ids)
        self.send(command, editor_commands_pb2.DeleteItemsResponse)

    # BeginCommit.header (field 1) and EndCommit.header (field 4) exist since KiCad 10.0.7; kipy 0.8.0 lacks them.
    @contextlib.contextmanager
    def commit(self):
        header = base_types_pb2.ItemHeader()
        header.document.CopyFrom(self.document)
        header_bytes = header.SerializeToString()
        begin = editor_commands_pb2.BeginCommit()
        begin.MergeFromString(_wire.bytes_field(1, header_bytes))
        opened = self.client.send(begin, editor_commands_pb2.BeginCommitResponse)
        end = editor_commands_pb2.EndCommit()
        end.id.CopyFrom(opened.id)
        end.MergeFromString(_wire.bytes_field(4, header_bytes))
        try:
            yield
            end.action = editor_commands_pb2.CommitAction.CMA_COMMIT
            self.client.send(end, editor_commands_pb2.EndCommitResponse)
        except BaseException:
            end.action = editor_commands_pb2.CommitAction.CMA_DROP
            with contextlib.suppress(Exception):
                self.client.send(end, editor_commands_pb2.EndCommitResponse)
            raise

    def set_title_block(self, title_block):
        command = editor_commands_pb2.SetTitleBlockInfo()
        command.document.CopyFrom(self.document)
        info = command.title_block
        info.title = title_block.GetTitle()
        info.date = title_block.GetDate()
        info.revision = title_block.GetRevision()
        info.company = title_block.GetCompany()
        for index in range(9):
            setattr(info, f"comment{index + 1}", title_block.GetComment(index))
        from google.protobuf.empty_pb2 import Empty

        self.client.send(command, Empty)

    def save(self):
        self.board.save()

    def save_as(self, filename):
        self.board.save_as(filename, overwrite=True, include_project=False)
