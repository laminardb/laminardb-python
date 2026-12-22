//! Configuration of the models behind the `ai_*` SQL functions.

use std::collections::{BTreeMap, HashMap};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;

use laminar_db::ai::backends::{
    AnthropicProvider, LocalProvider, OpenAiProvider, RateLimitedProvider, local,
};
use laminar_db::ai::{
    AiCallLog, AiResultCache, AiRuntime, InferenceProvider, ModelBackend, ModelEntry,
    ModelRegistry, RegistryError, Task,
};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

/// A hosted inference service. Its limits hold across every connection that uses it.
#[pyclass(name = "AiProvider", frozen, from_py_object)]
#[derive(Clone)]
pub struct PyAiProvider {
    client: Arc<dyn InferenceProvider>,
    base_url: String,
}

#[pymethods]
impl PyAiProvider {
    /// The Anthropic Messages API.
    #[staticmethod]
    #[pyo3(signature = (api_key, *, base_url="https://api.anthropic.com", max_concurrency=8, requests_per_second=None))]
    fn anthropic(
        api_key: &str,
        base_url: &str,
        max_concurrency: usize,
        requests_per_second: Option<NonZeroU32>,
    ) -> PyResult<Self> {
        let client =
            AnthropicProvider::new(base_url, api_key, max_concurrency).map_err(invalid_config)?;
        Ok(Self::new(Arc::new(client), base_url, requests_per_second))
    }

    /// The OpenAI API, or any server that speaks it at `base_url`.
    #[staticmethod]
    #[pyo3(signature = (api_key, *, base_url="https://api.openai.com/v1", max_concurrency=8, requests_per_second=None))]
    fn openai(
        api_key: &str,
        base_url: &str,
        max_concurrency: usize,
        requests_per_second: Option<NonZeroU32>,
    ) -> PyResult<Self> {
        let client =
            OpenAiProvider::new(base_url, api_key, max_concurrency).map_err(invalid_config)?;
        Ok(Self::new(Arc::new(client), base_url, requests_per_second))
    }

    fn __repr__(&self) -> String {
        format!("AiProvider(base_url='{}')", self.base_url)
    }
}

impl PyAiProvider {
    fn new(
        client: Arc<dyn InferenceProvider>,
        base_url: &str,
        requests_per_second: Option<NonZeroU32>,
    ) -> Self {
        let client = match requests_per_second {
            Some(limit) => Arc::new(RateLimitedProvider::new(client, limit)),
            None => client,
        };
        Self {
            client,
            base_url: base_url.to_owned(),
        }
    }
}

/// A model for the `ai_*` SQL functions, and the tasks it serves.
#[pyclass(name = "AiModel", frozen, from_py_object)]
#[derive(Clone)]
pub struct PyAiModel {
    backend: ModelBackend,
    tasks: Vec<Task>,
}

#[pymethods]
impl PyAiModel {
    /// A model of the provider named `provider` in `AiConfig(providers=...)`.
    #[staticmethod]
    fn remote(provider: String, model: String, tasks: Vec<String>) -> PyResult<Self> {
        Ok(Self {
            backend: ModelBackend::Remote { provider, model },
            tasks: parse_tasks(&tasks)?,
        })
    }

    /// An ONNX model run in process, such as `"hf:onnx-community/finbert"`. It serves the
    /// `classify`, `sentiment` and `embed` tasks and needs the ONNX Runtime library.
    #[staticmethod]
    fn local(source: String, tasks: Vec<String>) -> PyResult<Self> {
        Ok(Self {
            backend: ModelBackend::Local {
                source,
                labels: None,
            },
            tasks: parse_tasks(&tasks)?,
        })
    }

    fn __repr__(&self) -> String {
        match &self.backend {
            ModelBackend::Remote { provider, model } => {
                format!("AiModel(provider='{provider}', model='{model}')")
            }
            ModelBackend::Local { source, .. } => format!("AiModel(source='{source}')"),
        }
    }
}

/// The models and providers behind the `ai_*` SQL functions. Connections opened with the same
/// `AiConfig` share its loaded models and provider limits.
#[pyclass(name = "AiConfig", frozen, from_py_object)]
#[derive(Clone)]
pub struct PyAiConfig {
    models: Vec<ModelEntry>,
    defaults: Vec<(Task, String)>,
    providers: HashMap<String, Arc<dyn InferenceProvider>>,
    local_provider: Option<Arc<dyn InferenceProvider>>,
}

#[pymethods]
impl PyAiConfig {
    /// `models` and `providers` are keyed by name, and `defaults` maps a task to the model that
    /// serves it. Local models are downloaded to `model_cache_dir`.
    #[new]
    #[pyo3(signature = (models, *, providers=HashMap::new(), defaults=BTreeMap::new(), model_cache_dir=None))]
    fn new(
        models: BTreeMap<String, PyAiModel>,
        providers: HashMap<String, PyAiProvider>,
        defaults: BTreeMap<String, String>,
        model_cache_dir: Option<PathBuf>,
    ) -> PyResult<Self> {
        let mut entries = Vec::with_capacity(models.len());
        for (id, PyAiModel { mut backend, tasks }) in models {
            match &mut backend {
                ModelBackend::Remote { provider, .. } if !providers.contains_key(provider) => {
                    return Err(invalid_config(format!(
                        "AI model '{id}' names an unknown provider '{provider}'"
                    )));
                }
                ModelBackend::Remote { .. } => {}
                ModelBackend::Local { source, labels } => {
                    let Some(cache_dir) = &model_cache_dir else {
                        return Err(invalid_config(format!(
                            "local AI model '{id}' needs model_cache_dir"
                        )));
                    };
                    let known = local::load_labels(cache_dir, source);
                    *labels = (!known.is_empty()).then_some(known);
                }
            }
            entries.push(ModelEntry { id, tasks, backend });
        }
        let config = Self {
            models: entries,
            defaults: defaults
                .into_iter()
                .map(|(task, model)| Ok((parse_task(&task)?, model)))
                .collect::<PyResult<_>>()?,
            providers: providers
                .into_iter()
                .map(|(name, provider)| (name, provider.client))
                .collect(),
            local_provider: model_cache_dir
                .map(|dir| Arc::new(LocalProvider::new(dir)) as Arc<dyn InferenceProvider>),
        };
        config.registry()?;
        Ok(config)
    }

    fn __repr__(&self) -> String {
        let models: Vec<_> = self.models.iter().map(|model| &model.id).collect();
        format!("AiConfig(models={models:?})")
    }
}

impl PyAiConfig {
    /// The runtime of one database. Its result cache cannot be shared: cached results are keyed by a
    /// model's position in the registry, which differs between registries.
    pub fn build_runtime(&self) -> PyResult<Arc<AiRuntime>> {
        Ok(Arc::new(AiRuntime::new(
            self.registry()?,
            self.providers.clone(),
            self.local_provider.clone(),
            Arc::new(AiResultCache::with_defaults()),
            Arc::new(AiCallLog::with_defaults()),
        )))
    }

    fn registry(&self) -> PyResult<ModelRegistry> {
        let mut registry = ModelRegistry::new();
        for model in &self.models {
            registry.register(model.clone()).map_err(invalid_config)?;
        }
        for (task, model) in &self.defaults {
            registry.validate(model, *task).map_err(invalid_config)?;
            registry.set_default(*task, model.clone());
        }
        Ok(registry)
    }
}

fn parse_task(task: &str) -> PyResult<Task> {
    task.parse()
        .map_err(|error: RegistryError| invalid_config(error))
}

fn parse_tasks(tasks: &[String]) -> PyResult<Vec<Task>> {
    tasks.iter().map(|task| parse_task(task)).collect()
}

fn invalid_config(error: impl std::fmt::Display) -> PyErr {
    PyValueError::new_err(error.to_string())
}
