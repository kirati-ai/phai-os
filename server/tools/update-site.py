#!/usr/bin/env python3
"""A small web server for update-web-test.sh: the files of one folder, at /updates/, with Range.

    update-site.py FOLDER PORT

On 127.0.0.1 alone (a QEMU machine reaches it as 10.0.2.2). The second part of every file asked for is cut in the
middle the first time, as a line that drops.
"""
import http.server
import os
import re
import sys

folder, port = sys.argv[1], int(sys.argv[2])
parts = {}


class Site(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def do_GET(self):
        name = re.fullmatch(r"/updates/([A-Za-z0-9._-]+)", self.path)
        path = os.path.join(folder, name[1]) if name else ""
        if not os.path.isfile(path):
            self.send_response(404)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        with open(path, "rb") as f:
            data = f.read()
        r = re.fullmatch(r"bytes=(\d+)-(\d+)", self.headers.get("Range", ""))
        a, b = (int(r[1]), min(int(r[2]), len(data) - 1)) if r else (0, len(data) - 1)
        self.send_response(206 if r else 200)
        if r:
            self.send_header("Content-Range", f"bytes {a}-{b}/{len(data)}")
        self.send_header("Content-Length", str(b - a + 1))
        self.end_headers()
        body = data[a : b + 1]
        if r:
            parts[path] = parts.get(path, 0) + 1
            if parts[path] == 2:
                self.wfile.write(body[: len(body) // 2])
                self.wfile.flush()
                print("CUT", name[1], a, flush=True)
                self.close_connection = True
                return
        self.wfile.write(body)

    def log_message(self, form, *args):
        print(form % args, flush=True)


http.server.ThreadingHTTPServer(("127.0.0.1", port), Site).serve_forever()
