"""Loopback-only test substitute for the background removal Art's provider."""
from contextlib import contextmanager
from email import policy
from email.parser import BytesParser
from http.server import BaseHTTPRequestHandler, HTTPServer
from io import BytesIO
import json
import threading
import zipfile

FIXTURE_KEY = "local-cutout-fixture-only"
ENDPOINT = b"https://sdk.photoroom.com/v1/segment"
LOCAL_ROUTE = "/v1/segment"
PNG = b"\x89PNG\r\n\x1a\n"
PACKAGE_FILES = (
    "manifest.json", "art.runtime.json", "runtime/common.ps1", "runtime/image-runtime-bitmap.ps1",
    "runtime/main.ps1", "runtime/photoroom.ps1",
)


def for_loopback(art, origin):
    """Clone only the expected files. Never sign or modify the original ZIP."""
    out = BytesIO()
    with zipfile.ZipFile(BytesIO(art)) as source, zipfile.ZipFile(out, "w") as fixture:
        expected = set(PACKAGE_FILES)
        names = source.namelist()
        assert len(names) == len(set(names)) and set(names) - {"signature.json"} == expected
        for path in PACKAGE_FILES:
            member = source.getinfo(path)
            assert 0 < member.file_size <= 256 * 1024
            data = source.read(member)
            if path == "manifest.json":
                manifest = json.loads(data)
                security = manifest["metadata"]["packageSecurity"]
                security.pop("signature", None)
                security["publisher"].pop("keyId", None)
                data = json.dumps(manifest, ensure_ascii=False).encode("utf-8")
            elif path == "runtime/photoroom.ps1":
                assert data.count(ENDPOINT) == 1
                constructor = b"$handler.AllowAutoRedirect = $false"
                assert data.count(constructor) == 1
                data = data.replace(constructor, constructor + b"\n    $handler.UseProxy = $false")
                data = data.replace(ENDPOINT, (origin + LOCAL_ROUTE).encode("ascii"))
            fixture.writestr(member, data)
    return out.getvalue()


class Handler(BaseHTTPRequestHandler):
    def setup(self):
        self.request.settimeout(4)
        super().setup()

    def log_message(self, _format, *_args):
        pass  # Don't record or echo any request headers or body.

    def do_POST(self):
        server = self.server
        try:
            assert self.path == LOCAL_ROUTE
            assert self.headers.get_all("x-api-key") == [FIXTURE_KEY]
            assert self.headers.get_all("Accept") == ["image/png"]
            values = self.headers.get_all("Content-Length")
            assert values and len(values) == 1 and values[0].isdigit()
            length = int(values[0])
            assert 0 < length <= 64 * 1024
            assert self.headers.get_content_type() == "multipart/form-data"
            body = self.rfile.read(length)
            assert len(body) == length
            raw = b"Content-Type: " + self.headers["Content-Type"].encode("ascii") + b"\r\n\r\n"
            message = BytesParser(policy=policy.default).parsebytes(raw + body)
            parts = list(message.iter_parts())
            fields = {p.get_param("name", header="Content-Disposition"): p for p in parts}
            assert len(parts) == 3 and fields.keys() == {"image_file", "format", "channels"}
            image = fields["image_file"]
            assert image.get_content_type() == "image/png" and image.get_filename() == "input.png"
            png = image.get_payload(decode=True)
            assert png.startswith(PNG)
            assert fields["format"].get_payload(decode=True) == b"png"
            assert fields["channels"].get_payload(decode=True) == b"rgba"
            assert len(server.responses) < 2
            captured = server.root / "provider-input.png"
            if server.responses:
                assert captured.read_bytes() == png
                status, mime, content = 403, "application/json", b'{"error":"not for the UI"}'
            else:
                captured.write_bytes(png)
                status, mime, content = 200, "image/png", (server.root / "cutout.png").read_bytes()
        except (AssertionError, KeyError, OSError, ValueError):
            server.rejected_contract = True
            self.send_error(400)
            return
        server.responses.append(status)
        self.send_response(status)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(content)))
        self.end_headers()
        self.wfile.write(content)


@contextmanager
def serve(root):
    with HTTPServer(("127.0.0.1", 0), Handler) as server:
        server.root = root
        server.responses = []
        server.rejected_contract = False
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}", server
        finally:
            server.shutdown()
            thread.join()
