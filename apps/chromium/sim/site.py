"""A small site for smoke.sh: python3 site.py PORT_FILE LOG

Two pages that need what a browser needs: style, a script that draws, a link, a field, a
cookie. What the browser asks for goes to LOG, one path a line.
"""
import http.server
import sys

FIRST = """<!doctype html><meta name=viewport content="width=device-width"><title>First page</title>
<style>body{margin:0;font:20px sans-serif}canvas{display:block}a{display:block;height:200px;background:#ddd}</style>
<canvas id=c width=550 height=200></canvas><a href="/second">Go to the second page</a>
<p>Text in a paragraph, to be seen as letters.</p><div style="height:3000px"></div>
<script>
document.cookie = 'seen=yes';
const x = document.getElementById('c').getContext('2d');
x.fillStyle = '#000'; x.fillRect(0, 0, 275, 200);
fetch('/drawn?width=' + innerWidth + '&dpr=' + devicePixelRatio);
addEventListener('scroll', () => fetch('/scrolled?y=' + Math.round(scrollY)));
</script>"""

SECOND = """<!doctype html><meta name=viewport content="width=device-width"><title>Second page</title>
<style>body{margin:0}input{display:block;width:100%;height:200px;font-size:60px;box-sizing:border-box}</style>
<input id=i><script>
i.oninput = () => { if (i.value.length === 2) fetch('/typed?' + i.value + '&height=' + innerHeight); };
</script>"""


class Site(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        with open(sys.argv[2], "a") as f:
            f.write("%s\tcookie=%s\tagent=%s\n" % (self.path, self.headers.get("Cookie", ""), self.headers.get("User-Agent", "")))
        page = {"/": FIRST, "/second": SECOND}.get(self.path, "")
        body = page.encode()
        self.send_response(200 if page or "?" in self.path else 404)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        # So that going back is seen here too.
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site)
with open(sys.argv[1], "w") as f:
    f.write(str(server.server_port))
server.serve_forever()
