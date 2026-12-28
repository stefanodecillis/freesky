"""Takes what FreeSky sends, for PostHog and for OpenTelemetry, and writes it down: one line per request.

    telemetry_receiver.py PORT FILE [TOKEN]

With a token it takes nothing for OpenTelemetry from anybody who does not have it.
"""

import http.server
import json
import sys


class Receiver(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        wanted = f"Bearer {sys.argv[3]}" if len(sys.argv) > 3 and self.path.startswith("/v1/") else None
        if wanted and self.headers["Authorization"] != wanted:
            self.send_error(401)
            return
        with open(sys.argv[2], "a") as file:
            print(json.dumps({"path": self.path, "body": body}), file=file, flush=True)
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(b'{"results": {}}')

    def log_message(self, *_):
        pass


http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Receiver).serve_forever()
