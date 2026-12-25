def read_varint(data, position):
    value = shift = 0
    while True:
        byte = data[position]
        position += 1
        value |= (byte & 0x7F) << shift
        shift += 7
        if not byte & 0x80:
            return value, position


def varints(*items):
    out = bytearray()
    for item in items:
        while item > 0x7F:
            out.append((item & 0x7F) | 0x80)
            item >>= 7
        out.append(item)
    return bytes(out)


def varint_field(number, value):
    return varints(number << 3, value)


def bytes_field(number, payload):
    return varints((number << 3) | 2, len(payload)) + payload


def fields(data):
    position = 0
    while position < len(data):
        start = position
        tag, position = read_varint(data, position)
        kind = tag & 7
        if kind == 0:
            value, position = read_varint(data, position)
        elif kind in (1, 2, 5):
            size = {1: 8, 5: 4}.get(kind)
            if size is None:
                size, position = read_varint(data, position)
            value = data[position : position + size]
            position += size
        else:
            return
        yield tag >> 3, kind, value, data[start:position]


def unknown_entries(message, number):
    return [value for field, kind, value, _ in fields(message.SerializeToString()) if (field, kind) == (number, 2)]


def unknown_varint(message, number):
    found = 0
    for field, kind, value, _ in fields(message.SerializeToString()):
        if (field, kind) == (number, 0):
            found = value
    return found


def unknown_message(message, number, cls):
    found = cls()
    for payload in unknown_entries(message, number):
        found.ParseFromString(payload)
    return found


def append_varint(message, number, value):
    message.MergeFromString(varint_field(number, value))


def append_message(message, number, value):
    message.MergeFromString(bytes_field(number, value.SerializeToString()))


def replace_unknown(message, number, payloads):
    kept = [raw for field, _, _, raw in fields(message.SerializeToString()) if field != number]
    message.ParseFromString(b"".join(kept + [bytes_field(number, payload) for payload in payloads]))


def set_unknown_varint(message, number, value):
    kept = [raw for field, kind, _, raw in fields(message.SerializeToString()) if (field, kind) != (number, 0)]
    message.ParseFromString(b"".join(kept) + varint_field(number, int(value)))
