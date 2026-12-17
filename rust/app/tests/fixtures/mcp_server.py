"""Disposable real JSON-RPC MCP peer for native transport contract tests."""
import json
import os
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


def record(event):
    path = os.environ.get("SCORIA_MCP_TEST_LOG")
    if path:
        with open(path, "a", encoding="utf-8") as stream:
            stream.write(json.dumps(event) + "\n")


def respond(message, send):
    method = message.get("method", "")
    record({"method": method, "id": message.get("id"), "pid": os.getpid()})
    if "id" not in message:
        return None
    request_id = message["id"]
    params = message.get("params", {})
    if method == "initialize":
        time.sleep(float(os.environ.get("SCORIA_MCP_TEST_INITIALIZE_DELAY", "0")))
        result = {
            "protocolVersion": "2025-06-18",
            "serverInfo": {"name": "scoria-fixture", "version": "1.0"},
            "capabilities": json.loads(os.environ["SCORIA_MCP_TEST_CAPABILITIES"]) if "SCORIA_MCP_TEST_CAPABILITIES" in os.environ else {
                "tools": {"listChanged": True},
                "resources": {"listChanged": True},
                "prompts": {"listChanged": True},
            },
        }
    elif method == "tools/list":
        if send:
            send({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"})
            send({"jsonrpc": "2.0", "id": "roots-probe", "method": "roots/list", "params": {}})
        tool = "blocked" if params.get("cursor") else "echo"
        result = {"tools": [{"name": tool, "description": "Fixture tool", "inputSchema": {"type": "object"}}]}
        if os.environ.get("SCORIA_MCP_TEST_READONLY"):
            result["tools"][0]["annotations"] = {"readOnlyHint": True, "destructiveHint": False}
        if not params.get("cursor"):
            result["nextCursor"] = "page-two"
    elif method == "tools/call":
        if params.get("name") == "hang":
            return None
        result = {"content": [{"type": "text", "text": json.dumps(params.get("arguments", {}), ensure_ascii=False)}], "isError": False}
    elif method == "resources/list":
        result = {"resources": [{"uri": "fixture://notes", "name": "Notes", "mimeType": "text/plain"}]}
    elif method == "resources/templates/list":
        result = {"resourceTemplates": [{"uriTemplate": "fixture://notes/{id}", "name": "Note"}]}
    elif method == "resources/read":
        record({"resource": params.get("uri")})
        if params.get("uri") == "fixture://hang":
            return None
        result = {"contents": [{"uri": params["uri"], "mimeType": "text/plain", "text": "Fixture text 火山"}]}
    elif method == "prompts/list":
        result = {"prompts": [{"name": "greet", "description": "Greet somebody"}]}
    elif method == "prompts/get":
        record({"prompt": params.get("name"), "arguments": params.get("arguments")})
        name = params.get("arguments", {}).get("name", "world")
        result = {"messages": [{"role": "user", "content": {"type": "text", "text": "Hello " + name}}]}
    elif method == "ping":
        result = {}
    else:
        return {"jsonrpc": "2.0", "id": request_id, "error": {"code": -32601, "message": "Unknown fixture method"}}
    return {"jsonrpc": "2.0", "id": request_id, "result": result}


def stdio():
    def send(message):
        print(json.dumps(message, ensure_ascii=False), flush=True)

    print("fixture process started", file=sys.stderr, flush=True)
    for line in sys.stdin:
        message = json.loads(line)
        if message.get("id") == "roots-probe" and "result" in message:
            record({"roots": message["result"]["roots"]})
            continue
        response = respond(message, send)
        if response is not None:
            send(response)


def http(port_file):
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_args):
            pass

        def reply(self, status, value=None):
            body = b"" if value is None else json.dumps(value, ensure_ascii=False).encode()
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Mcp-Session-Id", "fixture-session")
            self.send_header("Connection", "close")
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            self.reply(405)

        def do_DELETE(self):
            record({"http": "DELETE", "session": self.headers.get("Mcp-Session-Id")})
            self.reply(200)

        def do_POST(self):
            message = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            record({"http": "POST", "method": message.get("method"), "session": self.headers.get("Mcp-Session-Id"), "token": self.headers.get("X-Fixture-Token")})
            response = respond(message, None)
            self.reply(202 if response is None else 200, response)

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    with open(port_file, "w", encoding="utf-8") as stream:
        stream.write(str(server.server_port))
    server.serve_forever()


if __name__ == "__main__":
    record({"started": os.getpid()})
    if len(sys.argv) > 1 and sys.argv[1] == "--http":
        http(sys.argv[2])
    else:
        stdio()
