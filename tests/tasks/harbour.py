"""A small web site for tasks in a browser. What is saved there ends up in `site.saved`."""
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs

STYLE = "<!doctype html><meta charset=utf-8><style>body{font:17px sans-serif;margin:40px}label{display:block;margin:14px 0}" \
        "input,select,button{font:inherit;padding:4px}td,th{padding:6px 24px 6px 0;text-align:left}</style>"
PAGES = {
    "/": "<title>Harbour Office</title><h1>Harbour Office</h1><p><a href=/customer>New customer</a><p>"
         "<a href=/berths>Berths and prices</a>",
    "/customer": """<title>New customer</title><h1>New customer</h1><form method=post action=/save>
<label>Full name <input name=name size=30></label><label>City <input name=city size=30></label>
<label>Plan <select name=plan><option>Free<option>Team<option>Business<option>Enterprise</select></label>
<label><input type=checkbox name=newsletter value=yes> Send the newsletter</label><button>Save customer</button></form>""",
    "/berths": "<title>Berths</title><h1>Berths and prices</h1><div style='height:900px'>Scroll down for the prices.</div>"
               "<table><tr><th>Berth<th>Length<th>Price a night<tr><td>A1<td>8 m<td>31 €<tr><td>B4<td>12 m<td>47 €"
               "<tr><td>C2<td>18 m<td>88 €</table><div style='height:200px'></div>",
}


class Site:
    def __init__(self):
        self.saved, site = [], self

        class Handler(BaseHTTPRequestHandler):
            def answer(self, text, code=200):
                body = (STYLE + text).encode()
                self.send_response(code)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def do_GET(self):
                page = PAGES.get(self.path)
                self.answer(page or "<title>Not found</title>There is no such page.", 200 if page else 404)

            def do_POST(self):
                form = parse_qs(self.rfile.read(int(self.headers["Content-Length"])).decode(), keep_blank_values=True)
                site.saved.append({key: values[0] for key, values in form.items()})
                self.answer("<title>Saved</title><h1>The customer was saved.</h1>")

            def log_message(self, *_):
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.address = f"localhost:{self.server.server_port}"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
