"""Type stubs for the laminardb native extension module."""

from __future__ import annotations

from collections.abc import AsyncIterator, Callable, Iterator, Mapping, Sequence
from os import PathLike
from types import TracebackType
from typing import TYPE_CHECKING, Any, Literal, Union

if TYPE_CHECKING:
    import pandas  # type: ignore[import-untyped]
    import polars
    import pyarrow  # type: ignore[import-untyped]

__version__: str

# Supported input types for data ingestion.
# Use insert_json()/insert_csv() for string-based ingestion.
DataInput = Union[
    dict[str, Any],
    list[dict[str, Any]],
    "pyarrow.RecordBatch",
    "pyarrow.Table",
    "pandas.DataFrame",
    "polars.DataFrame",
]

# ---------------------------------------------------------------------------
# Exceptions
# ---------------------------------------------------------------------------

class LaminarError(Exception):
    """Base exception for all LaminarDB errors."""
    code: int
    """Numeric error code (see laminardb.codes)."""
    ...

class ConnectionError(LaminarError):
    """Raised when a connection cannot be established or is closed."""
    ...

class QueryError(LaminarError):
    """Raised when a SQL query fails."""
    ...

class IngestionError(LaminarError):
    """Raised when data ingestion fails."""
    ...

class SchemaError(LaminarError):
    """Raised when a schema operation fails."""
    ...

class SubscriptionError(LaminarError):
    """Raised when a subscription operation fails."""
    ...

class StreamError(LaminarError):
    """Raised when the streaming pipeline fails."""
    ...

class TopologyMigrationNotStartedError(StreamError):
    """Raised when a topology migration was recorded but its pipeline did not start."""
    receipt: TopologyMigrationReceipt
    """The recorded migration."""
    ...

class CheckpointError(LaminarError):
    """Raised when a checkpoint operation fails."""
    ...

class ConnectorError(LaminarError):
    """Raised when a connector operation fails."""
    ...

# ---------------------------------------------------------------------------
# Error codes
# ---------------------------------------------------------------------------

class codes:
    """Error code constants for LaminarDB errors."""

    # Connection (100-199)
    CONNECTION_FAILED: int
    CONNECTION_CLOSED: int
    CONNECTION_IN_USE: int

    # Schema (200-299)
    TABLE_NOT_FOUND: int
    TABLE_EXISTS: int
    SCHEMA_MISMATCH: int
    INVALID_SCHEMA: int

    # Ingestion (300-399)
    INGESTION_FAILED: int
    WRITER_CLOSED: int
    BATCH_SCHEMA_MISMATCH: int

    # Query (400-499)
    QUERY_FAILED: int
    SQL_PARSE_ERROR: int
    QUERY_CANCELLED: int

    # Subscription (500-599)
    SUBSCRIPTION_FAILED: int
    SUBSCRIPTION_CLOSED: int
    SUBSCRIPTION_TIMEOUT: int

    # Internal (900-999)
    INTERNAL_ERROR: int
    SHUTDOWN: int

# ---------------------------------------------------------------------------
# Configuration
# ---------------------------------------------------------------------------

class RestartPolicy:
    """How often a failed pipeline restarts from its last checkpoint before it stays faulted.

    Allows ``max_restarts`` restarts within ``window_ms``, with an exponential backoff between
    ``initial_backoff_ms`` and ``max_backoff_ms``.
    """

    def __init__(
        self,
        *,
        max_restarts: int = 5,
        window_ms: int = 60_000,
        initial_backoff_ms: int = 500,
        max_backoff_ms: int = 30_000,
    ) -> None: ...

    @property
    def max_restarts(self) -> int: ...
    @property
    def window_ms(self) -> int: ...
    @property
    def initial_backoff_ms(self) -> int: ...
    @property
    def max_backoff_ms(self) -> int: ...

    def __repr__(self) -> str: ...

class AiProvider:
    """A hosted inference service. Its limits hold across every connection that uses it, and its API
    key never appears in ``repr()``.
    """

    @staticmethod
    def anthropic(
        api_key: str,
        *,
        base_url: str = "https://api.anthropic.com",
        max_concurrency: int = 8,
        requests_per_second: int | None = None,
    ) -> AiProvider:
        """The Anthropic Messages API."""
        ...

    @staticmethod
    def openai(
        api_key: str,
        *,
        base_url: str = "https://api.openai.com/v1",
        max_concurrency: int = 8,
        requests_per_second: int | None = None,
    ) -> AiProvider:
        """The OpenAI API, or any server that speaks it at ``base_url``."""
        ...

    def __repr__(self) -> str: ...

AiTask = Literal[
    "classify",
    "sentiment",
    "embed",
    "extract",
    "complete",
    "summarize",
    "translate",
    "gen",
]

class AiModel:
    """A model for the ``ai_*`` SQL functions, and the tasks it serves."""

    @staticmethod
    def remote(provider: str, model: str, tasks: Sequence[AiTask]) -> AiModel:
        """A model of the provider named ``provider`` in ``AiConfig(providers=...)``."""
        ...

    @staticmethod
    def local(source: str, tasks: Sequence[AiTask]) -> AiModel:
        """An ONNX model run in process, such as ``"hf:onnx-community/finbert"``.

        Serves the ``classify``, ``sentiment`` and ``embed`` tasks. Needs the ONNX Runtime
        library; set ``ORT_DYLIB_PATH`` if it is not on the library path.
        """
        ...

    def __repr__(self) -> str: ...

class AiConfig:
    """The models and providers behind the ``ai_*`` SQL functions.

    ``models`` and ``providers`` are keyed by name. ``defaults`` maps a task to the model that
    serves it, and every task a stream uses needs one. Local models are downloaded to
    ``model_cache_dir``. Connections opened with the same ``AiConfig`` share its loaded models and
    provider limits.
    """

    def __init__(
        self,
        models: Mapping[str, AiModel],
        *,
        providers: Mapping[str, AiProvider] = ...,
        defaults: Mapping[AiTask, str] = ...,
        model_cache_dir: str | PathLike[str] | None = None,
    ) -> None: ...

    def __repr__(self) -> str: ...

class LaminarConfig:
    """Configuration for a LaminarDB connection.

    An option left at ``None`` keeps the core's default.

    Args:
        buffer_size: Rows a connector returns per poll, up to 1024. ``CREATE SOURCE ... WITH
            ('buffer_size' = 'N')`` sizes the queue that inserts go to, 2048 batches by default.
        storage_dir: Directory for checkpoints.
        checkpoint_interval_ms: Take a checkpoint this often.
        manual_checkpoints: Take checkpoints only when ``Connection.checkpoint()`` is called.
        checkpoint_timeout_ms: Deadline of one checkpoint.
        recent_read_interval_ms: Checkpoint interval while a ``query_committed(recent=True)``
            call waits. Must be shorter than ``checkpoint_interval_ms``.
        object_store_url: Store checkpoints here, such as ``"s3://bucket/prefix"``, instead of
            in ``storage_dir``.
        object_store_options: Credentials and settings of the object store.
        delivery_guarantee: Defaults to ``"best-effort"``.
        restart_policy: Restart a failed pipeline from its last checkpoint. Without one it stays
            faulted.
        source_idle_timeout_ms: Stop waiting for the watermark of a source idle this long.
        event_time_max_future_skew_ms: Event times further ahead of the clock do not advance
            watermarks. 0 accepts any event time.
        temporal_join_idle_history_retention_ms: How long an idle temporal join keeps its
            history. Required by a pipeline with a temporal join.
        push_source_max_bytes: Memory limit of each source's insert queue.
        source_queue_max_bytes: Memory limit of the queue connectors share.
        datafusion_memory_limit_bytes: Memory limit of query execution.
        managed_state_max_bytes: Memory limit of the pipeline's operator state.
        materialized_view_max_rows: Row limit of each materialized view.
        materialized_view_max_bytes: Memory limit of each materialized view.
        reference_table_max_rows: Row limit of each reference table.
        reference_table_max_bytes: Memory limit of each reference table.
        config_vars: Values for ``${NAME}`` placeholders in connector options. A name that is not
            here is read from the environment.
        ai: Models for the ``ai_*`` SQL functions.

    ``object_store_options``, ``config_vars`` and ``ai`` can hold credentials, so they cannot be
    read back.
    """

    def __init__(
        self,
        *,
        buffer_size: int = 65536,
        storage_dir: str | None = None,
        checkpoint_interval_ms: int | None = None,
        manual_checkpoints: bool = False,
        checkpoint_timeout_ms: int | None = None,
        recent_read_interval_ms: int | None = None,
        object_store_url: str | None = None,
        object_store_options: Mapping[str, str] = ...,
        delivery_guarantee: Literal["best-effort", "at-least-once", "exactly-once"] | None = None,
        restart_policy: RestartPolicy | None = None,
        source_idle_timeout_ms: int | None = None,
        event_time_max_future_skew_ms: int | None = None,
        temporal_join_idle_history_retention_ms: int | None = None,
        push_source_max_bytes: int | None = None,
        source_queue_max_bytes: int | None = None,
        datafusion_memory_limit_bytes: int | None = None,
        managed_state_max_bytes: int | None = None,
        materialized_view_max_rows: int | None = None,
        materialized_view_max_bytes: int | None = None,
        reference_table_max_rows: int | None = None,
        reference_table_max_bytes: int | None = None,
        config_vars: Mapping[str, str] = ...,
        ai: AiConfig | None = None,
    ) -> None: ...

    @property
    def buffer_size(self) -> int: ...
    @property
    def storage_dir(self) -> str | None: ...
    @property
    def checkpoint_interval_ms(self) -> int | None: ...
    @property
    def manual_checkpoints(self) -> bool: ...
    @property
    def checkpoint_timeout_ms(self) -> int | None: ...
    @property
    def recent_read_interval_ms(self) -> int | None: ...
    @property
    def object_store_url(self) -> str | None: ...
    @property
    def delivery_guarantee(self) -> str | None: ...
    @property
    def restart_policy(self) -> RestartPolicy | None: ...
    @property
    def source_idle_timeout_ms(self) -> int | None: ...
    @property
    def event_time_max_future_skew_ms(self) -> int | None: ...
    @property
    def temporal_join_idle_history_retention_ms(self) -> int | None: ...
    @property
    def push_source_max_bytes(self) -> int | None: ...
    @property
    def source_queue_max_bytes(self) -> int | None: ...
    @property
    def datafusion_memory_limit_bytes(self) -> int | None: ...
    @property
    def managed_state_max_bytes(self) -> int | None: ...
    @property
    def materialized_view_max_rows(self) -> int | None: ...
    @property
    def materialized_view_max_bytes(self) -> int | None: ...
    @property
    def reference_table_max_rows(self) -> int | None: ...
    @property
    def reference_table_max_bytes(self) -> int | None: ...

    def __repr__(self) -> str: ...

# ---------------------------------------------------------------------------
# Checkpoints and topology migration
# ---------------------------------------------------------------------------

class CheckpointResult:
    """A committed checkpoint."""

    @property
    def checkpoint_id(self) -> int: ...
    @property
    def epoch(self) -> int: ...
    @property
    def duration_ms(self) -> int: ...
    @property
    def continuation_error(self) -> str | None:
        """Why the pipeline could not continue cleanly after the checkpoint, if it could not."""
        ...

    def __bool__(self) -> bool: ...
    def __int__(self) -> int: ...
    def __repr__(self) -> str: ...

class CheckpointStats:
    """Checkpoint performance of the running pipeline."""

    @property
    def completed(self) -> int: ...
    @property
    def failed(self) -> int: ...
    @property
    def last_duration_ms(self) -> int | None: ...
    @property
    def duration_p50_ms(self) -> int: ...
    @property
    def duration_p95_ms(self) -> int: ...
    @property
    def duration_p99_ms(self) -> int: ...
    @property
    def total_bytes_written(self) -> int: ...
    @property
    def current_phase(self) -> str: ...
    @property
    def current_epoch(self) -> int: ...

    def __repr__(self) -> str: ...

class MigratedObject:
    """An object of a topology migration and what the migration does with it."""

    @property
    def name(self) -> str: ...
    @property
    def kind(self) -> str:
        """The object's kind, such as ``"source"`` or ``"materialized view"``."""
        ...
    @property
    def change(self) -> Literal["kept", "added", "removed"]: ...

    def __repr__(self) -> str: ...

class TopologyMigrationReceipt:
    """A topology migration recorded in a checkpointed database's catalog."""

    @property
    def catalog_version(self) -> int: ...
    @property
    def parent_epoch(self) -> int:
        """Epoch of the checkpoint the migrated pipeline continues."""
        ...
    @property
    def parent_checkpoint_id(self) -> int: ...
    @property
    def parent_pipeline_sha256(self) -> str: ...
    @property
    def target_pipeline_sha256(self) -> str: ...
    @property
    def phase(self) -> Literal["committed", "active"]:
        """``"active"`` once the migrated pipeline runs, ``"committed"`` until it starts."""
        ...
    @property
    def objects(self) -> list[MigratedObject]: ...

    def __repr__(self) -> str: ...

class TopologyDeclaration:
    """What ``Connection.declare_topology()`` did."""

    @property
    def status(self) -> Literal["uncataloged", "unchanged", "migrated"]:
        """Unless this is ``"migrated"``, a database that has just been opened still needs the
        definitions run with ``execute()``. ``"uncataloged"`` means that no checkpoint has
        committed to a local directory yet."""
        ...
    @property
    def receipt(self) -> TopologyMigrationReceipt | None:
        """The migration, when ``status`` is ``"migrated"``."""
        ...

    def __repr__(self) -> str: ...

# ---------------------------------------------------------------------------
# ExecuteResult
# ---------------------------------------------------------------------------

class ExecuteResult:
    """The result of a SQL execute() call.

    Supports int(result) for backward-compatible row count access.
    """

    @property
    def result_type(self) -> str:
        """One of 'ddl', 'rows_affected', 'query', 'metadata' or 'topology_migration'."""
        ...
    @property
    def rows_affected(self) -> int: ...
    @property
    def ddl_type(self) -> str | None: ...
    @property
    def ddl_object(self) -> str | None: ...
    @property
    def topology_migration(self) -> TopologyMigrationReceipt | None:
        """The migration a DDL script made to a running checkpointed database."""
        ...

    def to_query_result(self) -> QueryResult | None:
        """Convert to a QueryResult if this was a query or metadata result."""
        ...

    def __int__(self) -> int: ...
    def __bool__(self) -> bool: ...
    def __repr__(self) -> str: ...

# ---------------------------------------------------------------------------
# Connection
# ---------------------------------------------------------------------------

class Connection:
    """A connection to a LaminarDB database."""

    @property
    def is_closed(self) -> bool:
        """Whether the connection is closed."""
        ...
    @property
    def is_checkpoint_enabled(self) -> bool:
        """Whether checkpointing is enabled for this connection."""
        ...
    @property
    def last_fault(self) -> str | None:
        """Why the pipeline last faulted; None after a clean start."""
        ...
    @property
    def pipeline_state(self) -> str:
        """Get the pipeline state as a string."""
        ...
    @property
    def pipeline_watermark(self) -> int:
        """Get the global pipeline watermark."""
        ...
    @property
    def total_events_processed(self) -> int:
        """Get total events processed across all sources."""
        ...
    @property
    def source_count(self) -> int:
        """Get the number of registered sources."""
        ...
    @property
    def sink_count(self) -> int:
        """Get the number of registered sinks."""
        ...
    @property
    def active_query_count(self) -> int:
        """Get the number of active queries."""
        ...

    def __enter__(self) -> Connection: ...
    def __exit__(
        self,
        exc_type: type[BaseException] | None,
        exc_val: BaseException | None,
        exc_tb: TracebackType | None,
    ) -> None: ...
    async def __aenter__(self) -> Connection: ...
    async def __aexit__(
        self,
        exc_type: type[BaseException] | None,
        exc_val: BaseException | None,
        exc_tb: TracebackType | None,
    ) -> None: ...
    def __repr__(self) -> str: ...

    def insert(self, table: str, data: DataInput) -> int:
        """Insert data into a table. Returns the number of rows inserted."""
        ...

    def insert_json(self, table: str, data: str) -> int:
        """Insert JSON string data into a table."""
        ...

    def insert_csv(self, table: str, data: str) -> int:
        """Insert CSV string data into a table."""
        ...

    def writer(self, table: str) -> Writer:
        """Create a writer for repeated inserts into one source."""
        ...

    def query(self, sql: str) -> QueryResult:
        """Execute a SQL query and return the full result."""
        ...

    def query_committed(
        self,
        sql: str,
        *,
        epoch: int | None = None,
        at_least_epoch: int | None = None,
        recent: bool = False,
    ) -> CommittedQueryResult:
        """Query materialized views as of one committed checkpoint.

        By default this reads the newest committed checkpoint. ``epoch`` reads exactly that one
        while it is retained, ``at_least_epoch`` waits for a checkpoint at or after it, and
        ``recent`` waits for one that holds every record the views' sources could see when the call
        was made. A read that takes longer than 30 seconds fails.
        """
        ...

    def stream(self, sql: str) -> _QueryStreamIter:
        """Execute a SQL query and iterate over its result batches as they are produced."""
        ...

    def subscribe(self, sql: str) -> Subscription:
        """Run a SQL query and read its result batches as they are produced (sync iterator).

        The query reads the rows present now and then ends. To follow new rows, create a stream and
        use ``subscribe_stream()``.
        """
        ...

    async def subscribe_async(self, sql: str) -> AsyncSubscription:
        """Like ``subscribe()``, as an async iterator."""
        ...

    def subscribe_stream(
        self,
        name: str,
        *,
        filter: str | None = None,
        as_of_epoch: int | None = None,
        after_sequence: int | None = None,
    ) -> StreamSubscription:
        """Subscribe to a named stream or materialized view (sync iterator).

        A materialized view delivers its current rows first, then each change to them. The rows
        of an aggregating view carry a ``__weight`` column: positive for an added row, negative
        for a removed one.

        ``filter`` is a SQL condition on the rows. ``as_of_epoch`` and ``after_sequence`` resume
        after that checkpoint epoch or delivery sequence. They need a stream created
        ``WITH ('retain_history' = '64mb')`` or another size.
        """
        ...

    async def subscribe_stream_async(
        self,
        name: str,
        *,
        filter: str | None = None,
        as_of_epoch: int | None = None,
        after_sequence: int | None = None,
    ) -> AsyncStreamSubscription:
        """Subscribe to a named stream or materialized view (async iterator).

        The options are those of ``subscribe_stream()``.
        """
        ...

    def subscribe_callback(
        self,
        sql: str,
        on_data: Callable[[QueryResult], None],
        on_error: Callable[[str], None] | None = None,
    ) -> CallbackSubscription:
        """Like ``subscribe()``, calling ``on_data`` from a background thread.

        ``on_data`` is called with a ``QueryResult`` for each batch.
        ``on_error`` is called with an error message string on failure;
        if absent or if it raises, the subscription stops.
        """
        ...

    def subscribe_stream_callback(
        self,
        name: str,
        on_data: Callable[[QueryResult], None],
        on_error: Callable[[str], None] | None = None,
        *,
        filter: str | None = None,
        as_of_epoch: int | None = None,
        after_sequence: int | None = None,
    ) -> CallbackSubscription:
        """Subscribe to a named stream or materialized view with a callback.

        The callbacks are those of ``subscribe_callback()`` and the options those of
        ``subscribe_stream()``.
        """
        ...

    def query_stream(self, name: str, filter: str | None = None) -> QueryResult:
        """Query a materialized view's rows, or re-run a stream's SQL as a batch query.

        ``filter`` is a SQL condition on the result.
        """
        ...

    def schema(self, table: str) -> pyarrow.Schema:
        """Get the schema of a source, stream, materialized view or table."""
        ...

    def create_table(self, name: str, schema: pyarrow.Schema | dict[str, str]) -> None:
        """Create a new table with the given schema."""
        ...

    def list_tables(self) -> list[str]:
        """List all sources in the database."""
        ...

    def list_streams(self) -> list[str]:
        """List the names of all streams, materialized views included."""
        ...

    def list_sinks(self) -> list[str]:
        """List all sinks in the database."""
        ...

    def register_process_function(
        self,
        handler_file: str | PathLike[str],
        *,
        source: str,
        output: str,
        manifest: str | PathLike[str] | None = None,
        python: str | PathLike[str] | None = None,
        python_paths: Sequence[str | PathLike[str]] = (),
        max_in_flight: int = 2,
        timeout_ms: int = 15_000,
    ) -> None:
        """Run a Python process function over ``source`` and publish its output as the stream ``output``.

        Call it after creating the source and before ``start()``.

        Args:
            handler_file: The file that ``laminardb-process build`` wrote the manifest of.
            manifest: Default for ``handler.py``: ``handler.manifest.json`` beside it.
            python: The interpreter that runs the worker. It needs the package ``laminardb-process``.
                Default: this interpreter.
            python_paths: More directories that the handler imports from.
            max_in_flight: Calls that the worker takes at once, 1 to 32.
            timeout_ms: The longest that a call may take, at most 30000. It includes the time to
                replace a lost worker.

        A lost worker is replaced at most five times in a minute. After that the pipeline fails, and
        closing the connection raises the reason. The connection stops the worker when it closes.
        """
        ...

    def start(self) -> None:
        """Start the streaming pipeline."""
        ...

    def stop(self) -> None:
        """Stop the streaming pipeline. ``start()`` runs it again."""
        ...

    def checkpoint(self, timeout_ms: int | None = None) -> CheckpointResult:
        """Take a checkpoint now.

        ``timeout_ms`` can only shorten the configured checkpoint timeout.
        """
        ...

    def checkpoint_stats(self) -> CheckpointStats | None:
        """Checkpoint statistics, or None before a checkpointed pipeline starts."""
        ...

    def migrate_topology(self, sql: str) -> TopologyMigrationReceipt:
        """Apply a script of ``CREATE`` and ``DROP`` statements to a checkpointed database.

        Every object the script leaves alone keeps its state. A running pipeline is stopped,
        migrated and started again.
        """
        ...

    def declare_topology(self, definitions: str) -> TopologyDeclaration:
        """Migrate a checkpointed database to exactly the topology ``definitions`` creates."""
        ...

    def abandon_topology_migration(self) -> None:
        """Undo the latest topology migration of a stopped pipeline.

        Possible until the migrated pipeline commits a checkpoint.
        """
        ...

    def execute(self, sql: str) -> ExecuteResult:
        """Execute a SQL statement (DDL, DML, or query).

        Returns an ExecuteResult. Use int(result) for backward-compatible
        row count access.
        """
        ...

    # ── DuckDB-style aliases ──

    def sql(self, query: str) -> QueryResult:
        """Execute a SQL query (DuckDB-style alias for query())."""
        ...

    def tables(self) -> list[str]:
        """List all tables/sources (alias for list_tables())."""
        ...

    def materialized_views(self) -> list[str]:
        """List all materialized views/streams (alias for list_streams())."""
        ...

    def explain(self, query: str) -> str:
        """Show the query execution plan, one ``key: value`` line per property."""
        ...

    def stats(self, table: str) -> dict[str, Any]:
        """Get statistics for a table/source."""
        ...

    # ── Catalog info ──

    def sources(self) -> list[SourceInfo]:
        """List source info with schemas and watermark columns."""
        ...

    def sinks(self) -> list[SinkInfo]:
        """List sink info."""
        ...

    def streams(self) -> list[StreamInfo]:
        """List stream info with SQL definitions."""
        ...

    def materialized_view_info(self) -> list[MaterializedViewInfo]:
        """List materialized views with their SQL definitions and states."""
        ...

    def connectors(self) -> list[ConnectorInfo]:
        """List the connectors this build provides: its sources, then its sinks."""
        ...

    def queries(self) -> list[QueryInfo]:
        """List active and completed query info."""
        ...

    # ── Pipeline topology & metrics ──

    def topology(self) -> PipelineTopology:
        """Get the pipeline topology graph."""
        ...

    def metrics(self) -> PipelineMetrics:
        """Get pipeline-wide metrics snapshot."""
        ...

    def source_metrics(self, name: str) -> SourceMetrics | None:
        """Get metrics for a specific source, or None if not found."""
        ...

    def all_source_metrics(self) -> list[SourceMetrics]:
        """Get metrics for all sources."""
        ...

    def stream_metrics(self, name: str) -> StreamMetrics | None:
        """Get metrics for a specific stream, or None if not found."""
        ...

    def all_stream_metrics(self) -> list[StreamMetrics]:
        """Get metrics for all streams."""
        ...

    # ── Query control & shutdown ──

    def cancel_query(self, query_id: int) -> None:
        """Cancel a running query by ID."""
        ...

    def shutdown(self) -> None:
        """Drain in-flight events and stop the pipeline for good."""
        ...

    def close(self) -> None:
        """Shut the pipeline down and close the connection. Safe to call more than once."""
        ...

# ---------------------------------------------------------------------------
# Writer
# ---------------------------------------------------------------------------

class Writer:
    """A writer for one source. Each insert reaches the source at once."""

    @property
    def name(self) -> str:
        """Name of the source."""
        ...
    @property
    def schema(self) -> pyarrow.Schema:
        """The schema of the source as a PyArrow Schema."""
        ...
    @property
    def current_watermark(self) -> int:
        """The current watermark value."""
        ...
    @property
    def pending(self) -> int:
        """Batches waiting in the source's queue."""
        ...
    @property
    def capacity(self) -> int:
        """Capacity of the source's queue."""
        ...
    @property
    def is_backpressured(self) -> bool:
        """Whether the queue is over 80% full. An insert into a full queue fails."""
        ...

    def __enter__(self) -> Writer: ...
    def __exit__(
        self,
        exc_type: type[BaseException] | None,
        exc_val: BaseException | None,
        exc_tb: TracebackType | None,
    ) -> None: ...
    def __repr__(self) -> str: ...

    def insert(self, data: DataInput) -> None:
        """Push data to the source."""
        ...

    def flush(self) -> int:
        """Does nothing and returns 0: inserts are not buffered."""
        ...

    def watermark(self, timestamp: int) -> None:
        """Declare that no event at or before ``timestamp`` will follow."""
        ...

    def close(self) -> None:
        """Close the writer. Safe to call more than once."""
        ...

# ---------------------------------------------------------------------------
# QueryResult
# ---------------------------------------------------------------------------

class QueryResult:
    """The result of a SQL query."""

    @property
    def schema(self) -> pyarrow.Schema:
        """The schema as a PyArrow Schema."""
        ...
    @property
    def num_rows(self) -> int: ...
    @property
    def num_columns(self) -> int: ...
    @property
    def num_batches(self) -> int: ...
    @property
    def columns(self) -> list[str]: ...

    def __repr__(self) -> str: ...
    def __len__(self) -> int:
        """Number of rows (enables len(result))."""
        ...
    def __iter__(self) -> Iterator[tuple[Any, ...]]:
        """Iterate over rows as tuples."""
        ...

    def to_arrow(self) -> pyarrow.Table:
        """Convert to a PyArrow Table."""
        ...

    def to_pandas(self) -> "pandas.DataFrame":
        """Convert to a Pandas DataFrame."""
        ...

    def to_polars(self) -> "polars.DataFrame":
        """Convert to a Polars DataFrame."""
        ...

    def to_dicts(self) -> dict[str, list[Any]]:
        """Convert to a columnar dict mapping column names to value lists."""
        ...

    def to_df(self) -> Any:
        """Auto-detect best available library and convert."""
        ...

    def __arrow_c_stream__(self, requested_schema: Any = None) -> Any:
        """Export via Arrow PyCapsule interface."""
        ...

    # ── DuckDB-style methods ──

    def df(self) -> "pandas.DataFrame":
        """Convert to a Pandas DataFrame (DuckDB-style alias for ``to_pandas()``)."""
        ...

    def pl(self, *, lazy: bool = False) -> Any:
        """Convert to a Polars DataFrame. If lazy=True, returns LazyFrame."""
        ...

    def arrow(self) -> pyarrow.Table:
        """Convert to a PyArrow Table (DuckDB-style alias)."""
        ...

    def fetchall(self) -> list[tuple[Any, ...]]:
        """Fetch all rows as a list of tuples."""
        ...

    def fetchone(self) -> tuple[Any, ...] | None:
        """Fetch the first row as a tuple, or None if empty."""
        ...

    def fetchmany(self, size: int = 1) -> list[tuple[Any, ...]]:
        """Fetch up to size rows as a list of tuples."""
        ...

    def show(self, max_rows: int = 20) -> None:
        """Print a preview of the result."""
        ...

    def _repr_html_(self) -> str:
        """HTML representation for Jupyter notebooks."""
        ...

class CommittedQueryResult(QueryResult):
    """A query over materialized views, read at one committed checkpoint."""

    @property
    def epoch(self) -> int: ...
    @property
    def checkpoint_id(self) -> int: ...
    @property
    def taken_at_ms(self) -> int:
        """When the checkpoint was taken, in Unix milliseconds."""
        ...

# ---------------------------------------------------------------------------
# QueryStream
# ---------------------------------------------------------------------------

class _QueryStreamIter:
    """A streaming query result iterator."""

    @property
    def is_active(self) -> bool:
        """Whether the stream is still active."""
        ...

    def try_next(self) -> QueryResult | None:
        """Non-blocking poll for the next result batch."""
        ...

    def cancel(self) -> None:
        """Cancel the stream."""
        ...

    def __repr__(self) -> str: ...
    def __iter__(self) -> Iterator[QueryResult]: ...
    def __next__(self) -> QueryResult: ...

# ---------------------------------------------------------------------------
# Subscription
# ---------------------------------------------------------------------------

class Subscription:
    """The result batches of one query, read as they are produced."""

    @property
    def is_active(self) -> bool: ...

    def __enter__(self) -> Subscription: ...
    def __exit__(
        self,
        exc_type: type[BaseException] | None,
        exc_val: BaseException | None,
        exc_tb: TracebackType | None,
    ) -> None: ...
    def __repr__(self) -> str: ...
    def __iter__(self) -> Iterator[QueryResult]: ...
    def __next__(self) -> QueryResult: ...

    def try_next(self) -> QueryResult | None:
        """Non-blocking poll for the next result."""
        ...

    def cancel(self) -> None:
        """Cancel the subscription."""
        ...

class AsyncSubscription:
    """The result batches of one query, awaited as they are produced."""

    @property
    def is_active(self) -> bool: ...

    def __enter__(self) -> AsyncSubscription: ...
    def __exit__(
        self,
        exc_type: type[BaseException] | None,
        exc_val: BaseException | None,
        exc_tb: TracebackType | None,
    ) -> None: ...
    async def __aenter__(self) -> AsyncSubscription: ...
    async def __aexit__(
        self,
        exc_type: type[BaseException] | None,
        exc_val: BaseException | None,
        exc_tb: TracebackType | None,
    ) -> None: ...
    def __repr__(self) -> str: ...
    def __aiter__(self) -> AsyncIterator[QueryResult]: ...
    async def __anext__(self) -> QueryResult: ...

    def cancel(self) -> None:
        """Cancel the subscription."""
        ...

# ---------------------------------------------------------------------------
# Named-stream subscription frames
# ---------------------------------------------------------------------------

class SubscriptionFrame:
    """A data batch or durable checkpoint barrier from a named stream."""

    @property
    def kind(self) -> Literal["batch", "barrier"]:
        """Either ``"batch"`` or ``"barrier"``."""
        ...
    @property
    def sequence(self) -> int:
        """Delivery sequence, accepted by ``subscribe_stream(after_sequence=...)``."""
        ...
    @property
    def batch(self) -> QueryResult | None: ...
    @property
    def epoch(self) -> int | None: ...
    @property
    def checkpoint_id(self) -> int | None: ...
    @property
    def through_sequence(self) -> int | None: ...
    @property
    def is_batch(self) -> bool: ...
    @property
    def is_barrier(self) -> bool: ...

    def __repr__(self) -> str: ...

# ---------------------------------------------------------------------------
# StreamSubscription (true named-stream subscription)
# ---------------------------------------------------------------------------

class StreamSubscription:
    """A synchronous subscription to a named stream or materialized view."""

    @property
    def is_active(self) -> bool: ...
    @property
    def schema(self) -> pyarrow.Schema:
        """The subscription schema as a PyArrow Schema."""
        ...

    def next_frame(self) -> SubscriptionFrame | None:
        """Block until the next data or durable checkpoint frame."""
        ...

    def next_frame_timeout(self, timeout_ms: int) -> SubscriptionFrame | None:
        """Wait up to ``timeout_ms`` milliseconds for the next frame."""
        ...

    def try_next_frame(self) -> SubscriptionFrame | None:
        """Non-blocking poll for the next frame."""
        ...

    def next(self) -> QueryResult | None:
        """Blocking wait for the next data batch, skipping barriers."""
        ...

    def next_timeout(self, timeout_ms: int) -> QueryResult | None:
        """Blocking wait for the next batch with a timeout in milliseconds.

        Raises ``SubscriptionError`` (code ``SUBSCRIPTION_TIMEOUT``) if
        the timeout expires.  Returns ``None`` only when the stream ends.
        """
        ...

    def try_next(self) -> QueryResult | None:
        """Non-blocking poll for the next batch."""
        ...

    def cancel(self) -> None:
        """Cancel the subscription."""
        ...

    def __enter__(self) -> StreamSubscription: ...
    def __exit__(
        self,
        exc_type: type[BaseException] | None,
        exc_val: BaseException | None,
        exc_tb: TracebackType | None,
    ) -> None: ...
    def __repr__(self) -> str: ...
    def __iter__(self) -> Iterator[QueryResult]: ...
    def __next__(self) -> QueryResult: ...

class CallbackSubscription:
    """A push-based subscription that calls a Python function for each batch.

    Created via ``Connection.subscribe_callback()`` or
    ``Connection.subscribe_stream_callback()``.
    """

    @property
    def is_active(self) -> bool:
        """Whether the background thread is still running."""
        ...

    def cancel(self) -> None:
        """Stop the subscription. Safe to call multiple times."""
        ...

    def wait(self) -> None:
        """Block until the background thread exits without holding Python."""
        ...

    def __repr__(self) -> str: ...

class AsyncStreamSubscription:
    """An asynchronous subscription to a named stream or materialized view."""

    @property
    def is_active(self) -> bool: ...
    @property
    def schema(self) -> pyarrow.Schema:
        """The subscription schema as a PyArrow Schema."""
        ...

    async def next_frame(self) -> SubscriptionFrame | None:
        """Await the next data or durable checkpoint frame."""
        ...

    def try_next_frame(self) -> SubscriptionFrame | None:
        """Non-blocking poll for the next frame."""
        ...

    def next(self) -> QueryResult | None:
        """Blocking wait for the next data batch, skipping barriers."""
        ...

    def next_timeout(self, timeout_ms: int) -> QueryResult | None:
        """Blocking wait for the next batch with a timeout in milliseconds.

        Raises ``SubscriptionError`` (code ``SUBSCRIPTION_TIMEOUT``) if
        the timeout expires.  Returns ``None`` only when the stream ends.
        """
        ...

    def try_next(self) -> QueryResult | None:
        """Non-blocking poll for the next batch."""
        ...

    def cancel(self) -> None:
        """Cancel the subscription."""
        ...

    def __enter__(self) -> AsyncStreamSubscription: ...
    def __exit__(
        self,
        exc_type: type[BaseException] | None,
        exc_val: BaseException | None,
        exc_tb: TracebackType | None,
    ) -> None: ...
    async def __aenter__(self) -> AsyncStreamSubscription: ...
    async def __aexit__(
        self,
        exc_type: type[BaseException] | None,
        exc_val: BaseException | None,
        exc_tb: TracebackType | None,
    ) -> None: ...
    def __repr__(self) -> str: ...
    def __aiter__(self) -> AsyncIterator[QueryResult]: ...
    async def __anext__(self) -> QueryResult: ...

# ---------------------------------------------------------------------------
# Catalog info
# ---------------------------------------------------------------------------

class SourceInfo:
    """Information about a registered source."""

    @property
    def name(self) -> str: ...
    @property
    def schema(self) -> pyarrow.Schema:
        """The source schema as a PyArrow Schema."""
        ...
    @property
    def watermark_column(self) -> str | None: ...

    def __repr__(self) -> str: ...

class SinkInfo:
    """Information about a registered sink."""

    @property
    def name(self) -> str: ...

    def __repr__(self) -> str: ...

class StreamInfo:
    """Information about a registered stream."""

    @property
    def name(self) -> str: ...
    @property
    def sql(self) -> str | None: ...

    def __repr__(self) -> str: ...

class MaterializedViewInfo:
    """Information about a materialized view."""

    @property
    def name(self) -> str: ...
    @property
    def sql(self) -> str: ...
    @property
    def state(self) -> str: ...

    def __repr__(self) -> str: ...

class ConnectorOption:
    """An option of a connector, set in the ``WITH (...)`` clause."""

    @property
    def key(self) -> str: ...
    @property
    def description(self) -> str: ...
    @property
    def required(self) -> bool: ...
    @property
    def default(self) -> str | None: ...

    def __repr__(self) -> str: ...

class ConnectorInfo:
    """A connector this build provides, as a source or as a sink."""

    @property
    def name(self) -> str: ...
    @property
    def display_name(self) -> str: ...
    @property
    def version(self) -> str: ...
    @property
    def is_source(self) -> bool: ...
    @property
    def is_sink(self) -> bool: ...
    @property
    def options(self) -> list[ConnectorOption]: ...

    def __repr__(self) -> str: ...

class QueryInfo:
    """Information about a registered query."""

    @property
    def id(self) -> int: ...
    @property
    def sql(self) -> str: ...
    @property
    def active(self) -> bool: ...

    def __repr__(self) -> str: ...

# ---------------------------------------------------------------------------
# Pipeline topology
# ---------------------------------------------------------------------------

class PipelineNode:
    """A node in the pipeline topology graph."""

    @property
    def name(self) -> str: ...
    @property
    def node_type(self) -> str:
        """One of 'source', 'stream', or 'sink'."""
        ...
    @property
    def schema(self) -> pyarrow.Schema | None:
        """The node schema as a PyArrow Schema, or None."""
        ...
    @property
    def sql(self) -> str | None: ...

    def __repr__(self) -> str: ...

class PipelineEdge:
    """An edge in the pipeline topology graph."""

    @property
    def from_node(self) -> str:
        """Source node name."""
        ...
    @property
    def to_node(self) -> str:
        """Target node name."""
        ...

    def __repr__(self) -> str: ...

class PipelineTopology:
    """The pipeline topology: all nodes and edges."""

    @property
    def nodes(self) -> list[PipelineNode]: ...
    @property
    def edges(self) -> list[PipelineEdge]: ...

    def __repr__(self) -> str: ...

# ---------------------------------------------------------------------------
# Pipeline metrics
# ---------------------------------------------------------------------------

class PipelineMetrics:
    """Pipeline-wide metrics snapshot."""

    @property
    def total_events_ingested(self) -> int: ...
    @property
    def total_events_emitted(self) -> int: ...
    @property
    def total_events_dropped(self) -> int: ...
    @property
    def total_cycles(self) -> int: ...
    @property
    def total_batches(self) -> int: ...
    @property
    def uptime_secs(self) -> float: ...
    @property
    def state(self) -> str: ...
    @property
    def source_count(self) -> int: ...
    @property
    def stream_count(self) -> int: ...
    @property
    def sink_count(self) -> int: ...
    @property
    def pipeline_watermark(self) -> int: ...
    @property
    def mv_updates(self) -> int: ...
    @property
    def mv_bytes_stored(self) -> int: ...

    def __repr__(self) -> str: ...

class SourceMetrics:
    """Metrics for a specific source."""

    @property
    def name(self) -> str: ...
    @property
    def total_events(self) -> int: ...
    @property
    def pending(self) -> int: ...
    @property
    def capacity(self) -> int: ...
    @property
    def is_backpressured(self) -> bool: ...
    @property
    def watermark(self) -> int: ...
    @property
    def utilization(self) -> float: ...

    def __repr__(self) -> str: ...

class StreamMetrics:
    """Metrics for a specific stream."""

    @property
    def name(self) -> str: ...
    @property
    def total_events(self) -> int: ...
    @property
    def sql(self) -> str | None: ...

    def __repr__(self) -> str: ...

# ---------------------------------------------------------------------------
# Module-level functions
# ---------------------------------------------------------------------------

def open(path: str, *, config: LaminarConfig | None = None) -> Connection:
    """Open a LaminarDB database.

    ``path`` is accepted for compatibility and does not select where data is stored: set
    ``LaminarConfig(storage_dir=...)`` for that.
    """
    ...

def connect(uri: str) -> Connection:
    """Open a LaminarDB database.

    Remote connections are not yet supported.  Currently only accepts
    ``":memory:"``; any other URI raises ``NotImplementedError``.
    Prefer ``open()`` instead.
    """
    ...
