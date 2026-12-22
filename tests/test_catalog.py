"""Tests for catalog info classes (SourceInfo, SinkInfo, StreamInfo, QueryInfo)."""

import pytest

import laminardb


class TestSourceInfo:
    def test_sources_returns_list(self, db):
        sources = db.sources()
        assert isinstance(sources, list)

    def test_sources_contains_created_source(self, db):
        sources = db.sources()
        names = [s.name for s in sources]
        assert "sensors" in names

    def test_source_info_properties(self, db):
        sources = db.sources()
        sensor = next(s for s in sources if s.name == "sensors")
        assert sensor.name == "sensors"
        # watermark_column may or may not be set
        assert sensor.watermark_column is None or isinstance(
            sensor.watermark_column, str
        )

    def test_source_info_schema(self, db):
        pytest.importorskip("pyarrow")
        sources = db.sources()
        sensor = next(s for s in sources if s.name == "sensors")
        schema = sensor.schema
        field_names = [schema.field(i).name for i in range(len(schema))]
        assert "ts" in field_names
        assert "device" in field_names
        assert "value" in field_names

    def test_source_info_repr(self, db):
        sources = db.sources()
        sensor = next(s for s in sources if s.name == "sensors")
        r = repr(sensor)
        assert "SourceInfo" in r
        assert "sensors" in r


class TestSinkInfo:
    def test_sinks_returns_list(self, db):
        sinks = db.sinks()
        assert isinstance(sinks, list)


class TestStreamInfo:
    def test_streams_returns_list(self, db):
        streams = db.streams()
        assert isinstance(streams, list)


class TestQueryInfo:
    def test_queries_returns_list(self, db):
        queries = db.queries()
        assert isinstance(queries, list)


class TestCatalogAfterClose:
    def test_sources_after_close_raises(self, tmp_path):
        conn = laminardb.open(str(tmp_path / "test.db"))
        conn.close()
        with pytest.raises(laminardb.ConnectionError, match="closed"):
            conn.sources()

    def test_sinks_after_close_raises(self, tmp_path):
        conn = laminardb.open(str(tmp_path / "test.db"))
        conn.close()
        with pytest.raises(laminardb.ConnectionError, match="closed"):
            conn.sinks()

    def test_streams_after_close_raises(self, tmp_path):
        conn = laminardb.open(str(tmp_path / "test.db"))
        conn.close()
        with pytest.raises(laminardb.ConnectionError, match="closed"):
            conn.streams()

    def test_queries_after_close_raises(self, tmp_path):
        conn = laminardb.open(str(tmp_path / "test.db"))
        conn.close()
        with pytest.raises(laminardb.ConnectionError, match="closed"):
            conn.queries()


class TestMaterializedViews:
    @pytest.fixture
    def view_db(self, db):
        db.execute(
            "CREATE MATERIALIZED VIEW peaks AS "
            "SELECT device, MAX(value) AS peak FROM sensors GROUP BY device"
        )
        return db

    def test_info(self, view_db):
        (view,) = view_db.materialized_view_info()
        assert view.name == "peaks"
        assert "MAX(value)" in view.sql
        assert view.state == "Running"

    def test_schema(self, view_db):
        assert view_db.schema("peaks").names == ["device", "peak"]

    def test_schema_of_a_stream_created_before_its_source(self, db):
        db.execute("CREATE STREAM early AS SELECT id FROM late_source")
        with pytest.raises(laminardb.LaminarError, match="late_source"):
            db.schema("early")
        db.create_table("late_source", {"id": "int64"})
        assert db.schema("early").names == ["id"]

    def test_unknown_schema(self, db):
        with pytest.raises(laminardb.SchemaError) as exc_info:
            db.schema("missing")
        assert exc_info.value.code == laminardb.codes.TABLE_NOT_FOUND


def test_connectors(db):
    connectors = db.connectors()
    sources = {connector.name for connector in connectors if connector.is_source}
    sinks = {connector.name for connector in connectors if connector.is_sink}
    assert {"kafka", "postgres-cdc", "rabbitmq", "ibmmq"} <= sources
    assert {"kafka", "delta-lake", "rabbitmq", "ibmmq"} <= sinks
    kafka = next(connector for connector in connectors if connector.name == "kafka")
    assert any(option.required for option in kafka.options)
