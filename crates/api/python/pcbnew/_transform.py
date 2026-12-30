import math

from kipy.proto.board import board_types_pb2 as proto

from ._geometry import KiROUND
from ._kelvin import KelvinReferencePointPosition


def normalize_degrees(value):
    while value < 0.0:
        value += 360.0
    while value >= 360.0:
        value -= 360.0
    return value


def normalize_degrees_180(value):
    while value <= -180.0:
        value += 360.0
    while value > 180.0:
        value -= 360.0
    return value


def rotate_point(x, y, center_x, center_y, degrees):
    angle = normalize_degrees(degrees)
    ox, oy = x - center_x, y - center_y
    if angle == 0.0:
        rx, ry = ox, oy
    elif angle == 90.0:
        rx, ry = oy, -ox
    elif angle == 180.0:
        rx, ry = -ox, -oy
    elif angle == 270.0:
        rx, ry = -oy, ox
    else:
        radians = math.radians(angle)
        sinus, cosinus = math.sin(radians), math.cos(radians)
        rx = KiROUND(oy * sinus + ox * cosinus)
        ry = KiROUND(oy * cosinus - ox * sinus)
    return rx + center_x, ry + center_y


def _vectors(message):
    kind = type(message)
    if kind is proto.Pad:
        yield message.position
    elif kind is proto.BoardGraphicShape:
        which = message.shape.WhichOneof("geometry")
        if which == "segment":
            yield message.shape.segment.start
            yield message.shape.segment.end
        elif which == "rectangle":
            yield message.shape.rectangle.top_left
            yield message.shape.rectangle.bottom_right
        elif which == "arc":
            yield message.shape.arc.start
            yield message.shape.arc.mid
            yield message.shape.arc.end
        elif which == "circle":
            yield message.shape.circle.center
            yield message.shape.circle.radius_point
        elif which == "polygon":
            for polygon in message.shape.polygon.polygons:
                yield from _chain_vectors(polygon.outline)
                for hole in polygon.holes:
                    yield from _chain_vectors(hole)
        elif which == "bezier":
            yield message.shape.bezier.start
            yield message.shape.bezier.control1
            yield message.shape.bezier.control2
            yield message.shape.bezier.end
    elif kind is proto.BoardText:
        yield message.text.position
    elif kind is proto.BoardTextBox:
        yield message.textbox.top_left
        yield message.textbox.bottom_right
    elif kind is proto.Zone:
        for polygon in (*message.outline.polygons, *(polygon for fill in message.filled_polygons for polygon in fill.shapes.polygons)):
            yield from _chain_vectors(polygon.outline)
            for hole in polygon.holes:
                yield from _chain_vectors(hole)
    elif kind is proto.Field:
        yield message.text.text.position
    elif kind is proto.Track:
        yield message.start
        yield message.end
    elif kind is proto.Arc:
        yield message.start
        yield message.mid
        yield message.end
    elif kind is KelvinReferencePointPosition:
        yield message.position


def _chain_vectors(chain):
    for node in chain.nodes:
        yield node.point
        if node.HasField("arc"):
            yield node.arc.start
            yield node.arc.mid
            yield node.arc.end


def _angle_field(message):
    kind = type(message)
    if kind is proto.Pad:
        return message.pad_stack.angle
    if kind is proto.BoardText:
        return message.text.attributes.angle
    if kind is proto.BoardTextBox:
        return message.textbox.attributes.angle
    if kind is proto.Field:
        return message.text.text.attributes.angle
    return None


def move_message(message, dx, dy):
    for vector in _vectors(message):
        vector.x_nm += dx
        vector.y_nm += dy


def rotate_message(message, center_x, center_y, degrees):
    for vector in _vectors(message):
        vector.x_nm, vector.y_nm = rotate_point(vector.x_nm, vector.y_nm, center_x, center_y, degrees)
    angle = _angle_field(message)
    if angle is not None:
        angle.value_degrees = normalize_degrees(angle.value_degrees + degrees)
    if type(message) is proto.BoardGraphicShape and message.shape.WhichOneof("geometry") == "rectangle":
        corners = message.shape.rectangle
        low_x, high_x = sorted((corners.top_left.x_nm, corners.bottom_right.x_nm))
        low_y, high_y = sorted((corners.top_left.y_nm, corners.bottom_right.y_nm))
        corners.top_left.x_nm, corners.top_left.y_nm = low_x, low_y
        corners.bottom_right.x_nm, corners.bottom_right.y_nm = high_x, high_y
