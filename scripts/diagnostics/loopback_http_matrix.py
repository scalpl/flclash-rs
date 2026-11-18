"""Finite Windows loopback diagnostic; no Rust, core, external requests or settings.

Run: python scripts/diagnostics/loopback_http_matrix.py > .dev/loopback.json
Reports every one of 32 samples, including failures. Never retries to obtain a pass.
The URI containing example.invalid is only request text; it is never resolved.

--tcp-info: own-socket Windows statistics and exact connection owners.
--server-nodelay: controlled test-socket option comparison.
--ack-before-fin: diagnostic-only application receipt barrier before FIN.
--protocol-factorial: 32 raw/HTTP request-response combinations.
--parser-probe: one deliberately non-HTTP reply to a synthetic HTTP request;
  records bounded metadata from any unexpected replacement response.
"""
import json
import socket
import threading
import time
import sys
import re
from html.parser import HTMLParser

from socket_tcp_info import snapshot, owners


class Headings(HTMLParser):
    """Only short visible headings from the synthetic probe's unexpected page."""
    def __init__(self):
        super().__init__()
        self.active = False
        self.values = []

    def handle_starttag(self, tag, attrs):
        if tag in ("h1", "h2", "h3"):
            self.active = True

    def handle_endtag(self, tag):
        if tag in ("h1", "h2", "h3"):
            self.active = False

    def handle_data(self, data):
        if self.active and data.strip() and len(self.values) < 4:
            self.values.append(data.strip()[:160])


def main():
    telemetry = "--tcp-info" in sys.argv
    server_nodelay = "--server-nodelay" in sys.argv
    ack_before_fin = "--ack-before-fin" in sys.argv
    factorial = "--protocol-factorial" in sys.argv
    parser_probe = "--parser-probe" in sys.argv
    if factorial and parser_probe:
        raise SystemExit("choose --protocol-factorial or --parser-probe, not both")
    rows = []
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        listener.listen()
        listener.settimeout(2)
        address = listener.getsockname()
        requests = {
            "tcp": b"ping",
            "origin": f"GET /probe HTTP/1.1\r\nHost: 127.0.0.1:{address[1]}\r\n\r\n".encode(),
            "absolute_self": f"GET http://127.0.0.1:{address[1]}/probe HTTP/1.1\r\nHost: 127.0.0.1:{address[1]}\r\n\r\n".encode(),
            "absolute_other": b"GET http://example.invalid/probe HTTP/1.1\r\nHost: example.invalid\r\n\r\n",
        }
        if factorial:
            http_request = requests["origin"]
            requests = {
                "raw_request_raw_response": b"ping",
                "raw_request_http_response": b"ping",
                "http_request_raw_response": http_request,
                "http_request_http_response": http_request,
            }
        if parser_probe:
            requests = {"http_request_raw_response": requests["origin"]}
        names = list(requests)
        for round_index in range(1 if parser_probe else 4):
            for name in names[round_index:] + names[:round_index]:
                for clone in ((False,) if parser_probe else (False, True)):
                    row = {"round": round_index, "case": name, "clone": clone,
                           "server_nodelay": server_nodelay, "ack_before_fin": ack_before_fin}
                    client_received = threading.Event()
                    started = time.monotonic_ns()

                    def stage(name):
                        row[name + "_ms"] = (time.monotonic_ns() - started) / 1_000_000

                    raw_request = requests[name] == b"ping"
                    raw_response = name == "tcp" or ((factorial or parser_probe) and name.endswith("raw_response"))
                    response = b"pong" if raw_response else b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"

                    def serve():
                        try:
                            connection, _ = listener.accept()
                            with connection as server:
                                if server_nodelay:
                                    server.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
                                row["server_local"] = server.getsockname()
                                row["server_peer"] = server.getpeername()
                                stage("accepted")
                                if telemetry:
                                    row["server_accepted_tcp"] = snapshot(server)
                                server.settimeout(2)
                                reader = server.dup() if clone else server
                                try:
                                    raw = b""
                                    while len(raw) < 4 if raw_request else b"\r\n\r\n" not in raw:
                                        chunk = reader.recv(1)
                                        if not chunk:
                                            row["incomplete_request"] = True
                                            return
                                        raw += chunk
                                    row["request_received"] = raw == requests[name]
                                    stage("request_complete")
                                    if telemetry:
                                        row["server_before_write_tcp"] = snapshot(server)
                                        row["owners_before_write"] = owners(server.getsockname(), server.getpeername())
                                    server.sendall(response)
                                    row["written"] = len(response)
                                    stage("response_written")
                                    if telemetry:
                                        row["server_after_write_tcp"] = snapshot(server)
                                    if ack_before_fin:
                                        # A diagnostic out-of-band barrier, never a production workaround.
                                        row["client_received_before_fin"] = client_received.wait(2)
                                        if telemetry:
                                            row["server_before_fin_tcp"] = snapshot(server)
                                    server.shutdown(socket.SHUT_WR)
                                    stage("write_shutdown")
                                    try:
                                        while reader.recv(512):
                                            pass
                                    except OSError as error:
                                        row["drain_error"] = error.errno
                                    stage("drain_complete")
                                    if telemetry:
                                        row["server_after_drain_tcp"] = snapshot(server)
                                finally:
                                    if clone:
                                        reader.close()
                        except OSError as error:
                            row["server_error"] = error.errno

                    thread = threading.Thread(target=serve)
                    thread.start()
                    answer = b""
                    try:
                        with socket.create_connection(address, 2) as client:
                            row["client_local"] = client.getsockname()
                            row["client_peer"] = client.getpeername()
                            stage("connected")
                            client.settimeout(2)
                            client.sendall(requests[name])
                            try:
                                while True:
                                    chunk = client.recv(2048)
                                    if not chunk:
                                        stage("client_eof")
                                        break
                                    if not answer:
                                        stage("client_first_byte")
                                    answer += chunk
                                    if answer == response:
                                        client_received.set()
                                    if len(answer) >= 1024 * 1024:
                                        row["response_limit_reached"] = True
                                        break
                            finally:
                                if telemetry:
                                    row["client_after_read_tcp"] = snapshot(client)
                                    row["owners_after_read"] = owners(tuple(row["client_local"]), tuple(row["client_peer"]))
                    except OSError as error:
                        row["client_error"] = error.errno
                        stage("client_error")
                    thread.join(3)
                    if thread.is_alive():
                        raise RuntimeError("diagnostic server exceeded its bounded wait")
                    row["received"] = len(answer)
                    row["exact_response"] = answer == response
                    row["same_connection"] = (
                        row.get("client_local") == row.get("server_peer")
                        and row.get("client_peer") == row.get("server_local")
                        and "client_local" in row and "server_local" in row
                    )
                    if not row["exact_response"]:
                        # Only synthetic probe bytes, never real application traffic.
                        row["received_prefix_hex"] = answer[:32].hex()
                        if answer.startswith(b"HTTP/") and answer != response:
                            head = answer[:8192].split(b"\r\n\r\n", 1)[0]
                            safe = {"server", "via", "content-type", "content-length", "connection"}
                            row["unexpected_response_headers"] = {
                                key.decode("ascii", "replace").lower(): value.strip()[:160].decode("ascii", "replace")
                                for line in head.split(b"\r\n")[1:]
                                if b":" in line
                                for key, value in [line.split(b":", 1)]
                                if key.decode("ascii", "replace").lower() in safe
                            }
                            title = re.search(br"<title[^>]*>([^<]{0,160})</title>", answer, re.I)
                            if title:
                                row["unexpected_response_title"] = title[1].decode("utf-8", "replace")
                            if parser_probe:
                                headings = Headings()
                                headings.feed(answer.decode("utf-8", "replace"))
                                row["unexpected_response_headings"] = headings.values
                                brands = ("adguard", "openai", "codex", "mitmproxy", "reqable", "fiddler",
                                          "fortinet", "kaspersky", "bitdefender", "netskope", "zscaler")
                                row["unexpected_response_markers"] = [word for word in brands if word.encode() in answer.lower()]
                                row["unexpected_marker_contexts"] = [
                                    re.sub(r"https?://[^\s<>\"']+", "[url]", answer[max(0, match.start() - 60):match.end() + 80].decode("utf-8", "replace"))
                                    for match in list(re.finditer(br"adguard", answer, re.I))[:1]
                                ]
                    rows.append(row)

    summary = []
    for name in names:
        for clone in (False, True):
            samples = [row for row in rows if row["case"] == name and row["clone"] == clone]
            if not samples:
                continue
            summary.append({
                "case": name, "clone": clone,
                "passed": sum(row["exact_response"] for row in samples),
                "total": len(samples),
                "client_errors": [row.get("client_error") for row in samples if not row["exact_response"]],
            })
    print(json.dumps({"configuration": {
        "tcp_info": telemetry, "server_nodelay": server_nodelay,
        "ack_before_fin": ack_before_fin,
        "mode": "parser_probe" if parser_probe else "protocol_factorial" if factorial else "matrix",
        "response_limit_bytes": 1024 * 1024,
    }, "summary": summary, "samples": rows}, indent=2))


if __name__ == "__main__":
    main()
