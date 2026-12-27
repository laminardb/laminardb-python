# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.47.0] - 2026-12-27

Updates the LaminarDB core from 0.46.1 to 0.47.0.

### Added

- `register_process_function()` runs a Python function with state and event-time timers for each key.
  Write the function with the package `laminardb-process`, which `pip install laminardb[process]` adds.
- MongoDB CDC reads sharded clusters exactly-once from MongoDB 8.0, and copies a sharded collection
  first with `snapshot.mode=initial`.
- MongoDB CDC runs exactly-once with `change.time.idle.advance` and `event.time.idle.column`.

### Changed

- The files source reads files that are ready at the same time in path order. The order was random.
- MongoDB CDC stops when its collection is resharded, unsharded or moved.

### Fixed

- A window could stay open after its source went quiet.
- On Windows, a pipeline stopped when another program had one of its checkpoint files open for a moment.

## [0.46.1] - 2026-12-22

Updates the LaminarDB core from 0.30.0 to 0.46.1.

### Added

- AI functions (`ai_sentiment()`, `ai_complete()`, `ai_embed()` and others) over the Anthropic API,
  OpenAI-compatible APIs and local ONNX models: `LaminarConfig(ai=AiConfig(...))`.
- `query_committed()` reads materialized views as of one committed checkpoint.
- `migrate_topology()`, `declare_topology()` and `abandon_topology_migration()` change a checkpointed
  pipeline and keep the state of what they leave alone.
- `TopologyMigrationNotStartedError`, a `StreamError` with the `receipt` of a migration whose pipeline
  did not start.
- `stop()`, `last_fault` and `RestartPolicy`, which restarts a failed pipeline from its checkpoint.
- `checkpoint_stats()`, `checkpoint(timeout_ms=...)`, and `epoch`, `duration_ms` and
  `continuation_error` on `CheckpointResult`.
- `filter`, `as_of_epoch` and `after_sequence` on `subscribe_stream*()`.
- `materialized_view_info()` and `connectors()`; `pending`, `capacity` and `is_backpressured` on
  `Writer`.
- `LaminarConfig` options for manual checkpoints, checkpoint object stores, the delivery guarantee,
  memory and row limits, event-time limits and connector variables.
- RabbitMQ and IBM MQ connectors, and the opt-in Cargo features `iceberg-gcs`, `iceberg-azure`,
  `kafka-zstd`, `fix` and `fpml`.

### Changed

- **Breaking:** the core cannot restore checkpoints taken by 0.30. Start with an empty checkpoint
  directory.
- **Breaking:** a reopened database continues from its checkpoint only with the definitions the
  checkpoint was taken with. Change them with `declare_topology()` or `migrate_topology()`.
- **Breaking:** a subscription to a materialized view delivers the view's current rows once, then
  changes; it delivered all rows again on each update. Rows of an aggregating view carry `__weight`, and
  `ChangeRow.op` is `"Delete"` for removed rows.
- **Breaking:** the Kafka source options `include.metadata` and `include.headers` are now
  `metadata.columns`, and Delta Lake rejects S3 DynamoDB locking options.
- `query_stream()` on a materialized view returns the view's rows instead of re-running its SQL.
- Errors keep their `code` everywhere, including for a closed connection or writer. A failed checkpoint
  raises `CheckpointError`, and `close()` raises when the shutdown fails.
- Calls from different threads on one connection run concurrently.
- Arrow 59.3, `pyo3-arrow` 0.18.

### Fixed

- `cancel()` no longer blocks until the next batch arrives, and wakes a thread or task that waits.
- Callback subscriptions no longer poll every millisecond, and `wait()` raises when called from the
  subscription's own callback.
- A cancelled `asyncio` read no longer loses the next batch.
- A connection that is dropped without `close()` shuts its database down, once no writer or
  named-stream subscription uses it. Its checkpoint directory stayed locked until the process exited.
- `explain()` returns the plan's values, not only their names.
- `QueryResult.__arrow_c_stream__()` can be called without a requested schema.
- `fetchall()`, `fetchone()`, `fetchmany()` and iteration keep columns that share a name.
- `schema()` reports why it failed instead of always "Table not found".
- The documentation called `subscribe(sql)`, `subscribe_async(sql)` and `subscribe_callback(sql)`
  continuous. They deliver the result of one query and end.
- The source distribution contains the patched crates the build needs.

## [0.30.0] - 2026-08-27

### Added

- Named-stream `SubscriptionFrame` support for data batches and durable
  checkpoint barriers, including synchronous, timeout, non-blocking, and
  asynchronous frame reads.
- Pipeline materialized-view metrics: `mv_updates` and `mv_bytes_stored`.
- NATS, OpenTelemetry, file, and MongoDB CDC connector features.

### Changed

- Updated the LaminarDB core to 0.30.0, Arrow to 58.4, PyO3 to 0.28, and
  `pyo3-arrow` to 0.17; the minimum Rust version is now 1.95.
- Named-stream batch-only iteration remains compatible but skips checkpoint
  barriers; frame-aware applications should use `next_frame*()`.
- `StreamMetrics` now reports `name`, `total_events`, and `sql`, matching the
  current core metrics model.
- Blocking bindings use PyO3's `py.detach()` API.
- Windows MSVC builds use the Rust toolchain's bundled `rust-lld` linker.
- DataFrame and Arrow ingestion reorders columns by declared name and
  normalizes compatible string representations and timestamp precisions to the
  declared source schema.
- Checkpoint failures are surfaced as `CheckpointError`; manual checkpoints
  require a started pipeline with a stream coordinator.

### Removed

- Obsolete MySQL CDC and legacy Delta feature flags.
- `PipelineMetrics.last_cycle_duration_ns` and obsolete stream queue/watermark
  fields removed by the core metrics API.

## [0.15.0] - 2026-02-22

### Added

- **All connectors enabled**: Kafka, WebSocket, PostgreSQL CDC, PostgreSQL sink, MySQL CDC, Delta Lake, Iceberg, Parquet Lookup
- **DuckDB-style API** on `QueryResult`:
  - `df()`, `pl(lazy=False)`, `arrow()` — DataFrame conversion aliases
  - `fetchall()`, `fetchone()`, `fetchmany(size)` — row-oriented fetch methods
  - `show(max_rows=20)` — terminal preview
  - `_repr_html_()` — Jupyter notebook HTML rendering
  - `__len__()`, `__iter__()` — `len(result)` and `for row in result`
- **DuckDB-style API** on `Connection`:
  - `sql(query)` — alias for `query()`
  - `tables()` — alias for `list_tables()`
  - `materialized_views()` — alias for `list_streams()`
  - `explain(query)` — query execution plan
  - `stats(table)` — table statistics as dict
- **New exceptions**: `StreamError`, `CheckpointError`, `ConnectorError` (all subclass `LaminarError`)
- **Python wrapper types** (`laminardb.types`):
  - `Schema`, `Column`, `TableStats`, `Watermark`, `CheckpointStatus`, `Metrics`
  - `ChangeRow`, `ChangeEvent` — structured change data capture
  - `MaterializedView` — high-level stream wrapper with `query()`, `subscribe()`, `schema()`
- **Module-level functions**: `laminardb.sql()`, `laminardb.execute()`, `laminardb.mv()` with thread-safe default connection
- **Aliases**: `Config = LaminarConfig`, `BatchWriter = Writer`
- **Benchmarks**: ingestion, query, and streaming throughput benchmarks
- **Examples**: `quickstart.py` (DuckDB-style API), `streaming_analytics.py` (MaterializedView pattern)

### Fixed

- CI workflows now clone the laminardb monorepo for local path dependencies
- CI test matrix updated to Python 3.11+ (matches abi3-py311 build target)
- `maturin develop` in CI now runs inside a virtualenv
- `schema()` and `query()` now work correctly for streams

### Changed

- Minimum Python version is now **3.11** (was 3.10) to match the `abi3-py311` stable ABI target

## [0.1.0] - 2026-02-08

### Added

- **Connection management**: `open(path)` and `connect(uri)` with context manager support
- **Configuration**: `LaminarConfig` with `buffer_size`, `storage_dir`, `checkpoint_interval_ms`
- **Schema operations**: `create_table()`, `list_tables()`, `list_streams()`, `list_sinks()`, `schema()`, `execute()`
- **Data ingestion** from 10 input types:
  - Python dicts (single row, list of rows, columnar)
  - pandas DataFrame, polars DataFrame
  - pyarrow RecordBatch, pyarrow Table
  - JSON string (`insert_json()`), CSV string (`insert_csv()`)
  - Any object implementing `__arrow_c_stream__` (zero-copy)
- **Streaming writer** with context manager, `insert()`, `flush()`, `close()`, `watermark()`, `current_watermark`
- **SQL queries** with `query()` and streaming `stream()` iterator
- **ExecuteResult**: rich DDL/DML introspection with `result_type`, `ddl_type`, `ddl_object`, `rows_affected`, `int()`, `bool()` coercion
- **Result export** to 6 output formats:
  - `to_arrow()` → pyarrow.Table
  - `to_pandas()` → pandas.DataFrame
  - `to_polars()` → polars.DataFrame
  - `to_dicts()` → columnar dict
  - `to_df()` → auto-detect best library
  - `__arrow_c_stream__` → zero-copy Arrow PyCapsule
- **Subscriptions**: sync (`subscribe()`) and async (`subscribe_async()`) continuous queries
  - Iterator/async iterator protocols
  - `try_next()` non-blocking poll (sync)
  - `is_active` property, `cancel()` method
- **Named stream subscriptions**: `subscribe_stream()` / `subscribe_stream_async()` with schema access, `next_timeout(ms)`, `try_next()`
- **Catalog introspection**: `sources()`, `sinks()`, `streams()`, `queries()` returning typed info objects
- **Pipeline control**: `start()`, `shutdown()`, `checkpoint()`, `cancel_query()`
- **Pipeline metrics**: `metrics()`, `topology()`, `source_metrics()`, `stream_metrics()`, per-source/stream observability
- **Connection properties**: `is_closed`, `pipeline_state`, `pipeline_watermark`, `total_events_processed`, `source_count`, `sink_count`, `active_query_count`, `is_checkpoint_enabled`
- **Async context manager**: `async with conn as db: ...`
- **Exception hierarchy**: `LaminarError` base with `ConnectionError`, `QueryError`, `IngestionError`, `SchemaError`, `SubscriptionError`
- **Error codes**: numeric `.code` attribute on all exceptions, `laminardb.codes` module with 44 constants
- **PEP 561 type stubs** with `py.typed` marker (800+ lines, passes `mypy --strict`)
- **GIL release** on all blocking operations via `py.allow_threads()`
- **Free-threaded Python** support (all pyclasses are `Send + Sync`)
- **CI/CD pipeline**: lint, test (Python 3.11-3.13), type check, multi-platform wheel builds
- **PyPI trusted publishing** via OIDC

### Platform Support

- Linux x86_64, aarch64
- macOS x86_64, aarch64 (Apple Silicon)
- Windows x86_64

[Unreleased]: https://github.com/laminardb/laminardb-python/compare/v0.47.0...HEAD
[0.47.0]: https://github.com/laminardb/laminardb-python/compare/v0.46.1...v0.47.0
[0.46.1]: https://github.com/laminardb/laminardb-python/compare/v0.30.0...v0.46.1
[0.30.0]: https://github.com/laminardb/laminardb-python/compare/v0.18.13...v0.30.0
[0.15.0]: https://github.com/laminardb/laminardb-python/compare/v0.1.0...v0.15.0
[0.1.0]: https://github.com/laminardb/laminardb-python/releases/tag/v0.1.0
