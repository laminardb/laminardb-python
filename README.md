# laminardb

[![PyPI](https://img.shields.io/pypi/v/laminardb)](https://pypi.org/project/laminardb/)
[![CI](https://github.com/laminardb/laminardb-python/actions/workflows/ci.yml/badge.svg)](https://github.com/laminardb/laminardb-python/actions/workflows/ci.yml)
[![Python 3.11+](https://img.shields.io/pypi/pyversions/laminardb)](https://pypi.org/project/laminardb/)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

Python bindings for the [LaminarDB](https://github.com/laminardb/laminardb) streaming SQL database. Built with Rust and Apache Arrow for zero-copy performance.

```python
import laminardb

conn = laminardb.open(":memory:")
conn.execute("CREATE SOURCE sensors (ts BIGINT, device VARCHAR, value DOUBLE)")
conn.insert("sensors", [
    {"ts": 1, "device": "sensor_a", "value": 42.0},
    {"ts": 2, "device": "sensor_b", "value": 43.5},
])

result = conn.sql("SELECT * FROM sensors WHERE value > 42.0")
result.show()           # print table
df = result.df()        # pandas DataFrame
pl_df = result.pl()     # polars DataFrame
table = result.arrow()  # pyarrow Table
conn.close()
```

## Installation

```bash
pip install laminardb                # core
pip install laminardb[pandas]        # + pandas & pyarrow
pip install laminardb[polars]        # + polars
```

Requires **Python 3.11+**. Wheels: Linux x86_64, macOS ARM64, Windows x86_64.

## Core Concepts

Data flows through **sources** (ingest) → **streams** (transform via continuous SQL) → **sinks** (output). See the [LaminarDB docs](https://github.com/laminardb/laminardb) for the full SQL reference.

## Connection

```python
conn = laminardb.open(":memory:")                           # in-memory
conn = laminardb.open("mydb")                               # the name does not select storage
conn = laminardb.connect(":memory:")                         # alias for open(":memory:")

config = laminardb.LaminarConfig(storage_dir="data", checkpoint_interval_ms=5000)
conn = laminardb.open("mydb", config=config)

with laminardb.open(":memory:") as conn:   # context manager (auto-closes)
    ...

async with laminardb.open(":memory:") as conn:  # async context manager
    ...
```

`LaminarConfig` also sets the delivery guarantee, restart policy, checkpoint object store
(`object_store_url="s3://bucket/prefix"`; also `gs://` and `abfss://`), memory and row limits, and
`${NAME}` values for connector options. The [type stubs](python/laminardb/_laminardb.pyi) document
every option.

**Properties:** `is_closed`, `last_fault`, `pipeline_state`, `pipeline_watermark`, `total_events_processed`, `source_count`, `sink_count`, `active_query_count`, `is_checkpoint_enabled`

## Data Ingestion

All `insert()` calls return the number of rows inserted.

```python
conn.insert("t", {"ts": 1, "val": 1.0})                   # single dict
conn.insert("t", [{"ts": 1, "val": 1.0}, {"ts": 2, "val": 2.0}])  # list of dicts
conn.insert("t", {"ts": [1, 2], "val": [1.0, 2.0]})       # columnar dict
conn.insert("t", pandas_df)                                 # pandas DataFrame
conn.insert("t", polars_df)                                 # polars DataFrame
conn.insert("t", pa_table)                                  # pyarrow RecordBatch/Table
conn.insert("t", arrow_capsule)                             # __arrow_c_stream__ (zero-copy)
conn.insert_json("t", '[{"ts": 1, "val": 1.0}]')           # JSON string
conn.insert_csv("t", "ts,val\n1,1.0\n")                    # CSV string
```

### Streaming writer

```python
with conn.writer("sensors") as w:
    w.insert({"ts": 1, "device": "a", "value": 42.0})
    w.watermark(1)          # advance event-time watermark
    print(w.name)           # "sensors"
    print(w.schema)         # pyarrow.Schema
    print(w.current_watermark)
    print(w.pending, w.capacity, w.is_backpressured)
```

Each insert reaches the source at once. An insert into a full queue raises `IngestionError`: slow down
while `is_backpressured`, or create the source `WITH ('buffer_size' = '65536')`. The default holds 2048
batches.

SQL columns used by `WATERMARK FOR` or event-time window functions must be
declared as `TIMESTAMP`. The writer's explicit watermark value remains an epoch
millisecond integer.

## Query Results

```python
result = conn.sql("SELECT * FROM sensors")  # or conn.query(...)

result.num_rows, result.num_columns, result.columns, result.schema, len(result)

# Export
result.to_pandas()    # pandas.DataFrame          result.df()          # alias
result.to_polars()    # polars.DataFrame          result.pl()          # alias
result.to_arrow()     # pyarrow.Table             result.arrow()       # alias
result.to_dicts()     # dict[str, list]           result.to_df()       # auto-detect
result.fetchall()     # list[tuple]               result.fetchone()    # tuple | None
result.fetchmany(10)  # list[tuple]               result.show()        # print (20 rows)
result.pl(lazy=True)  # polars.LazyFrame
result.__arrow_c_stream__()  # zero-copy PyCapsule

for row in result:    # iterate as tuples
    ts, device, value = row

# Stream large results in batches
for batch in conn.stream("SELECT * FROM sensors"):
    batch.to_pandas()
```

## DDL & Sources

```python
conn.execute("CREATE SOURCE metrics (ts BIGINT, value DOUBLE)")  # SQL
conn.create_table("metrics", {"ts": "int64", "value": "float64"})  # Python dict schema
conn.create_table("logs", pa.schema([("ts", pa.int64())]))  # PyArrow schema

exec_result = conn.execute("CREATE SOURCE s (id BIGINT)")
exec_result.result_type   # "ddl" | "query" | "rows_affected" | "metadata" | "topology_migration"
exec_result.ddl_type      # "CREATE SOURCE"
exec_result.ddl_object    # "s"
int(exec_result)          # rows affected
exec_result.to_query_result()  # QueryResult | None

conn.list_tables()        # source names (alias: conn.tables())
conn.schema("sensors")    # pyarrow.Schema
conn.explain("SELECT 1")  # query plan, one "key: value" line per property
conn.stats("sensors")     # per-source statistics dict
```

## AI Functions

`ai_classify`, `ai_sentiment`, `ai_embed`, `ai_extract`, `ai_complete`, `ai_summarize`,
`ai_translate` and `ai_gen` run a model on each row of a stream:

```python
import os

import laminardb
from laminardb import AiConfig, AiModel, AiProvider, LaminarConfig

ai = AiConfig(
    models={
        "writer": AiModel.remote("anthropic", "claude-haiku-5-5", ["complete", "summarize"]),
        "scorer": AiModel.local("hf:onnx-community/finbert", ["sentiment"]),
    },
    providers={"anthropic": AiProvider.anthropic(os.environ["ANTHROPIC_API_KEY"])},
    defaults={"summarize": "writer", "sentiment": "scorer"},
    model_cache_dir="models",
)
conn = laminardb.open("news", config=LaminarConfig(ai=ai))
conn.execute("CREATE SOURCE headlines (id BIGINT, text VARCHAR)")
conn.execute("CREATE STREAM scored AS SELECT id, text, ai_sentiment(text) AS score FROM headlines")
conn.execute("CREATE STREAM summaries AS SELECT id, score, ai_summarize(text) AS summary FROM scored")
```

- A stream can call one AI function, as a top-level column of its `SELECT`. The result is `NULL` when the
  call fails; `SELECT * FROM laminar.ai_calls` shows each call and `laminar.models` the configured models.
- Give each task you use a model in `defaults`. LaminarDB 0.47.0 rejects named arguments such as
  `model => 'writer'` in `CREATE STREAM`, so `ai_classify` works with local models only: a remote one
  needs `labels => ...`.
- `AiProvider.openai(key, base_url=...)` reaches any server that speaks the OpenAI API.
- Local models serve `classify`, `sentiment` and `embed`. They need ONNX Runtime 1.24 or newer: set
  `ORT_DYLIB_PATH` if the library is not on the system search path.

## Process Functions

A process function keeps state and event-time timers for each key of a source. Write it as a class in a
file of its own with [`laminardb-process`](https://pypi.org/project/laminardb-process/), and build its
manifest after every edit:

```bash
pip install 'laminardb[process]'
laminardb-process build handler.py   # writes handler.manifest.json beside it
```

```python
conn.execute("""
    CREATE SOURCE events (key VARCHAR NOT NULL, amount BIGINT NOT NULL, ts TIMESTAMP NOT NULL,
        WATERMARK FOR ts AS ts - INTERVAL '5' SECOND)
""")
conn.register_process_function("handler.py", source="events", output="totals")
conn.start()
sub = conn.subscribe_stream("totals")
```

Register it before `start()`. The function runs in a worker process, which the connection stops when it
closes. A lost worker is replaced at most five times in a minute; after that the pipeline fails, and
`close()` raises the reason. State and timers are part of a checkpoint.

## Subscriptions

To follow new rows, create a stream and subscribe to it by name.

### Named stream subscriptions

```python
conn.execute("CREATE STREAM alerts AS SELECT * FROM sensors WHERE value > 40")
sub = conn.subscribe_stream("alerts")
sub.schema                            # pyarrow.Schema

# Framed API: preserves both data and durable checkpoint progress.
frame = sub.try_next_frame()          # SubscriptionFrame | None
frame = sub.next_frame()              # blocking
frame = sub.next_frame_timeout(1000)  # timeout in milliseconds
if frame is not None and frame.is_batch:
    frame.batch.df()
elif frame is not None:               # checkpoint barrier
    print(frame.epoch, frame.checkpoint_id, frame.through_sequence)

# Batch-only compatibility API: checkpoint barriers are skipped.
batch = sub.try_next()                # non-blocking
batch = sub.next()                    # blocking (indefinite)
try:
    batch = sub.next_timeout(1000)    # blocking with timeout (ms)
except laminardb.SubscriptionError:   # raises on timeout
    pass
sub.cancel()

# Async variant:
sub = await conn.subscribe_stream_async("alerts")
frame = await sub.next_frame()
async for batch in sub:
    batch.df()
sub.cancel()
```

`subscribe_stream*()` also take `filter="qty > 100"`, and `as_of_epoch=` or `after_sequence=` to
resume after a barrier's `epoch` or a frame's `sequence`. Resuming needs a stream that keeps history:
`CREATE STREAM alerts AS SELECT ... WITH ('retain_history' = '64mb')`.

A subscription to a materialized view delivers the view's current rows first, then each change. Rows of
an aggregating view carry a `__weight` column: positive for an added row, negative for a removed one.

### Callback subscriptions

```python
handle = conn.subscribe_stream_callback("alerts", lambda b: print(b.to_dicts()))
handle.is_active    # bool
handle.cancel()     # stop receiving
handle.wait()       # block until callback thread finishes
```

### One query's result, batch by batch

`subscribe()`, `subscribe_async()` and `subscribe_callback()` take SQL. They run it once over the rows
present now, deliver its result batches as they are produced, and end:

```python
for batch in conn.subscribe("SELECT * FROM sensors"):
    batch.to_pandas()

async for batch in await conn.subscribe_async("SELECT * FROM sensors"):
    batch.to_pandas()

conn.subscribe_callback("SELECT * FROM sensors", lambda b: print(b.to_dicts())).wait()
```

## Pipeline Control

```python
conn.start()                    # start the streaming pipeline
conn.stop()                     # stop it; start() runs it again
conn.shutdown()                 # drain in-flight events and stop for good
conn.cancel_query(query_id)     # cancel a running query
conn.last_fault                 # why the pipeline last failed, or None
```

### Checkpoints

```python
config = laminardb.LaminarConfig(
    storage_dir="data",
    checkpoint_interval_ms=10_000,              # or manual_checkpoints=True
    delivery_guarantee="at-least-once",         # needs replayable sources, such as Kafka
    restart_policy=laminardb.RestartPolicy(),   # restart a failed pipeline from its checkpoint
)

result = conn.checkpoint()      # CheckpointResult: checkpoint_id, epoch, duration_ms
stats = conn.checkpoint_stats() # CheckpointStats | None

# Materialized views as of one checkpoint, not their live rows
rows = conn.query_committed("SELECT * FROM positions")
rows.epoch, rows.checkpoint_id, rows.taken_at_ms
conn.query_committed("SELECT * FROM positions", at_least_epoch=result.epoch)
```

### Changing a checkpointed pipeline

A reopened database continues from its last checkpoint only if it is given the definitions the
checkpoint was taken with. `declare_topology()` turns any difference into a migration, which keeps the
state of every object it leaves alone:

```python
conn = laminardb.open("mydb", config=config)
if conn.declare_topology(definitions).status != "migrated":   # a script of CREATE statements
    conn.execute(definitions)
conn.start()
```

Change a running database with a script of `CREATE` and `DROP` statements:

```python
receipt = conn.migrate_topology("CREATE STREAM large AS SELECT * FROM trades WHERE qty > 100")
[(o.name, o.change) for o in receipt.objects]   # "kept", "added" or "removed"
```

To change an object's definition, drop it in one migration and create it in the next: it starts empty.
`abandon_topology_migration()` undoes a migration while the pipeline is stopped and has not yet
committed a checkpoint. All of this needs checkpoints in a local directory, not an object store.

## Catalog & Metrics

```python
# Catalog
conn.list_tables()    # alias: tables()
conn.list_streams()   # alias: materialized_views()
conn.list_sinks()

for s in conn.sources():    print(s.name, s.schema, s.watermark_column)  # SourceInfo
for s in conn.streams():    print(s.name, s.sql)                         # StreamInfo
for s in conn.sinks():      print(s.name)                                # SinkInfo
for v in conn.materialized_view_info(): print(v.name, v.sql, v.state)    # MaterializedViewInfo
for c in conn.connectors(): print(c.name, c.is_source, c.is_sink)        # ConnectorInfo
for q in conn.queries():    print(q.id, q.sql, q.active)                 # QueryInfo

# Pipeline metrics
m = conn.metrics()          # PipelineMetrics
m.total_events_ingested, m.total_events_emitted, m.total_events_dropped
m.total_cycles, m.uptime_secs, m.state, m.pipeline_watermark
m.mv_updates, m.mv_bytes_stored

for sm in conn.all_source_metrics():   # SourceMetrics
    print(sm.name, sm.total_events, sm.utilization, sm.is_backpressured, sm.watermark)
for stm in conn.all_stream_metrics():  # StreamMetrics
    print(stm.name, stm.total_events, stm.sql)

# Topology (DAG)
topo = conn.topology()
for node in topo.nodes:   print(f"[{node.node_type}] {node.name}")  # PipelineNode
for edge in topo.edges:   print(f"{edge.from_node} --> {edge.to_node}")  # PipelineEdge
```

## Error Handling

All exceptions inherit from `LaminarError` and carry a numeric `.code` attribute.

```python
try:
    conn.query("INVALID SQL")
except laminardb.QueryError as e:
    print(e, e.code)
```

| Exception | When raised |
|-----------|------------|
| `LaminarError` | Base class |
| `ConnectionError` | Connection closed or cannot be opened |
| `QueryError` | SQL syntax errors, missing tables |
| `IngestionError` | Data insertion failures, type mismatches |
| `SchemaError` | Schema conflicts, table already exists |
| `SubscriptionError` | Subscription failures, timeouts |
| `StreamError` | Pipeline failures |
| `TopologyMigrationNotStartedError` | A `StreamError`: the migration in `.receipt` was recorded, but its pipeline did not start |
| `CheckpointError` | Checkpoint operation failures |
| `ConnectorError` | External connector failures |

Error codes: `laminardb.codes.CONNECTION_CLOSED` (101), `TABLE_NOT_FOUND` (200), `QUERY_FAILED` (400), `SUBSCRIPTION_TIMEOUT` (502), and [more](python/laminardb/_laminardb.pyi).

## Python Wrapper Types

Convenience types in `laminardb.types`:

| Type | Description |
|------|-------------|
| `Column(name, type, nullable)` | Frozen dataclass for column metadata |
| `Schema` | Wraps `pyarrow.Schema` with `columns`, `names`, indexing |
| `Metrics` | Wraps `PipelineMetrics` with `events_per_second`, `uptime_secs`, `state` |
| `ChangeRow` | Dict-like row with `.op` and `to_dict()` |
| `ChangeEvent` | Iterable batch of `ChangeRow`s with `df()`, `pl()`, `arrow()` |
| `MaterializedView` | Stream wrapper with `query()`, `subscribe()`, `schema()` |

```python
mv = laminardb.mv(conn, "alerts")
mv.query().show()
handle = mv.subscribe(handler=lambda e: [print(r["device"]) for r in e])
```

## Building from Source

```bash
git clone https://github.com/laminardb/laminardb-python.git
cd laminardb-python
git clone --branch v0.47.0 https://github.com/laminardb/laminardb.git  # inside this repository
python -m venv .venv && source .venv/bin/activate  # .venv\Scripts\activate on Windows
pip install maturin && maturin develop --extras dev
```

**Prerequisites:** Rust 1.95+, Python 3.11+, cmake, pkg-config, libclang-dev (Linux)

Wheels include every connector except the ones behind these opt-in Cargo features, for
`maturin develop --features ...`: `cloud-all` (S3, Azure and GCS tables for Delta Lake and Iceberg),
`delta-lake-unity`, `delta-lake-glue`, `kafka-zstd`, `fix` and `fpml`.

```bash
pytest tests/ -v               # tests
cargo fmt --check              # formatting
cargo clippy -- -D warnings    # lints
mypy python/laminardb --strict # type checking
```

## Contributing

See the [LaminarDB](https://github.com/laminardb/laminardb) main repository for contribution guidelines and the full SQL reference.

## License

MIT — see [LICENSE](LICENSE) for details.
