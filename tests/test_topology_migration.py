"""Tests for changing the topology of a checkpointed database."""

import pytest

import laminardb

from conftest import POSITIONS, trade

LARGE_TRADES = "CREATE STREAM large_trades AS SELECT * FROM trades WHERE qty > 100;"


@pytest.fixture
def conn(positions_db):
    """A running pipeline whose first checkpoint has committed."""
    trade(positions_db, 10)
    positions_db.checkpoint()
    return positions_db


def changes_by_name(receipt):
    return {migrated.name: migrated.change for migrated in receipt.objects}


def test_migration_keeps_the_state_of_untouched_objects(conn):
    receipt = conn.migrate_topology(LARGE_TRADES)
    assert receipt.phase == "active"
    assert changes_by_name(receipt) == {
        "trades": "kept",
        "positions": "kept",
        "large_trades": "added",
    }
    assert "large_trades" in conn.list_streams()
    assert conn.query_stream("positions").fetchall() == [("A", 10)]


def test_execute_reports_the_migration(conn):
    result = conn.execute(LARGE_TRADES)
    assert result.result_type == "topology_migration"
    assert changes_by_name(result.topology_migration)["large_trades"] == "added"


def test_declaring_the_current_topology_changes_nothing(conn):
    declaration = conn.declare_topology(POSITIONS)
    assert (declaration.status, declaration.receipt) == ("unchanged", None)


def test_declaring_a_new_object_migrates(conn):
    declaration = conn.declare_topology(POSITIONS + LARGE_TRADES)
    assert declaration.status == "migrated"
    assert changes_by_name(declaration.receipt)["large_trades"] == "added"


def test_abandoning_a_migration_restores_the_topology(conn):
    conn.migrate_topology(LARGE_TRADES)
    conn.stop()
    conn.abandon_topology_migration()
    conn.start()
    assert "large_trades" not in conn.list_streams()


def test_migration_that_cannot_start_reports_its_receipt(conn, tmp_path):
    not_a_directory = tmp_path / "file"
    not_a_directory.touch()
    with pytest.raises(laminardb.TopologyMigrationNotStartedError) as raised:
        conn.migrate_topology(
            LARGE_TRADES + "CREATE SINK archive FROM large_trades "
            f"INTO FILES ('path' = '{not_a_directory}/archive') FORMAT JSON"
        )
    assert raised.value.receipt.phase == "committed"
    assert changes_by_name(raised.value.receipt)["archive"] == "added"


def test_state_survives_declaring_at_every_start(open_checkpointed):
    def run(definitions):
        with open_checkpointed() as c:
            status = c.declare_topology(definitions).status
            if status != "migrated":
                c.execute(definitions)
            c.start()
            trade(c, 1)
            c.checkpoint()
            return status, c.query_stream("positions").fetchall()

    extended = POSITIONS + LARGE_TRADES
    assert run(POSITIONS) == ("uncataloged", [("A", 1)])
    assert run(POSITIONS) == ("unchanged", [("A", 2)])
    assert run(extended) == ("migrated", [("A", 3)])
    assert run(extended) == ("unchanged", [("A", 4)])
    assert run(POSITIONS) == ("migrated", [("A", 5)])


def test_declaring_without_checkpoints_does_nothing(db):
    assert db.declare_topology(POSITIONS).status == "uncataloged"
