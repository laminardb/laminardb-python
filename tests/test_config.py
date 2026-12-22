"""Tests for LaminarConfig and open_with_config."""

import pytest

import laminardb


class TestLaminarConfig:
    def test_default_config(self):
        config = laminardb.LaminarConfig()
        assert config.buffer_size == 65536
        assert config.storage_dir is None
        assert config.checkpoint_interval_ms is None

    def test_custom_config(self):
        config = laminardb.LaminarConfig(
            buffer_size=1024,
        )
        assert config.buffer_size == 1024

    def test_config_repr(self):
        config = laminardb.LaminarConfig(buffer_size=2048)
        r = repr(config)
        assert "LaminarConfig" in r
        assert "2048" in r

    def test_config_exported(self):
        assert hasattr(laminardb, "LaminarConfig")


class TestOpenWithConfig:
    def test_open_with_config(self, tmp_path):
        config = laminardb.LaminarConfig(buffer_size=1024)
        conn = laminardb.open(str(tmp_path / "cfg_test.db"), config=config)
        assert not conn.is_closed
        conn.close()

    def test_open_with_config_creates_working_connection(self, tmp_path):
        config = laminardb.LaminarConfig(buffer_size=2048)
        conn = laminardb.open(str(tmp_path / "cfg_test2.db"), config=config)
        conn.create_table("test", {"id": "int64", "name": "string"})
        tables = conn.list_tables()
        assert "test" in tables
        conn.close()

    def test_open_with_checkpoint_config(self, tmp_path):
        config = laminardb.LaminarConfig(
            checkpoint_interval_ms=5000,
            storage_dir=str(tmp_path / "storage"),
        )
        conn = laminardb.open(str(tmp_path / "ckpt_test.db"), config=config)
        assert conn.is_checkpoint_enabled
        conn.close()

    def test_pipeline_runs_with_every_option_set(self, tmp_path):
        config = laminardb.LaminarConfig(
            storage_dir=str(tmp_path),
            checkpoint_interval_ms=60_000,
            checkpoint_timeout_ms=30_000,
            recent_read_interval_ms=1_000,
            delivery_guarantee="at-least-once",
            restart_policy=laminardb.RestartPolicy(max_restarts=1),
            source_idle_timeout_ms=1_000,
            event_time_max_future_skew_ms=0,
            temporal_join_idle_history_retention_ms=60_000,
            push_source_max_bytes=1 << 20,
            source_queue_max_bytes=1 << 20,
            datafusion_memory_limit_bytes=1 << 26,
            managed_state_max_bytes=1 << 26,
            materialized_view_max_rows=10,
            materialized_view_max_bytes=1 << 20,
            reference_table_max_rows=10,
            reference_table_max_bytes=1 << 20,
        )
        with laminardb.open("options", config=config) as conn:
            conn.execute("CREATE SOURCE events FROM GENERATOR ('rows.per.second' = '10')")
            conn.execute("CREATE STREAM copied AS SELECT * FROM events")
            conn.start()
            assert conn.pipeline_state == "Running"

    def test_delivery_guarantee_is_enforced(self, tmp_path):
        config = laminardb.LaminarConfig(
            storage_dir=str(tmp_path),
            manual_checkpoints=True,
            delivery_guarantee="at-least-once",
        )
        with laminardb.open("strict", config=config) as conn:
            conn.create_table("events", {"id": "int64"})
            conn.execute("CREATE STREAM copied AS SELECT * FROM events")
            with pytest.raises(laminardb.LaminarError, match="replayable"):
                conn.start()

    @pytest.mark.parametrize(
        "option",
        [
            "push_source_max_bytes",
            "source_queue_max_bytes",
            "datafusion_memory_limit_bytes",
            "managed_state_max_bytes",
            "materialized_view_max_rows",
            "materialized_view_max_bytes",
            "reference_table_max_rows",
            "reference_table_max_bytes",
        ],
    )
    def test_core_rejects_a_zero_limit(self, option):
        with pytest.raises(laminardb.LaminarError):
            laminardb.open("zero", config=laminardb.LaminarConfig(**{option: 0}))

    def test_config_vars_fill_connector_options(self):
        create = "CREATE SOURCE events FROM GENERATOR ('rows.per.second' = '${LAMINAR_TEST_RATE}')"
        with laminardb.open("unset") as conn:
            with pytest.raises(laminardb.LaminarError, match="LAMINAR_TEST_RATE"):
                conn.execute(create)
        config = laminardb.LaminarConfig(config_vars={"LAMINAR_TEST_RATE": "10"})
        with laminardb.open("set", config=config) as conn:
            conn.execute(create)
            assert conn.list_tables() == ["events"]


class TestInvalidConfig:
    def test_checkpoint_options_need_checkpointing(self):
        with pytest.raises(ValueError, match="checkpoint"):
            laminardb.LaminarConfig(checkpoint_timeout_ms=1000)

    def test_interval_and_manual_checkpoints_conflict(self):
        with pytest.raises(ValueError, match="mutually exclusive"):
            laminardb.LaminarConfig(checkpoint_interval_ms=1000, manual_checkpoints=True)

    def test_unknown_delivery_guarantee(self):
        with pytest.raises(ValueError, match="sometimes"):
            laminardb.LaminarConfig(delivery_guarantee="sometimes")

    def test_repr_hides_credentials(self):
        config = laminardb.LaminarConfig(
            object_store_options={"aws_secret_access_key": "hunter2"},
            config_vars={"PASSWORD": "hunter2"},
        )
        assert "hunter2" not in repr(config)
