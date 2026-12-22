"""Tests for true named-stream subscriptions (StreamSubscription / AsyncStreamSubscription)."""

import asyncio
import queue
from concurrent.futures import ThreadPoolExecutor

import pytest

import laminardb


@pytest.fixture
def conn(tmp_path):
    """A connection with a source and a named stream."""
    c = laminardb.open(str(tmp_path / "stream_sub_test.db"))
    c.create_table(
        "events",
        {"id": "int64", "msg": "string"},
    )
    c.execute("CREATE STREAM filtered AS SELECT * FROM events WHERE id > 0")
    c.start()
    yield c
    c.close()


class TestStreamSubscription:
    def test_checkpoint_barrier_frame(self, tmp_path):
        config = laminardb.LaminarConfig(
            storage_dir=str(tmp_path / "storage"),
            checkpoint_interval_ms=60_000,
        )
        db = laminardb.open("barrier_test", config=config)
        sub = None
        try:
            db.create_table("events", {"id": "int64", "msg": "string"})
            db.execute("CREATE STREAM filtered AS SELECT * FROM events")
            db.start()
            sub = db.subscribe_stream("filtered")
            db.insert("events", {"id": 1, "msg": "hello"})

            batch_frame = sub.next_frame_timeout(2000)
            assert batch_frame is not None and batch_frame.is_batch

            checkpoint = db.checkpoint()
            barrier = sub.next_frame_timeout(2000)
            assert barrier is not None
            assert barrier.kind == "barrier"
            assert barrier.is_barrier
            assert not barrier.is_batch
            assert barrier.batch is None
            assert barrier.epoch == checkpoint.checkpoint_id
            assert barrier.checkpoint_id == checkpoint.checkpoint_id
            assert isinstance(barrier.sequence, int)
            assert isinstance(barrier.through_sequence, int)
            assert "kind='barrier'" in repr(barrier)
        finally:
            if sub is not None:
                sub.cancel()
            db.close()

    def test_subscribe_stream_creates_active_sub(self, conn):
        sub = conn.subscribe_stream("filtered")
        assert sub.is_active
        sub.cancel()

    def test_subscribe_stream_has_schema(self, conn):
        sub = conn.subscribe_stream("filtered")
        schema = sub.schema
        assert schema is not None
        sub.cancel()

    def test_cancel_subscription(self, conn):
        sub = conn.subscribe_stream("filtered")
        assert sub.is_active
        sub.cancel()
        assert not sub.is_active

    def test_double_cancel_is_safe(self, conn):
        sub = conn.subscribe_stream("filtered")
        sub.cancel()
        sub.cancel()  # should not raise

    def test_try_next_after_cancel(self, conn):
        sub = conn.subscribe_stream("filtered")
        sub.cancel()
        result = sub.try_next()
        assert result is None

    def test_try_next_no_data(self, conn):
        sub = conn.subscribe_stream("filtered")
        # No data inserted yet, try_next should return None
        result = sub.try_next()
        assert result is None
        sub.cancel()

    def test_try_next_frame_no_data(self, conn):
        sub = conn.subscribe_stream("filtered")
        assert sub.try_next_frame() is None
        sub.cancel()

    def test_next_frame_timeout_no_data(self, conn):
        sub = conn.subscribe_stream("filtered")
        with pytest.raises(laminardb.SubscriptionError, match="timeout"):
            sub.next_frame_timeout(100)
        sub.cancel()

    def test_next_timeout_no_data(self, conn):
        sub = conn.subscribe_stream("filtered")
        # No data inserted, timeout raises SubscriptionError
        with pytest.raises(laminardb.SubscriptionError, match="timeout"):
            sub.next_timeout(100)
        sub.cancel()

    def test_repr_active(self, conn):
        sub = conn.subscribe_stream("filtered")
        assert "active" in repr(sub)
        sub.cancel()

    def test_repr_after_cancel(self, conn):
        sub = conn.subscribe_stream("filtered")
        sub.cancel()
        assert "cancelled" in repr(sub)

    def test_schema_after_cancel_raises(self, conn):
        sub = conn.subscribe_stream("filtered")
        sub.cancel()
        with pytest.raises(RuntimeError, match="cancelled"):
            _ = sub.schema

    def test_iter_protocol(self, conn):
        sub = conn.subscribe_stream("filtered")
        assert iter(sub) is sub
        sub.cancel()

    def test_context_manager(self, conn):
        with conn.subscribe_stream("filtered") as sub:
            assert sub.is_active
        assert not sub.is_active

    def test_context_manager_cancels_on_exception(self, conn):
        with pytest.raises(ValueError):
            with conn.subscribe_stream("filtered") as sub:
                raise ValueError("test")
        assert not sub.is_active

    def test_subscribe_stream_with_data(self, conn):
        sub = conn.subscribe_stream("filtered")
        conn.insert("events", {"id": 1, "msg": "hello"})
        assert sub.next_timeout(5000).num_rows == 1
        sub.cancel()

    def test_subscription_batch_frame(self, conn):
        sub = conn.subscribe_stream("filtered")
        conn.insert("events", {"id": 1, "msg": "hello"})
        frame = sub.next_frame_timeout(2000)
        assert isinstance(frame, laminardb.SubscriptionFrame)
        assert frame.kind == "batch"
        assert frame.is_batch
        assert not frame.is_barrier
        assert isinstance(frame.sequence, int)
        assert frame.batch is not None
        assert frame.batch.num_rows > 0
        assert frame.epoch is None
        assert frame.checkpoint_id is None
        assert frame.through_sequence is None
        assert "kind='batch'" in repr(frame)
        sub.cancel()


class TestAsyncStreamSubscription:
    @pytest.mark.asyncio
    async def test_subscribe_stream_async(self, conn):
        sub = await conn.subscribe_stream_async("filtered")
        assert sub.is_active
        sub.cancel()

    @pytest.mark.asyncio
    async def test_async_cancel(self, conn):
        sub = await conn.subscribe_stream_async("filtered")
        assert sub.is_active
        sub.cancel()
        assert not sub.is_active

    @pytest.mark.asyncio
    async def test_async_repr_active(self, conn):
        sub = await conn.subscribe_stream_async("filtered")
        assert "active" in repr(sub)
        sub.cancel()

    @pytest.mark.asyncio
    async def test_async_repr_after_cancel(self, conn):
        sub = await conn.subscribe_stream_async("filtered")
        sub.cancel()
        assert "cancelled" in repr(sub)

    @pytest.mark.asyncio
    async def test_async_schema(self, conn):
        sub = await conn.subscribe_stream_async("filtered")
        schema = sub.schema
        assert schema is not None
        sub.cancel()

    @pytest.mark.asyncio
    async def test_async_schema_after_cancel_raises(self, conn):
        sub = await conn.subscribe_stream_async("filtered")
        sub.cancel()
        with pytest.raises(RuntimeError, match="cancelled"):
            _ = sub.schema

    @pytest.mark.asyncio
    async def test_async_try_next_no_data(self, conn):
        sub = await conn.subscribe_stream_async("filtered")
        # No data inserted yet, try_next should return None
        result = sub.try_next()
        assert result is None
        sub.cancel()

    @pytest.mark.asyncio
    async def test_async_try_next_frame_no_data(self, conn):
        sub = await conn.subscribe_stream_async("filtered")
        assert sub.try_next_frame() is None
        sub.cancel()

    @pytest.mark.asyncio
    async def test_async_try_next_after_cancel(self, conn):
        sub = await conn.subscribe_stream_async("filtered")
        sub.cancel()
        result = sub.try_next()
        assert result is None

    @pytest.mark.asyncio
    async def test_async_next_timeout_no_data(self, conn):
        sub = await conn.subscribe_stream_async("filtered")
        # No data inserted, timeout raises SubscriptionError
        with pytest.raises(laminardb.SubscriptionError, match="timeout"):
            sub.next_timeout(100)
        sub.cancel()

    @pytest.mark.asyncio
    async def test_async_subscribe_stream_with_data(self, conn):
        sub = await conn.subscribe_stream_async("filtered")
        conn.insert("events", {"id": 1, "msg": "hello"})
        assert sub.next_timeout(5000).num_rows == 1
        sub.cancel()

    @pytest.mark.asyncio
    async def test_async_subscription_batch_frame(self, conn):
        sub = await conn.subscribe_stream_async("filtered")
        conn.insert("events", {"id": 1, "msg": "hello"})
        frame = await sub.next_frame()
        assert isinstance(frame, laminardb.SubscriptionFrame)
        assert frame.is_batch
        assert frame.batch is not None
        assert frame.batch.num_rows > 0
        sub.cancel()

    @pytest.mark.asyncio
    async def test_async_context_manager(self, conn):
        async with await conn.subscribe_stream_async("filtered") as sub:
            assert sub.is_active
        assert not sub.is_active


class TestSubscriptionOptions:
    def test_filter(self, conn):
        with conn.subscribe_stream("filtered", filter="id > 10") as sub:
            conn.insert("events", [{"id": 1, "msg": "low"}, {"id": 11, "msg": "high"}])
            assert sub.next_timeout(5000).fetchall() == [(11, "high")]

    def test_resume_after_a_sequence(self, conn):
        conn.stop()
        conn.execute(
            "CREATE STREAM replayable AS SELECT * FROM events WITH ('retain_history' = '1mb')"
        )
        conn.start()
        with conn.subscribe_stream("replayable") as sub:
            conn.insert("events", {"id": 1, "msg": "first"})
            seen = sub.next_frame_timeout(5000)
            conn.insert("events", {"id": 2, "msg": "second"})
            assert sub.next_frame_timeout(5000)
        with conn.subscribe_stream("replayable", after_sequence=seen.sequence) as resumed:
            assert resumed.next_timeout(5000).fetchall() == [(2, "second")]

    def test_history_not_retained(self, conn):
        with conn.subscribe_stream("filtered") as sub:
            for row_id in (1, 2):
                conn.insert("events", {"id": row_id, "msg": "hello"})
                assert sub.next_timeout(5000)
        with pytest.raises(laminardb.SubscriptionError, match="retained") as exc_info:
            conn.subscribe_stream("filtered", after_sequence=0)
        assert exc_info.value.code == laminardb.codes.SUBSCRIPTION_FAILED

    def test_start_options_conflict(self, conn):
        with pytest.raises(ValueError):
            conn.subscribe_stream("filtered", as_of_epoch=1, after_sequence=1)


class TestMaterializedViewSubscription:
    @pytest.fixture
    def view_conn(self, tmp_path):
        with laminardb.open(str(tmp_path)) as c:
            c.create_table("trades", {"symbol": "string", "qty": "int64"})
            c.execute(
                "CREATE MATERIALIZED VIEW positions AS "
                "SELECT symbol, SUM(qty) AS qty FROM trades GROUP BY symbol"
            )
            c.start()
            with c.subscribe_stream("positions") as sub:
                c.insert("trades", {"symbol": "A", "qty": 10})
                assert sub.next_timeout(5000)
            yield c

    def test_current_rows_come_before_changes(self, view_conn):
        with view_conn.subscribe_stream("positions") as sub:
            assert sub.next_timeout(5000).fetchall() == [("A", 10, 1)]
            view_conn.insert("trades", {"symbol": "A", "qty": 5})
            assert sorted(sub.next_timeout(5000).fetchall()) == [("A", 10, -1), ("A", 15, 1)]

    def test_change_events_tell_deletes_from_inserts(self, view_conn):
        view = laminardb.mv(view_conn, "positions")
        events = queue.Queue()
        handle = view.subscribe(events.put)
        events.get(timeout=5)
        view_conn.insert("trades", {"symbol": "A", "qty": 5})
        changes = {(row.op, row["qty"]) for row in events.get(timeout=5)}
        handle.cancel()
        handle.wait()
        assert changes == {("Delete", 10), ("Insert", 15)}


class TestCancelWhileWaiting:
    """Cancelling must not wait for the next batch to arrive."""

    def test_blocked_thread_wakes(self, conn):
        sub = conn.subscribe_stream("filtered")
        with ThreadPoolExecutor() as pool:
            waiting = pool.submit(sub.next)
            with pytest.raises(TimeoutError):
                waiting.result(timeout=0.2)
            sub.cancel()
            assert waiting.result(timeout=5) is None

    @pytest.mark.asyncio
    async def test_pending_iteration_ends(self, conn):
        sub = await conn.subscribe_stream_async("filtered")
        waiting = asyncio.ensure_future(sub.__anext__())
        await asyncio.sleep(0.1)
        sub.cancel()
        with pytest.raises(StopAsyncIteration):
            await asyncio.wait_for(waiting, timeout=5)

    @pytest.mark.asyncio
    async def test_cancelled_task_leaves_the_subscription_usable(self, conn):
        async with await conn.subscribe_stream_async("filtered") as sub:
            with pytest.raises(asyncio.TimeoutError):
                await asyncio.wait_for(sub.next_frame(), timeout=0.1)
            conn.insert("events", {"id": 1, "msg": "hello"})
            frame = await asyncio.wait_for(sub.next_frame(), timeout=5)
            assert frame.batch.fetchall() == [(1, "hello")]
