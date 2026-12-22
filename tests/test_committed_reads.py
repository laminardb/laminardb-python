"""Tests for queries at a committed checkpoint."""

import pytest

import laminardb

from conftest import trade


def test_reads_see_their_checkpoint_only(positions_db):
    trade(positions_db, 10)
    first = positions_db.checkpoint()
    trade(positions_db, 5)
    assert positions_db.query_stream("positions").fetchall() == [("A", 15)]

    committed = positions_db.query_committed("SELECT * FROM positions", epoch=first.epoch)
    assert isinstance(committed, laminardb.QueryResult)
    assert committed.fetchall() == [("A", 10)]
    assert (committed.epoch, committed.checkpoint_id) == (first.epoch, first.checkpoint_id)
    assert committed.taken_at_ms > 0

    second = positions_db.checkpoint()
    newest = positions_db.query_committed("SELECT * FROM positions")
    at_least = positions_db.query_committed(
        "SELECT * FROM positions", at_least_epoch=second.epoch
    )
    assert newest.fetchall() == at_least.fetchall() == [("A", 15)]


def test_retired_epoch_is_rejected(positions_db):
    retired = positions_db.checkpoint()
    positions_db.checkpoint()
    positions_db.checkpoint()
    with pytest.raises(laminardb.QueryError, match="not retained"):
        positions_db.query_committed("SELECT * FROM positions", epoch=retired.epoch)


def test_exact_epoch_excludes_the_other_levels(positions_db):
    with pytest.raises(ValueError):
        positions_db.query_committed("SELECT * FROM positions", epoch=1, recent=True)
