#!/usr/bin/env python3
"""Stands in for Ollama, and at port 8080 for a server that wants a key. Logs who asks for what: mock_models.py LOG
With "thinking" as a second argument no model ever comes to an end."""

import json
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

MODELS = {"data": [{"id": name} for name in ("qwen3-vl", "llama-vision", "whisper-1")]}


class Handler(BaseHTTPRequestHandler):
    def answer(self, code: int, body: dict) -> None:
        text = json.dumps(body).encode()
        self.send_response(code)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(text)))
        self.end_headers()
        self.wfile.write(text)

    def log_message(self, *_) -> None:
        with open(sys.argv[1], "a") as log:
            log.write(f"{self.server.server_port} {self.command} {self.path}\n")

    def do_GET(self) -> None:
        if self.server.server_port == 8080:
            return self.answer(401, {"error": {"message": "no"}})
        self.answer(200, MODELS) if self.path == "/v1/models" else self.answer(404, {})

    def do_POST(self) -> None:
        self.rfile.read(int(self.headers.get("content-length", 0)))
        time.sleep(3600 if sys.argv[2:] == ["thinking"] else 0.8)
        # Looks like markup, and must not be taken for it.
        self.answer(500, {"error": {"message": "<b>out of memory</b> & more"}})


for port in (11434, 8080):
    threading.Thread(target=ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever).start()
