"""Tests for data ingestion in all supported formats."""

import pytest

import laminardb
from conftest import requires_pandas, requires_polars, requires_pyarrow


class TestDictIngestion:
    def test_insert_single_dict(self, db, sample_data):
        count = db.insert("sensors", sample_data["row"])
        assert count == 1

    def test_insert_list_of_dicts(self, db, sample_data):
        count = db.insert("sensors", sample_data["rows"])
        assert count == 3

    def test_insert_columnar_dict(self, db, sample_data):
        count = db.insert("sensors", sample_data["columnar"])
        assert count == 3


class TestStringIngestion:
    def test_insert_json(self, db, sample_data):
        count = db.insert_json("sensors", sample_data["json"])
        assert count == 1

    def test_insert_csv(self, db, sample_data):
        count = db.insert_csv("sensors", sample_data["csv"])
        assert count == 2


@requires_pandas
class TestPandasIngestion:
    def test_insert_pandas_dataframe(self, db, sample_data):
        import pandas as pd

        df = pd.DataFrame(sample_data["rows"])
        count = db.insert("sensors", df)
        assert count == 3

    def test_insert_casts_timestamp_precision(self, db):
        import pandas as pd

        db.execute("CREATE SOURCE event_times (ts TIMESTAMP, value DOUBLE)")
        df = pd.DataFrame(
            {
                "ts": pd.to_datetime(["2026-08-27T12:00:00.123456"]),
                "value": [1.0],
            }
        )
        assert db.insert("event_times", df) == 1


@requires_polars
class TestPolarsIngestion:
    def test_insert_polars_dataframe(self, db, sample_data):
        import polars as pl

        df = pl.DataFrame(sample_data["rows"])
        count = db.insert("sensors", df)
        assert count == 3


@requires_pyarrow
class TestPyArrowIngestion:
    def test_insert_record_batch(self, db):
        import pyarrow as pa

        batch = pa.record_batch(
            {
                "ts": [1, 2],
                "device": ["a", "b"],
                "value": [1.0, 2.0],
            }
        )
        count = db.insert("sensors", batch)
        assert count == 2

    def test_insert_pyarrow_table(self, db):
        import pyarrow as pa

        table = pa.table(
            {
                "ts": [1, 2, 3],
                "device": ["a", "b", "c"],
                "value": [1.0, 2.0, 3.0],
            }
        )
        count = db.insert("sensors", table)
        assert count == 3

    def test_insert_casts_large_string_to_declared_varchar(self, db):
        import pyarrow as pa

        table = pa.table(
            {
                "ts": pa.array([1], type=pa.int64()),
                "device": pa.array(["a"], type=pa.large_string()),
                "value": pa.array([1.0], type=pa.float64()),
            }
        )
        assert db.insert("sensors", table) == 1

    def test_insert_reorders_columns_by_name(self, db):
        import pyarrow as pa

        table = pa.table(
            {
                "value": pa.array([1.0], type=pa.float64()),
                "device": pa.array(["a"], type=pa.string()),
                "ts": pa.array([1], type=pa.int64()),
            }
        )
        assert db.insert("sensors", table) == 1

    def test_insert_rejects_missing_declared_column(self, db):
        import pyarrow as pa

        table = pa.table(
            {
                "other": pa.array([1], type=pa.int64()),
                "device": pa.array(["a"], type=pa.string()),
                "value": pa.array([1.0], type=pa.float64()),
            }
        )
        with pytest.raises(laminardb.IngestionError, match="missing column 'ts'"):
            db.insert("sensors", table)


class TestIngestionErrors:
    def test_insert_unsupported_type(self, db):
        with pytest.raises(TypeError):
            db.insert("sensors", 42)

    def test_insert_empty_list(self, db):
        with pytest.raises(TypeError):
            db.insert("sensors", [])

    @pytest.mark.parametrize("separator", ["\n", "\n\n", " "])
    def test_insert_json_objects(self, db, separator):
        rows = ['{"ts": 1, "device": "a", "value": 1.5}', '{"value": 2, "ts": 2, "device": null}']
        assert db.insert_json("sensors", separator.join(rows)) == 2

    def test_text_input_is_split_into_batches(self, db):
        rows = "".join(f'{{"ts": {ts}, "device": "a", "value": 1.5}}\n' for ts in range(1025))
        assert db.insert_json("sensors", rows) == 1025
        assert db.writer("sensors").pending == 2

    def test_insert_invalid_json(self, db):
        with pytest.raises(laminardb.IngestionError):
            db.insert_json("sensors", "not valid json")


class TestWriter:
    def test_writer_context_manager(self, db, sample_data):
        with db.writer("sensors") as w:
            w.insert(sample_data["row"])
            w.insert(sample_data["row"])
        # data is flushed on exit

    def test_writer_explicit_flush(self, db, sample_data):
        writer = db.writer("sensors")
        writer.insert(sample_data["row"])
        writer.flush()  # flush returns 0 (no row count from flush)
        writer.close()

    def test_writer_batch_insert(self, db, sample_data):
        with db.writer("sensors") as w:
            w.insert(sample_data["rows"])
            w.flush()

    @requires_pandas
    def test_writer_casts_pandas_schema(self, db, sample_data):
        import pandas as pd

        with db.writer("sensors") as writer:
            writer.insert(pd.DataFrame(sample_data["rows"]))


class TestWriterProperties:
    def test_writer_name(self, db):
        with db.writer("sensors") as w:
            assert w.name == "sensors"

    @requires_pyarrow
    def test_writer_schema(self, db):
        import pyarrow as pa

        with db.writer("sensors") as w:
            schema = w.schema
            assert isinstance(schema, pa.Schema)
            field_names = [schema.field(i).name for i in range(len(schema))]
            assert "ts" in field_names
            assert "value" in field_names

    def test_writer_watermark(self, db):
        with db.writer("sensors") as w:
            w.watermark(1000)
            assert w.current_watermark == 1000

    def test_writer_watermark_advances(self, db):
        with db.writer("sensors") as w:
            w.watermark(100)
            assert w.current_watermark == 100
            w.watermark(200)
            assert w.current_watermark == 200

    def test_writer_repr_open(self, db):
        with db.writer("sensors") as w:
            r = repr(w)
            assert "sensors" in r
            assert "open" in r

    def test_writer_repr_closed(self, db):
        writer = db.writer("sensors")
        writer.close()
        assert "closed" in repr(writer)

    def test_writer_name_after_close_raises(self, db):
        writer = db.writer("sensors")
        writer.close()
        with pytest.raises(laminardb.IngestionError):
            _ = writer.name

    def test_writer_schema_after_close_raises(self, db):
        writer = db.writer("sensors")
        writer.close()
        with pytest.raises(laminardb.IngestionError):
            _ = writer.schema
