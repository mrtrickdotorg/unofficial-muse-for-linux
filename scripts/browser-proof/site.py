#!/usr/bin/python3
"""The two pages the proof opens, served on loopback.

Page one draws a token when the request arrives, so the screenshots can tell a
reload (a new token) from a move through history (the same token). Nothing
else on the pages matters to the proof: the driver only reads their headings.

    python3 scripts/browser-proof/site.py 8765
"""
import http.server
import secrets
import sys

ONE = """<!doctype html>
<html><head><meta charset="utf-8"><title>PAGE ONE</title></head>
<body>
<h1>PAGE ONE</h1>
<p>This page was served with the token <span id="token">{token}</span>, so a
reload here draws a new one and history keeps the old one.</p>
<p><a href="/two.html">Go to PAGE TWO</a></p>
</body></html>
"""
TWO = """<!doctype html>
<html><head><meta charset="utf-8"><title>PAGE TWO</title></head>
<body>
<h1>PAGE TWO</h1>
<p><a href="/">Go to PAGE ONE</a></p>
</body></html>
"""


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path in ("/", "/index.html"):
            body = ONE.format(token=secrets.token_hex(4)).encode()
        elif self.path == "/two.html":
            body = TWO.encode()
        else:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, format, *args):  # noqa: A002 - the base class's spelling
        pass


def main():
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8765
    server = http.server.HTTPServer(("127.0.0.1", port), Handler)
    print(f"serving PAGE ONE and PAGE TWO on http://127.0.0.1:{port}/", flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()
