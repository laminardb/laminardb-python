"""Python bindings for the LaminarDB streaming SQL database.

Open a database with ``laminardb.open()``; ``Connection`` holds the rest of the API. Every error is
a ``LaminarError`` with a numeric ``code`` from ``laminardb.codes``.
"""

import threading

from laminardb._laminardb import (
    AiConfig,
    AiModel,
    AiProvider,
    AsyncStreamSubscription,
    AsyncSubscription,
    CallbackSubscription,
    CheckpointError,
    CheckpointResult,
    CheckpointStats,
    CommittedQueryResult,
    Connection,
    ConnectionError,
    ConnectorError,
    ConnectorInfo,
    ConnectorOption,
    ExecuteResult,
    IngestionError,
    LaminarConfig,
    LaminarError,
    MaterializedViewInfo,
    MigratedObject,
    PipelineEdge,
    PipelineMetrics,
    PipelineNode,
    PipelineTopology,
    QueryError,
    QueryInfo,
    QueryResult,
    RestartPolicy,
    SchemaError,
    SinkInfo,
    SourceInfo,
    SourceMetrics,
    StreamError,
    StreamInfo,
    StreamMetrics,
    StreamSubscription,
    Subscription,
    SubscriptionError,
    SubscriptionFrame,
    TopologyDeclaration,
    TopologyMigrationNotStartedError,
    TopologyMigrationReceipt,
    Writer,
    __version__,
    codes,
    connect,
    open,
)

from laminardb.types import (
    ChangeEvent,
    ChangeRow,
    Column,
    MaterializedView,
    Metrics,
    Schema,
)

# ---------------------------------------------------------------------------
# Module-level default connection
# ---------------------------------------------------------------------------

_default_lock = threading.Lock()
_default_connection: Connection | None = None


def _get_default() -> Connection:
    """Get or create the default in-memory connection.

    Thread-safe: the lock serialises both creation and retrieval so
    that callers always receive a valid, open connection.
    """
    global _default_connection
    with _default_lock:
        if _default_connection is None or _default_connection.is_closed:
            _default_connection = open(":memory:")
        return _default_connection


def sql(query: str) -> QueryResult:
    """Execute a SQL query on the default connection.

    Args:
        query: The SQL query to execute.

    Returns:
        QueryResult with the query results.
    """
    return _get_default().sql(query)


def execute(query: str) -> ExecuteResult:
    """Execute a SQL statement on the default connection.

    Args:
        query: The SQL statement to execute.

    Returns:
        ExecuteResult with the statement result.
    """
    return _get_default().execute(query)


def mv(conn: Connection, name: str, sql_def: str | None = None) -> MaterializedView:
    """Create a MaterializedView helper for a named stream.

    Args:
        conn: The connection to use.
        name: The stream/view name.
        sql_def: Optional SQL definition.

    Returns:
        A MaterializedView wrapper.
    """
    return MaterializedView(conn, name, sql_def)


__all__ = [
    "__version__",
    "codes",
    "connect",
    "open",
    # Module-level functions
    "sql",
    "execute",
    "mv",
    # Core classes
    "CheckpointResult",
    "CheckpointStats",
    "Connection",
    "ExecuteResult",
    "LaminarConfig",
    "RestartPolicy",
    "AiConfig",
    "AiModel",
    "AiProvider",
    "Writer",
    "QueryResult",
    "CommittedQueryResult",
    "Subscription",
    "AsyncSubscription",
    "StreamSubscription",
    "AsyncStreamSubscription",
    "CallbackSubscription",
    "SubscriptionFrame",
    # High-level types
    "MaterializedView",
    "Schema",
    "Column",
    "ChangeEvent",
    "ChangeRow",
    "Metrics",
    # Catalog info
    "SourceInfo",
    "SinkInfo",
    "StreamInfo",
    "QueryInfo",
    "MaterializedViewInfo",
    "ConnectorInfo",
    "ConnectorOption",
    # Pipeline topology
    "PipelineNode",
    "PipelineEdge",
    "PipelineTopology",
    "TopologyDeclaration",
    "TopologyMigrationReceipt",
    "MigratedObject",
    # Pipeline metrics
    "PipelineMetrics",
    "SourceMetrics",
    "StreamMetrics",
    # Exceptions
    "LaminarError",
    "ConnectionError",
    "QueryError",
    "IngestionError",
    "SchemaError",
    "SubscriptionError",
    "StreamError",
    "TopologyMigrationNotStartedError",
    "CheckpointError",
    "ConnectorError",
]
