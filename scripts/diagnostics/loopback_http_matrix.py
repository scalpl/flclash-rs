"""Finite Windows loopback diagnostic; no Rust, core, external requests or settings.

Run: python scripts/diagnostics/loopback_http_matrix.py > .dev/loopback.json
Reports every one of 32 samples, including failures. Never retries to obtain a pass.
The URI containing example.invalid is only request text; it is never resolved.
"""
import json
import socket
import threading


def main():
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
        names = list(requests)
        for round_index in range(4):
            for name in names[round_index:] + names[:round_index]:
                for clone in (False, True):
                    row = {"round": round_index, "case": name, "clone": clone}
                    response = b"pong" if name == "tcp" else b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"

                    def serve():
                        try:
                            connection, _ = listener.accept()
                            with connection as server:
                                server.settimeout(2)
                                reader = server.dup() if clone else server
                                try:
                                    raw = b""
                                    while len(raw) < 4 if name == "tcp" else b"\r\n\r\n" not in raw:
                                        chunk = reader.recv(1)
                                        if not chunk:
                                            row["incomplete_request"] = True
                                            return
                                        raw += chunk
                                    row["request_received"] = raw == requests[name]
                                    server.sendall(response)
                                    row["written"] = len(response)
                                    server.shutdown(socket.SHUT_WR)
                                    try:
                                        while reader.recv(512):
                                            pass
                                    except OSError as error:
                                        row["drain_error"] = error.errno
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
                            client.settimeout(2)
                            client.sendall(requests[name])
                            while True:
                                chunk = client.recv(2048)
                                if not chunk:
                                    break
                                answer += chunk
                    except OSError as error:
                        row["client_error"] = error.errno
                    thread.join(3)
                    if thread.is_alive():
                        raise RuntimeError("diagnostic server exceeded its bounded wait")
                    row["received"] = len(answer)
                    row["exact_response"] = answer == response
                    rows.append(row)

    summary = []
    for name in names:
        for clone in (False, True):
            samples = [row for row in rows if row["case"] == name and row["clone"] == clone]
            summary.append({
                "case": name, "clone": clone,
                "passed": sum(row["exact_response"] for row in samples),
                "total": len(samples),
                "client_errors": [row.get("client_error") for row in samples if not row["exact_response"]],
            })
    print(json.dumps({"summary": summary, "samples": rows}, indent=2))


if __name__ == "__main__":
    main()
