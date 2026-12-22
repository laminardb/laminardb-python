"""Shared fixtures for LaminarDB tests."""

import pytest

import laminardb

# ---------------------------------------------------------------------------
# Skip markers for optional dependencies
# ---------------------------------------------------------------------------

try:
    import pandas as pd

    HAS_PANDAS = True
except ImportError:
    HAS_PANDAS = False

try:
    import polars as pl

    HAS_POLARS = True
except ImportError:
    HAS_POLARS = False

try:
    import pyarrow as pa

    HAS_PYARROW = True
except ImportError:
    HAS_PYARROW = False

requires_pandas = pytest.mark.skipif(not HAS_PANDAS, reason="pandas not installed")
requires_polars = pytest.mark.skipif(not HAS_POLARS, reason="polars not installed")
requires_pyarrow = pytest.mark.skipif(not HAS_PYARROW, reason="pyarrow not installed")


# ---------------------------------------------------------------------------
# Fixtures
# ---------------------------------------------------------------------------


@pytest.fixture
def db(tmp_path):
    """Open a LaminarDB connection with a test source."""
    conn = laminardb.open(str(tmp_path / "test.db"))
    conn.create_table(
        "sensors",
        {"ts": "int64", "device": "string", "value": "float64"},
    )
    yield conn
    conn.close()


@pytest.fixture
def sample_data():
    """Sample sensor data in various formats."""
    return {
        "row": {"ts": 1, "device": "sensor_a", "value": 42.0},
        "rows": [
            {"ts": 1, "device": "sensor_a", "value": 42.0},
            {"ts": 2, "device": "sensor_b", "value": 43.5},
            {"ts": 3, "device": "sensor_a", "value": 44.1},
        ],
        "columnar": {
            "ts": [1, 2, 3],
            "device": ["sensor_a", "sensor_b", "sensor_a"],
            "value": [42.0, 43.5, 44.1],
        },
        "json": '[{"ts": 1, "device": "sensor_a", "value": 42.0}]',
        "csv": "ts,device,value\n1,sensor_a,42.0\n2,sensor_b,43.5\n",
    }


@pytest.fixture
async def async_db(tmp_path):
    """Open a LaminarDB connection for async tests."""
    conn = laminardb.open(str(tmp_path / "async_test.db"))
    conn.create_table(
        "sensors",
        {"ts": "int64", "device": "string", "value": "float64"},
    )
    yield conn
    conn.close()


POSITIONS = """
    CREATE SOURCE trades (symbol VARCHAR, qty BIGINT);
    CREATE MATERIALIZED VIEW positions AS
        SELECT symbol, SUM(qty) AS qty FROM trades GROUP BY symbol;
"""


@pytest.fixture
def open_checkpointed(tmp_path):
    """Opens connections that share one checkpoint directory."""

    def open_connection():
        config = laminardb.LaminarConfig(storage_dir=str(tmp_path), manual_checkpoints=True)
        return laminardb.open("positions", config=config)

    return open_connection


@pytest.fixture
def positions_db(open_checkpointed):
    """A running, checkpointed pipeline that sums trades into positions."""
    with open_checkpointed() as conn:
        conn.execute(POSITIONS)
        conn.start()
        yield conn


def trade(conn, qty):
    """Insert a trade and wait until the positions view holds it."""
    with conn.subscribe_stream("positions") as changes:
        while changes.try_next():  # the rows the view already holds
            pass
        conn.insert("trades", {"symbol": "A", "qty": qty})
        assert changes.next_timeout(5000)
