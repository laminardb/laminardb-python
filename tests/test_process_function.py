"""Tests for register_process_function()."""

import os
import subprocess
import sys
import time

import pytest

import laminardb

HANDLER = '''
import os
from pathlib import Path

import pyarrow as pa
from laminardb_process import ActivationRows, Changes, KeyedRows, ProcessFunction

Path(__file__).with_name("worker.pid").write_text(str(os.getpid()))


class RunningTotal(ProcessFunction):
    function_id = "running_total"
    pipeline_state_id = "binding_test"
    input_schema = pa.schema([
        pa.field("key", pa.utf8(), nullable=False),
        pa.field("amount", pa.int64(), nullable=False),
        pa.field("ts", pa.timestamp("us"), nullable=False),
    ])
    output_schema = pa.schema([
        pa.field("key", pa.utf8(), nullable=False),
        pa.field("total", pa.int64(), nullable=False),
        pa.field("ts", pa.timestamp("us"), nullable=False),
    ])
    state_schema = pa.schema([pa.field("total", pa.int64())])
    key_columns = ("key",)
    event_time_column = "ts"
    output_event_time_column = "ts"

    def process_rows(self, call: KeyedRows) -> Changes:
        totals_by_key = call.state.column("total").to_pylist()
        totals = []
        for key, amount in zip(call.key_indices.to_pylist(), call.rows.column("amount").to_pylist()):
            totals_by_key[key] = (totals_by_key[key] or 0) + amount
            totals.append(totals_by_key[key])
        total = pa.array(totals, pa.int64())
        output = pa.record_batch(
            [call.rows.column("key"), total, call.rows.column("ts")], schema=self.output_schema)
        return Changes(
            output=ActivationRows(output),
            state=ActivationRows(pa.record_batch([total], schema=self.state_schema)))
'''

SOURCE = """
    CREATE SOURCE events (key VARCHAR NOT NULL, amount BIGINT NOT NULL, ts TIMESTAMP NOT NULL,
        WATERMARK FOR ts AS ts - INTERVAL '1' SECOND)
"""


def build(handler_file):
    subprocess.run([sys.executable, "-m", "laminardb_process", "build", str(handler_file)], check=True)


@pytest.fixture
def handler_file(tmp_path):
    """A handler file with its manifest beside it."""
    (tmp_path / "functions").mkdir()
    handler = tmp_path / "functions" / "handler.py"
    handler.write_text(HANDLER)
    build(handler)
    return handler


@pytest.fixture
def db(open_checkpointed):
    with open_checkpointed() as conn:
        conn.execute(SOURCE)
        yield conn


def insert(conn, amount, at_us):
    conn.execute(f"INSERT INTO events VALUES ('a', {amount}, {at_us})")


def next_total(subscription):
    return subscription.next_timeout(20_000).to_dicts()["total"]


def wait_until(condition):
    deadline = time.monotonic() + 30
    while not condition():
        assert time.monotonic() < deadline, "timed out"
        time.sleep(0.05)


def has_exited(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return True
    return False


def test_output_is_a_stream_and_state_survives_a_restart(open_checkpointed, handler_file, db):
    db.register_process_function(handler_file, source="events", output="totals")
    db.start()
    totals = db.subscribe_stream("totals")
    insert(db, 60, 100_000)
    assert next_total(totals) == [60]
    db.checkpoint()
    totals.cancel()
    db.close()

    with open_checkpointed() as restarted:
        restarted.execute(SOURCE)
        restarted.register_process_function(handler_file, source="events", output="totals")
        restarted.start()
        with restarted.subscribe_stream("totals") as totals:
            insert(restarted, 50, 200_000)
            assert next_total(totals) == [110]


@pytest.mark.skipif(os.name != "posix", reason="looks a process up by its id")
@pytest.mark.parametrize("stop", [laminardb.Connection.close, laminardb.Connection.shutdown])
def test_a_stopped_database_stops_the_worker(handler_file, db, stop):
    db.register_process_function(handler_file, source="events", output="totals")
    pid = int(handler_file.with_name("worker.pid").read_text())
    os.kill(pid, 0)
    stop(db)
    wait_until(lambda: has_exited(pid))


def test_closing_says_why_a_worker_was_given_up(handler_file, db):
    handler_file.write_text(HANDLER.replace("totals = []", "os._exit(3)"))
    build(handler_file)
    db.register_process_function(handler_file, source="events", output="totals")
    db.start()
    insert(db, 60, 100_000)
    wait_until(lambda: db.last_fault is not None)
    with pytest.raises(laminardb.LaminarError, match="after 5 restarts"):
        db.close()


@pytest.mark.skipif(os.name != "posix", reason="looks a process up by its id")
def test_a_failed_registration_stops_its_worker(handler_file, db):
    with pytest.raises(laminardb.LaminarError, match="nowhere"):
        db.register_process_function(handler_file, source="nowhere", output="totals")
    pid = int(handler_file.with_name("worker.pid").read_text())
    wait_until(lambda: has_exited(pid))


def test_a_handler_edited_after_the_build_is_refused(handler_file, db):
    handler_file.write_text(HANDLER + "\n# edited\n")
    with pytest.raises(laminardb.LaminarError, match="digest differs"):
        db.register_process_function(handler_file, source="events", output="totals")


def test_the_manifest_can_be_elsewhere(tmp_path, handler_file, db):
    manifest = handler_file.with_name("handler.manifest.json").rename(tmp_path / "running-total.json")
    db.register_process_function(
        str(handler_file), source="events", output="totals", manifest=str(manifest), timeout_ms=10_000)
    assert "totals" in db.list_streams()


def test_a_running_pipeline_is_refused(handler_file, db):
    db.start()
    with pytest.raises(laminardb.LaminarError, match="while its pipeline is active"):
        db.register_process_function(handler_file, source="events", output="totals")


def test_a_closed_connection_is_refused(handler_file, db):
    db.close()
    with pytest.raises(laminardb.ConnectionError, match="closed"):
        db.register_process_function(handler_file, source="events", output="totals")
