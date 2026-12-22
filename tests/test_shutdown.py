"""Tests for query control, shutdown, and async context manager."""

import asyncio
import threading
import time
from concurrent.futures import ThreadPoolExecutor

import pytest

import laminardb

from conftest import POSITIONS


class TestShutdown:
    def test_shutdown(self, tmp_path):
        conn = laminardb.open(str(tmp_path / "test.db"))
        conn.shutdown()
        conn.close()

    def test_shutdown_after_close_raises(self, tmp_path):
        conn = laminardb.open(str(tmp_path / "test.db"))
        conn.close()
        with pytest.raises(laminardb.ConnectionError, match="closed"):
            conn.shutdown()


class TestLifecycle:
    @pytest.fixture
    def running(self, db):
        db.execute("CREATE STREAM hot AS SELECT * FROM sensors WHERE value > 40")
        db.start()
        return db

    def test_stopped_pipeline_starts_again(self, running):
        running.stop()
        assert running.pipeline_state != "Running"
        running.start()
        assert running.pipeline_state == "Running"
        assert running.last_fault is None

    def test_close_while_another_thread_waits(self, running):
        subscription = running.subscribe_stream("hot")
        with ThreadPoolExecutor() as pool:
            waiting = pool.submit(subscription.next)
            running.close()
            with pytest.raises(laminardb.SubscriptionError, match="pipeline stopped"):
                waiting.result(timeout=5)

    def test_dropped_connection_releases_its_checkpoints(self, open_checkpointed):
        for _ in range(2):
            conn = open_checkpointed()
            conn.execute(POSITIONS)
            conn.start()
            del conn

    def test_connection_dropped_on_a_runtime_thread(self, open_checkpointed):
        released = threading.Event()

        def discard(*_args, **_kwargs):
            released.set()

        async def enter(conn):
            # The runtime thread that would deliver the connection drops it instead.
            asyncio.get_running_loop().call_soon_threadsafe = discard
            conn.__aenter__()

        conn = open_checkpointed()
        conn.execute(POSITIONS)
        conn.start()
        entering = enter(conn)
        del conn
        asyncio.run(entering)
        assert released.wait(timeout=5)
        for _ in range(50):
            try:
                with open_checkpointed() as reopened:
                    reopened.execute(POSITIONS)
                break
            except laminardb.LaminarError:  # still shutting down
                time.sleep(0.1)
        else:
            pytest.fail("the dropped connection kept its checkpoint directory")

    def test_subscription_and_writer_keep_their_connection(self):
        def open_pipeline():
            conn = laminardb.open("pipeline")
            conn.create_table("events", {"id": "int64"})
            conn.execute("CREATE STREAM copied AS SELECT * FROM events")
            conn.start()
            return conn.writer("events"), conn.subscribe_stream("copied")

        writer, subscription = open_pipeline()
        writer.insert({"id": 1})
        assert subscription.next_timeout(5000).fetchall() == [(1,)]


class TestCancelQuery:
    def test_cancel_query_invalid_id(self, db):
        with pytest.raises(laminardb.SchemaError, match="not found"):
            db.cancel_query(999999)

    def test_cancel_query_after_close_raises(self, tmp_path):
        conn = laminardb.open(str(tmp_path / "test.db"))
        conn.close()
        with pytest.raises(laminardb.ConnectionError, match="closed"):
            conn.cancel_query(1)


class TestAsyncContextManager:
    @pytest.mark.asyncio
    async def test_async_context_manager(self, tmp_path):
        conn = laminardb.open(str(tmp_path / "test.db"))
        async with conn as db:
            assert repr(db) == "Connection(open)"
        assert repr(conn) == "Connection(closed)"

    @pytest.mark.asyncio
    async def test_async_context_manager_with_operations(self, tmp_path):
        conn = laminardb.open(str(tmp_path / "test.db"))
        async with conn as db:
            db.create_table("events", {"id": "int64", "msg": "string"})
            db.insert("events", {"id": 1, "msg": "hello"})
            result = db.query("SELECT * FROM (VALUES (1, 'hello')) AS t(id, msg)")
            assert result.num_rows == 1
        assert conn.is_closed


class TestExportedTypes:
    """Verify all Phase 3-4 types are importable from laminardb."""

    def test_source_info_importable(self):
        assert hasattr(laminardb, "SourceInfo")

    def test_sink_info_importable(self):
        assert hasattr(laminardb, "SinkInfo")

    def test_stream_info_importable(self):
        assert hasattr(laminardb, "StreamInfo")

    def test_query_info_importable(self):
        assert hasattr(laminardb, "QueryInfo")

    def test_pipeline_node_importable(self):
        assert hasattr(laminardb, "PipelineNode")

    def test_pipeline_edge_importable(self):
        assert hasattr(laminardb, "PipelineEdge")

    def test_pipeline_topology_importable(self):
        assert hasattr(laminardb, "PipelineTopology")

    def test_pipeline_metrics_importable(self):
        assert hasattr(laminardb, "PipelineMetrics")

    def test_source_metrics_importable(self):
        assert hasattr(laminardb, "SourceMetrics")

    def test_stream_metrics_importable(self):
        assert hasattr(laminardb, "StreamMetrics")

    def test_subscription_frame_importable(self):
        assert hasattr(laminardb, "SubscriptionFrame")
