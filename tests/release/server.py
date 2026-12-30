#!/usr/bin/env python3
"""Stands in for GitHub: server.py FOLDER PORT [PORT CERTIFICATE], the second for HTTPS. Below /cut/ an archive breaks off in the middle, below /busy/ nobody has time, below /sign-in/ there is
the page with which a network greets its guests, whatever was asked for."""
import http.server, os, ssl, sys, threading


class Page(http.server.SimpleHTTPRequestHandler):
    def do_GET(self):
        if self.path.startswith("/sign-in/"):
            return self.answer(b"<html>Welcome. Which room?</html>\n")
        if self.path.startswith("/busy/"):
            return self.send_error(503)
        if self.path.startswith("/cut/") and self.path.endswith(".tar.gz"):
            with open(self.translate_path(self.path), "rb") as file:
                content = file.read()
            self.answer(content[: len(content) // 2], len(content))
            return self.connection.close()
        super().do_GET()

    def answer(self, content, length=None):
        self.send_response(200)
        self.send_header("Content-Length", str(length or len(content)))
        self.end_headers()
        self.wfile.write(content)
        self.wfile.flush()

    def log_message(self, *arguments):
        pass


os.chdir(sys.argv[1])
if len(sys.argv) > 3:
    https = http.server.ThreadingHTTPServer(("", int(sys.argv[3])), Page)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(sys.argv[4])
    https.socket = context.wrap_socket(https.socket, server_side=True)
    threading.Thread(target=https.serve_forever, daemon=True).start()
http.server.ThreadingHTTPServer(("", int(sys.argv[2])), Page).serve_forever()
