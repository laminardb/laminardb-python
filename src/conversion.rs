//! Type conversion between Python objects and Arrow RecordBatches.
//!
//! Conversion priority (input):
//!   1. Native dict/list inputs
//!   2. Arrow PyCapsule interface (__arrow_c_stream__ / __arrow_c_array__)
//!   3. PyArrow RecordBatch / Table
//!   4. Pandas DataFrame (via pyarrow bridge)
//!   5. Polars DataFrame (via .to_arrow())

use std::sync::Arc;

use arrow_array::RecordBatch;
use arrow_schema::{Field, Schema, SchemaRef};
use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};
use pyo3_arrow::{PyRecordBatch, PySchema, PyTable};

use crate::error::{batch_schema_mismatch, ingestion_error, invalid_schema};

// ---------------------------------------------------------------------------
// Python → Arrow (input conversion)
// ---------------------------------------------------------------------------

/// Extract Arrow `RecordBatch`es from a Python object using the best available path.
pub fn python_to_batches(py: Python<'_>, data: &Bound<'_, PyAny>) -> PyResult<Vec<RecordBatch>> {
    // 1. Plain Python dicts and lists — check FIRST to avoid Arrow extraction
    //    intercepting native Python types (pyo3-arrow's extract can consume errors
    //    that prevent fallthrough to the dict/list handler).
    if data.cast::<PyDict>().is_ok() || data.cast::<PyList>().is_ok() {
        return try_python_dicts(py, data);
    }

    // 2. Arrow PyCapsule interface (PyTable handles __arrow_c_stream__)
    if let Ok(table) = data.extract::<PyTable>() {
        let (batches, _schema) = table.into_inner();
        return Ok(batches);
    }

    // 3. Try as single RecordBatch (__arrow_c_array__)
    if let Ok(batch) = data.extract::<PyRecordBatch>() {
        return Ok(vec![batch.into_inner()]);
    }

    // 4. Pandas DataFrame
    if let Ok(batches) = try_pandas(py, data) {
        return Ok(batches);
    }

    // 5. Polars DataFrame
    if let Ok(batches) = try_polars(py, data) {
        return Ok(batches);
    }

    Err(PyTypeError::new_err(
        "Unsupported data type. Expected: Arrow-compatible object, PyArrow RecordBatch/Table, \
         Pandas DataFrame, Polars DataFrame, dict, list[dict], or dict of lists.",
    ))
}

/// Reorder and cast input columns to a source schema, replacing
/// producer-specific schema metadata. PyArrow and Polars may use a different
/// string representation or timestamp precision than SQL declarations; those
/// representation-only differences are normalized here.
pub fn align_batches_to_schema(
    batches: Vec<RecordBatch>,
    schema: &SchemaRef,
) -> PyResult<Vec<RecordBatch>> {
    batches
        .into_iter()
        .map(|batch| {
            if batch.num_columns() != schema.fields().len() {
                return Err(batch_schema_mismatch(format!(
                    "Schema mismatch: expected {} columns, got {}",
                    schema.fields().len(),
                    batch.num_columns()
                )));
            }

            let actual_schema = batch.schema();
            let columns = schema
                .fields()
                .iter()
                .map(|field| {
                    let index = actual_schema.index_of(field.name()).map_err(|_| {
                        batch_schema_mismatch(format!(
                            "Schema mismatch: input is missing column '{}'",
                            field.name()
                        ))
                    })?;
                    let column = &batch.columns()[index];
                    if column.data_type() == field.data_type() {
                        Ok(Arc::clone(column))
                    } else if representation_cast(column.data_type(), field.data_type()) {
                        arrow::compute::cast(column.as_ref(), field.data_type()).map_err(|error| {
                            ingestion_error(format!(
                                "Cannot normalize input column '{}' from {} to {}: {error}",
                                field.name(),
                                column.data_type(),
                                field.data_type()
                            ))
                        })
                    } else {
                        Err(batch_schema_mismatch(format!(
                            "Schema mismatch for input column '{}': expected {}, got {}",
                            field.name(),
                            field.data_type(),
                            column.data_type()
                        )))
                    }
                })
                .collect::<PyResult<Vec<_>>>()?;

            RecordBatch::try_new(Arc::clone(schema), columns).map_err(|error| {
                ingestion_error(format!("Invalid input batch for source schema: {error}"))
            })
        })
        .collect()
}

fn representation_cast(from: &arrow_schema::DataType, to: &arrow_schema::DataType) -> bool {
    use arrow_schema::DataType::{LargeUtf8, Timestamp, Utf8, Utf8View};
    match (from, to) {
        (Utf8 | LargeUtf8 | Utf8View, Utf8 | LargeUtf8 | Utf8View) => true,
        (Timestamp(_, from_tz), Timestamp(_, to_tz)) => from_tz == to_tz,
        _ => false,
    }
}

/// Try converting a Pandas DataFrame via PyArrow.
fn try_pandas(py: Python<'_>, data: &Bound<'_, PyAny>) -> PyResult<Vec<RecordBatch>> {
    let pd = py
        .import("pandas")
        .map_err(|_| PyTypeError::new_err("not pandas"))?;
    let df_type = pd.getattr("DataFrame")?;

    if !data.is_instance(&df_type)? {
        return Err(PyTypeError::new_err("not a Pandas DataFrame"));
    }

    let pa = py.import("pyarrow")?;
    let table = pa.getattr("Table")?.call_method1("from_pandas", (data,))?;
    let py_table = table.extract::<PyTable>()?;
    let (batches, _schema) = py_table.into_inner();
    Ok(batches)
}

/// Try converting a Polars DataFrame via `.to_arrow()`.
fn try_polars(py: Python<'_>, data: &Bound<'_, PyAny>) -> PyResult<Vec<RecordBatch>> {
    let pl = py
        .import("polars")
        .map_err(|_| PyTypeError::new_err("not polars"))?;
    let df_type = pl.getattr("DataFrame")?;

    if !data.is_instance(&df_type)? {
        return Err(PyTypeError::new_err("not a Polars DataFrame"));
    }

    let arrow_table = data.call_method0("to_arrow")?;
    let py_table = arrow_table.extract::<PyTable>()?;
    let (batches, _schema) = py_table.into_inner();
    Ok(batches)
}

/// Try converting Python dicts/lists to Arrow RecordBatches.
fn try_python_dicts(py: Python<'_>, data: &Bound<'_, PyAny>) -> PyResult<Vec<RecordBatch>> {
    // Single dict — could be columnar or single row
    if let Ok(dict) = data.cast::<PyDict>() {
        return dict_to_batches(py, dict);
    }

    // List of dicts
    if let Ok(list) = data.cast::<PyList>() {
        if list.is_empty() {
            return Err(PyTypeError::new_err("empty list"));
        }
        return list_of_dicts_to_batches(py, list);
    }

    Err(PyTypeError::new_err("not a dict or list"))
}

/// Convert a Python dict to RecordBatch.
///
/// If values are lists → columnar format.
/// If values are scalars → single row.
fn dict_to_batches(py: Python<'_>, dict: &Bound<'_, PyDict>) -> PyResult<Vec<RecordBatch>> {
    let first_value = dict
        .values()
        .get_item(0)
        .map_err(|_| PyTypeError::new_err("empty dict"))?;
    let is_columnar = first_value.cast::<PyList>().is_ok();

    if is_columnar {
        columnar_dict_to_batch(py, dict)
    } else {
        let list = PyList::new(py, [dict.as_any()])?;
        list_of_dicts_to_batches(py, &list)
    }
}

/// Convert a columnar dict (str → list) to RecordBatch via pyarrow.
fn columnar_dict_to_batch(py: Python<'_>, dict: &Bound<'_, PyDict>) -> PyResult<Vec<RecordBatch>> {
    let pa = py.import("pyarrow")?;
    let table = pa.call_method1("table", (dict,))?;
    let py_table = table.extract::<PyTable>()?;
    let (batches, _schema) = py_table.into_inner();
    Ok(batches)
}

/// Convert a list of dicts to RecordBatch.
///
/// Tries pyarrow `Table.from_pylist` first (handles complex types),
/// falls back to NDJSON serialization via Python's `json` module.
fn list_of_dicts_to_batches(
    py: Python<'_>,
    list: &Bound<'_, PyList>,
) -> PyResult<Vec<RecordBatch>> {
    // Try pyarrow first (most efficient, handles numpy types etc.)
    if let Ok(pa) = py.import("pyarrow")
        && let Ok(table) = pa
            .getattr("Table")
            .and_then(|table| table.call_method1("from_pylist", (list,)))
        && let Ok(py_table) = table.extract::<PyTable>()
    {
        let (batches, _schema) = py_table.into_inner();
        return Ok(batches);
    }

    // Fallback: serialize each dict as NDJSON (one JSON object per line).
    // arrow_json expects NDJSON, not a JSON array.
    let json_mod = py.import("json")?;
    let mut ndjson = String::new();
    for i in 0..list.len() {
        let item = list.get_item(i)?;
        let line: String = json_mod.call_method1("dumps", (&item,))?.extract()?;
        ndjson.push_str(&line);
        ndjson.push('\n');
    }
    json_str_to_batches(&ndjson)
}

// ---------------------------------------------------------------------------
// JSON / CSV string → Arrow
// ---------------------------------------------------------------------------

/// Rows in one parsed batch. A source rejects a batch that is larger than its byte limit.
const BATCH_ROWS: usize = 1024;

/// Parse JSON rows: one object per line, or an array of objects.
pub fn json_str_to_batches(json: &str) -> PyResult<Vec<RecordBatch>> {
    let rows: Vec<serde_json::Value> = if json.trim_start().starts_with('[') {
        serde_json::from_str(json)
    } else {
        serde_json::Deserializer::from_str(json)
            .into_iter()
            .collect()
    }
    .map_err(|e| ingestion_error(format!("JSON parse error: {e}")))?;

    let schema = arrow_json::reader::infer_json_schema_from_iterator(rows.iter().map(Ok))
        .map_err(|e| ingestion_error(format!("JSON schema inference error: {e}")))?;
    let mut decoder = arrow_json::ReaderBuilder::new(Arc::new(schema))
        .with_batch_size(BATCH_ROWS)
        .build_decoder()
        .map_err(|e| ingestion_error(format!("JSON parse error: {e}")))?;
    rows.chunks(BATCH_ROWS)
        .filter_map(|chunk| {
            decoder
                .serialize(chunk)
                .and_then(|()| decoder.flush())
                .transpose()
        })
        .collect::<Result<_, _>>()
        .map_err(|e| ingestion_error(format!("JSON read error: {e}")))
}

/// Parse CSV rows that follow a header line.
pub fn csv_str_to_batches(csv: &str) -> PyResult<Vec<RecordBatch>> {
    let (schema, _) = arrow_csv::reader::Format::default()
        .with_header(true)
        .infer_schema(csv.as_bytes(), None)
        .map_err(|e| ingestion_error(format!("CSV schema inference error: {e}")))?;
    arrow_csv::ReaderBuilder::new(Arc::new(schema))
        .with_header(true)
        .with_batch_size(BATCH_ROWS)
        .build(csv.as_bytes())
        .map_err(|e| ingestion_error(format!("CSV parse error: {e}")))?
        .collect::<Result<_, _>>()
        .map_err(|e| ingestion_error(format!("CSV read error: {e}")))
}

// ---------------------------------------------------------------------------
// Arrow → Python (output conversion)
// ---------------------------------------------------------------------------

/// Convert RecordBatches to a PyArrow Table.
pub fn batches_to_pyarrow<'py>(
    py: Python<'py>,
    batches: &[RecordBatch],
    schema: &SchemaRef,
) -> PyResult<Bound<'py, PyAny>> {
    let py_table = PyTable::try_new(batches.to_vec(), schema.clone())?;
    let result: Bound<'py, PyAny> = py_table.into_pyarrow(py)?;
    Ok(result)
}

/// Convert RecordBatches to a Pandas DataFrame.
pub fn batches_to_pandas<'py>(
    py: Python<'py>,
    batches: &[RecordBatch],
    schema: &SchemaRef,
) -> PyResult<Bound<'py, PyAny>> {
    let table = batches_to_pyarrow(py, batches, schema)?;
    table.call_method0("to_pandas")
}

/// Convert RecordBatches to a Polars DataFrame.
pub fn batches_to_polars<'py>(
    py: Python<'py>,
    batches: &[RecordBatch],
    schema: &SchemaRef,
) -> PyResult<Bound<'py, PyAny>> {
    let pl = py.import("polars")?;
    let table = batches_to_pyarrow(py, batches, schema)?;
    pl.call_method1("from_arrow", (table,))
}

/// Convert RecordBatches to a Python dict (columnar via PyArrow).
pub fn batches_to_dicts<'py>(
    py: Python<'py>,
    batches: &[RecordBatch],
    schema: &SchemaRef,
) -> PyResult<Bound<'py, PyAny>> {
    let table = batches_to_pyarrow(py, batches, schema)?;
    table.call_method0("to_pydict")
}

/// Auto-detect the best available output library.
pub fn batches_to_best_df<'py>(
    py: Python<'py>,
    batches: &[RecordBatch],
    schema: &SchemaRef,
) -> PyResult<Bound<'py, PyAny>> {
    if py.import("polars").is_ok() {
        return batches_to_polars(py, batches, schema);
    }
    if py.import("pandas").is_ok() {
        return batches_to_pandas(py, batches, schema);
    }
    batches_to_pyarrow(py, batches, schema)
}

// ---------------------------------------------------------------------------
// Schema conversion
// ---------------------------------------------------------------------------

/// Convert an Arrow schema to a PyArrow Schema.
pub fn schema_to_pyarrow(py: Python<'_>, schema: &SchemaRef) -> PyResult<Py<PyAny>> {
    Ok(PySchema::from(Arc::clone(schema))
        .into_pyarrow(py)?
        .into_any()
        .unbind())
}

/// Convert a Python schema specification to an Arrow Schema.
///
/// Accepts: pyarrow.Schema or dict[str, str].
pub fn python_to_schema(obj: &Bound<'_, PyAny>) -> PyResult<Schema> {
    // Try PyArrow Schema via PyCapsule
    if let Ok(py_schema) = obj.extract::<PySchema>() {
        let schema_ref: SchemaRef = py_schema.into();
        return Ok(schema_ref.as_ref().clone());
    }

    // Dict mapping: {"col_name": "type_string"}
    if let Ok(dict) = obj.cast::<PyDict>() {
        let mut fields = Vec::new();
        for (key, value) in dict.iter() {
            let name: String = key.extract()?;
            let type_str: String = value.extract()?;
            let data_type = parse_type_string(&type_str)?;
            fields.push(Field::new(&name, data_type, true));
        }
        return Ok(Schema::new(fields));
    }

    Err(PyTypeError::new_err(
        "Schema must be a pyarrow.Schema or a dict mapping column names to type strings",
    ))
}

/// Parse a simple type string to an Arrow DataType.
fn parse_type_string(s: &str) -> PyResult<arrow_schema::DataType> {
    use arrow_schema::DataType;
    match s.to_lowercase().as_str() {
        "int8" | "i8" => Ok(DataType::Int8),
        "int16" | "i16" => Ok(DataType::Int16),
        "int32" | "i32" | "int" => Ok(DataType::Int32),
        "int64" | "i64" => Ok(DataType::Int64),
        "uint8" | "u8" => Ok(DataType::UInt8),
        "uint16" | "u16" => Ok(DataType::UInt16),
        "uint32" | "u32" => Ok(DataType::UInt32),
        "uint64" | "u64" => Ok(DataType::UInt64),
        "float16" | "f16" => Ok(DataType::Float16),
        "float32" | "f32" | "float" => Ok(DataType::Float32),
        "float64" | "f64" | "double" => Ok(DataType::Float64),
        "bool" | "boolean" => Ok(DataType::Boolean),
        "string" | "str" | "utf8" => Ok(DataType::Utf8),
        "large_string" | "large_utf8" => Ok(DataType::LargeUtf8),
        "binary" | "bytes" => Ok(DataType::Binary),
        "date32" | "date" => Ok(DataType::Date32),
        "timestamp" | "datetime" => Ok(DataType::Timestamp(
            arrow_schema::TimeUnit::Microsecond,
            None,
        )),
        _ => Err(invalid_schema(format!("Unknown type: {s}"))),
    }
}
