"""Read-only statistics for the caller's own Windows sockets.

Layout/constants: cached windows-sys 0.59 WinSock TCP_INFO_v0 / SIO_TCP_INFO.
No packet capture, global tracing, socket option changes or external traffic.
"""
import ctypes as c
import os
import socket


class TcpInfo(c.Structure):
    _fields_ = [
        ("State", c.c_int32), ("Mss", c.c_uint32),
        ("ConnectionTimeMs", c.c_uint64), ("TimestampsEnabled", c.c_ubyte),
        *[(key, c.c_uint32) for key in (
            "RttUs", "MinRttUs", "BytesInFlight", "Cwnd", "SndWnd", "RcvWnd", "RcvBuf")],
        ("BytesOut", c.c_uint64), ("BytesIn", c.c_uint64),
        *[(key, c.c_uint32) for key in (
            "BytesReordered", "BytesRetrans", "FastRetrans", "DupAcksIn", "TimeoutEpisodes")],
        ("SynRetrans", c.c_ubyte),
    ]


def snapshot(sock):
    if os.name != "nt":
        return {"unsupported": os.name}
    dll = c.WinDLL("ws2_32", use_last_error=True)
    query = dll.WSAIoctl
    query.argtypes = [c.c_size_t, c.c_uint32, c.c_void_p, c.c_uint32,
                      c.c_void_p, c.c_uint32, c.POINTER(c.c_uint32), c.c_void_p, c.c_void_p]
    query.restype = c.c_int
    version = c.c_uint32(0)
    result, size = TcpInfo(), c.c_uint32()
    if query(sock.fileno(), 3623878695, c.byref(version), c.sizeof(version),
             c.byref(result), c.sizeof(result), c.byref(size), None, None):
        return {"query_error": dll.WSAGetLastError()}
    return {"struct_size": c.sizeof(result), "returned_bytes": size.value,
            **{key: getattr(result, key) for key, _ in result._fields_}}


class TcpRow(c.Structure):
    _fields_ = [(key, c.c_uint32) for key in (
        "state", "local_address", "local_port", "remote_address", "remote_port", "pid")]


def owners(local, peer):
    """Return only the exact synthetic connection, never the full system table."""
    if os.name != "nt":
        return []
    dll = c.WinDLL("iphlpapi", use_last_error=True)
    query = dll.GetExtendedTcpTable
    query.argtypes = [c.c_void_p, c.POINTER(c.c_uint32), c.c_int, c.c_uint32, c.c_int, c.c_uint32]
    query.restype = c.c_uint32
    size = c.c_uint32()
    code = query(None, c.byref(size), False, socket.AF_INET, 5, 0)
    if code not in (0, 122):
        return [{"query_error": code}]
    buffer = c.create_string_buffer(size.value)
    code = query(buffer, c.byref(size), False, socket.AF_INET, 5, 0)
    if code:
        return [{"query_error": code}]
    count = c.c_uint32.from_buffer(buffer).value
    result = []
    for index in range(count):
        row = TcpRow.from_buffer(buffer, 4 + index * c.sizeof(TcpRow))
        source = (socket.inet_ntoa(int(row.local_address).to_bytes(4, "little")), socket.ntohs(row.local_port & 65535))
        target = (socket.inet_ntoa(int(row.remote_address).to_bytes(4, "little")), socket.ntohs(row.remote_port & 65535))
        if (source, target) in ((local, peer), (peer, local)):
            result.append({"local": source, "peer": target, "state": row.state,
                           "owner_is_self": row.pid == os.getpid(), "pid": row.pid})
    return result
