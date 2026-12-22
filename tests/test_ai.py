"""Tests for the ``ai_*`` SQL functions, served by a local OpenAI-compatible HTTP server."""

import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import pytest

import laminardb
from laminardb import AiConfig, AiModel, AiProvider, LaminarConfig


@pytest.fixture
def openai_server():
    """A chat endpoint that answers "0.75"; yields its URL and the requests it received."""
    requests = []

    class Handler(BaseHTTPRequestHandler):
        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            requests.append((self.path, self.headers["Authorization"], body))
            answer = json.dumps(
                {"choices": [{"message": {"role": "assistant", "content": "0.75"}}]}
            ).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(answer)))
            self.end_headers()
            self.wfile.write(answer)

        def log_message(self, *args):
            pass

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=server.serve_forever)
    thread.start()
    yield f"http://127.0.0.1:{server.server_port}/v1", requests
    server.shutdown()
    thread.join()
    server.server_close()


def test_default_model_serves_a_stream(openai_server):
    base_url, requests = openai_server
    ai = AiConfig(
        {"scorer": AiModel.remote("stub", "scorer-1", ["sentiment"])},
        providers={"stub": AiProvider.openai("test-key", base_url=base_url)},
        defaults={"sentiment": "scorer"},
    )
    with laminardb.open("ai", config=LaminarConfig(ai=ai)) as conn:
        conn.create_table("posts", {"text": "string"})
        conn.execute("CREATE STREAM scored AS SELECT text, ai_sentiment(text) AS score FROM posts")
        conn.start()
        with conn.subscribe_stream("scored") as scored:
            conn.insert("posts", {"text": "up 4% today"})
            assert scored.next_timeout(10_000).fetchall() == [("up 4% today", 0.75)]
        assert conn.query("SELECT * FROM laminar.models").num_rows == 1
        assert conn.query("SELECT * FROM laminar.ai_calls").num_rows == 1
        # A connection with the same configuration has its own call log.
        with laminardb.open("other", config=LaminarConfig(ai=ai)) as other:
            assert other.query("SELECT * FROM laminar.ai_calls").num_rows == 0

    path, authorization, body = requests[0]
    assert path == "/v1/chat/completions"
    assert authorization == "Bearer test-key"
    assert body["model"] == "scorer-1"


def test_ai_function_without_models_fails(db):
    db.execute("CREATE STREAM scored AS SELECT ai_sentiment(device) AS label FROM sensors")
    with pytest.raises(laminardb.LaminarError, match="model"):
        db.start()


def test_unknown_task_is_rejected():
    with pytest.raises(ValueError, match="predict"):
        AiModel.remote("stub", "scorer-1", ["predict"])


@pytest.mark.parametrize(
    ("model", "defaults", "message"),
    [
        (AiModel.remote("missing", "x", ["complete"]), {}, "unknown provider"),
        (AiModel.local("hf:org/model", ["embed"]), {}, "model_cache_dir"),
        (AiModel.remote("p", "x", ["complete"]), {"sentiment": "m"}, "sentiment"),
    ],
)
def test_inconsistent_config_is_rejected(model, defaults, message):
    with pytest.raises(ValueError, match=message):
        AiConfig({"m": model}, providers={"p": AiProvider.anthropic("key")}, defaults=defaults)


def test_repr_hides_the_api_key():
    provider = AiProvider.anthropic("secret-key")
    config = AiConfig({"m": AiModel.remote("p", "x", ["complete"])}, providers={"p": provider})
    assert "secret-key" not in repr(provider) + repr(config) + repr(LaminarConfig(ai=config))
