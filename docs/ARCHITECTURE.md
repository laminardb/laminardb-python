# Architecture

## System Overview

```
┌─────────────────────────────────────────────────────┐
│                   Python Application                 │
│                                                      │
│  import laminardb                                    │
│  db = laminardb.open("mydb")                         │
│  db.insert("sensors", pandas_df)                     │
│  result = db.query("SELECT 1 + 1 AS answer")        │
│  df = result.to_pandas()                             │
└──────────────────────┬──────────────────────────────┘
                       │  Python C API (PyO3 0.28)
┌──────────────────────▼──────────────────────────────┐
│              laminardb (Rust cdylib)                  │
│                                                      │
│  ┌─────────┐ ┌────────────┐ ┌──────────────────┐    │
│  │ lib.rs  │ │ error.rs   │ │ conversion.rs    │    │
│  │ entry   │ │ exceptions │ │ Python ↔ Arrow   │    │
│  └─────────┘ └────────────┘ └──────────────────┘    │
│                                                      │
│  ┌──────────────┐ ┌──────────┐ ┌──────────────┐    │
│  │connection.rs │ │ query.rs │ │ writer.rs    │    │
│  │ Connection   │ │ Result   │ │ Streaming    │    │
│  └──────────────┘ └──────────┘ └──────────────┘    │
│                                                      │
│  ┌────────────────┐ ┌───────────────────────┐       │
│  │subscription.rs │ │ async_support.rs      │       │
│  │ Query batches  │ │ Tokio + asyncio       │       │
│  └────────────────┘ └───────────────────────┘       │
│                                                      │
│  ┌──────────────────────┐ ┌──────────────┐          │
│  │stream_subscription.rs│ │ execute.rs   │          │
│  │ Named stream subs    │ │ DDL/DML      │          │
│  └──────────────────────┘ └──────────────┘          │
│                                                      │
│  ┌──────────┐ ┌──────────┐ ┌──────────────┐        │
│  │config.rs │ │catalog.rs│ │ metrics.rs   │        │
│  │ Config   │ │ Catalog  │ │ Pipeline DAG │        │
│  └──────────┘ └──────────┘ └──────────────┘        │
│                                                      │
│  ┌──────────┐ ┌───────────┐ ┌─────────────┐        │
│  │ ai.rs    │ │topology.rs│ │checkpoint.rs│        │
│  │ Models   │ │ Migration │ │ Checkpoints │        │
│  └──────────┘ └───────────┘ └─────────────┘        │
└──────────────────────┬──────────────────────────────┘
                       │  Rust crate API
┌──────────────────────▼──────────────────────────────┐
│              laminar-db (Rust)                        │
│          Streaming SQL database engine               │
└─────────────────────────────────────────────────────┘
```

## Module Responsibilities

| Module | Responsibility |
|---|---|
| `lib.rs` | Module entry point, top-level `open()`/`connect()` functions, class registration |
| `error.rs` | Exception hierarchy, core error → Python error mapping |
| `conversion.rs` | All Python ↔ Arrow type conversions (input + output) |
| `connection.rs` | `Connection` pyclass with all database operations |
| `writer.rs` | `Writer` pyclass for repeated inserts into one source |
| `query.rs` | `QueryResult` pyclass with multi-format export |
| `reader.rs` | `Reader`: cancellable reads of a query or named stream, shared by every subscription class |
| `subscription.rs` | `Subscription` pyclass for one query's result batches (sync) |
| `async_support.rs` | `block_on()` over the shared Tokio runtime, `AsyncSubscription` for asyncio |
| `callback.rs` | `CallbackSubscription` and its background thread |
| `stream_subscription.rs` | Framed sync/async named-stream subscriptions and `SubscriptionFrame` |
| `execute.rs` | `ExecuteResult` pyclass for DDL/DML introspection |
| `config.rs` | `LaminarConfig` pyclass for database configuration |
| `ai.rs` | `AiConfig`, `AiModel`, `AiProvider`: the models behind the `ai_*` SQL functions |
| `checkpoint.rs` | `CheckpointResult`, `CheckpointStats` |
| `topology.rs` | Topology migration receipts and declarations |
| `process_function.rs` | Start and stop of the Python workers of process functions |
| `catalog.rs` | Source, sink, stream, view, query and connector info types |
| `metrics.rs` | `PipelineMetrics`, `PipelineTopology`, per-source/stream metrics |

## Data Flow

### Input (Python → LaminarDB)

```
Python Object (dict, DataFrame, RecordBatch, JSON, CSV)
    │
    ▼ conversion.rs: python_to_batches()
Arrow RecordBatch[]
    │
    ▼ writer.rs: push_batches(), detached from the interpreter
laminar_db::UntypedSourceHandle::push_arrow()
```

### Output (LaminarDB → Python)

```
laminar_db::QueryHandle
    │
    ▼ reader.rs: RunningQuery
Arrow RecordBatch[] + Schema
    │
    ▼ conversion.rs: batches_to_*()
Python Object (PyArrow Table, Pandas DF, Polars DF, dicts)
```

## Thread Safety Model

- All `#[pyclass]` types are `Send + Sync` for free-threaded Python (3.13t/3.14t)
- `Connection` holds the `Arc<LaminarDB>` and the workers of its process functions in one `Mutex<Option<...>>`, and clones the `Arc` out before each call, so calls run concurrently and `close()` never waits for one
- Subscriptions share one `Reader`: an async mutex admits one read at a time, and a cancellation token ends the read in progress
- Every blocking core call goes through `block_on()`, which detaches from the interpreter; calls that do not wait use `py.detach()`
- Named-stream batches retain the core subscription lease for the lifetime of the Python result
- Blocking calls and Python awaitables share the `pyo3-async-runtimes` Tokio runtime, which starts on first use

## Error Handling Strategy

```
LaminarError (base)
├── ConnectionError    ← ApiError::Connection
├── QueryError         ← ApiError::Query
├── IngestionError     ← ApiError::Ingestion
├── SchemaError        ← ApiError::Schema
├── SubscriptionError  ← ApiError::Subscription
├── StreamError        ← DbError pipeline failures
│   └── TopologyMigrationNotStartedError
├── CheckpointError    ← DbError checkpoint failures
└── ConnectorError     ← DbError connector failures
```

The `IntoPyResult` trait converts `ApiError` and `DbError`, and sets the numeric `code`.

## Performance Considerations

1. **Zero-copy exports**: Arrow PyCapsule interface (`__arrow_c_stream__`) is tried first
2. **LTO + strip**: Release builds use link-time optimization and symbol stripping
