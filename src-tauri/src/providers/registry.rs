use std::{collections::BTreeMap, sync::Arc};

use serde::{Deserialize, Serialize};

use crate::domain::{AppError, AppErrorKind, MusicSource};

use super::{MusicProvider, ProviderCapabilities};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderDescriptor {
    pub source: MusicSource,
    pub capabilities: ProviderCapabilities,
}

#[derive(Clone, Default)]
pub struct ProviderRegistry {
    providers: BTreeMap<MusicSource, Arc<dyn MusicProvider>>,
}

impl ProviderRegistry {
    pub fn register<P>(&mut self, provider: P) -> Result<(), AppError>
    where
        P: MusicProvider + 'static,
    {
        self.register_arc(Arc::new(provider))
    }

    pub fn register_arc(&mut self, provider: Arc<dyn MusicProvider>) -> Result<(), AppError> {
        let source = provider.source();
        if self.providers.contains_key(&source) {
            return Err(AppError::new(
                AppErrorKind::Internal,
                "provider_already_registered",
                "music provider is already registered",
            )
            .with_provider(source));
        }
        self.providers.insert(source, provider);
        Ok(())
    }

    pub fn get(&self, source: MusicSource) -> Result<Arc<dyn MusicProvider>, AppError> {
        self.providers.get(&source).cloned().ok_or_else(|| {
            let mut error = AppError::new(
                AppErrorKind::Unavailable,
                "provider_not_registered",
                "music provider is not registered",
            )
            .with_provider(source);
            error.retryable = false;
            error
        })
    }

    pub fn providers(&self) -> Vec<Arc<dyn MusicProvider>> {
        self.providers.values().cloned().collect()
    }

    pub fn descriptors(&self) -> Vec<ProviderDescriptor> {
        self.providers
            .values()
            .map(|provider| ProviderDescriptor {
                source: provider.source(),
                capabilities: provider.capabilities(),
            })
            .collect()
    }

    pub fn len(&self) -> usize {
        self.providers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.providers.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::{ProviderCapability, SearchKind, SearchRequest};

    struct StubProvider {
        source: MusicSource,
        capabilities: ProviderCapabilities,
    }

    impl StubProvider {
        fn new(source: MusicSource) -> Self {
            Self {
                source,
                capabilities: ProviderCapabilities::from([
                    ProviderCapability::SearchTracks,
                    ProviderCapability::TrackDetail,
                ]),
            }
        }
    }

    impl MusicProvider for StubProvider {
        fn source(&self) -> MusicSource {
            self.source
        }

        fn capabilities(&self) -> ProviderCapabilities {
            self.capabilities.clone()
        }
    }

    #[test]
    fn registers_and_resolves_providers_deterministically() {
        let mut registry = ProviderRegistry::default();
        registry
            .register(StubProvider::new(MusicSource::Qq))
            .expect("register QQ");
        registry
            .register(StubProvider::new(MusicSource::Netease))
            .expect("register Netease");

        assert_eq!(registry.len(), 2);
        assert_eq!(
            registry.get(MusicSource::Qq).expect("QQ provider").source(),
            MusicSource::Qq
        );
        let descriptors = registry.descriptors();
        assert_eq!(descriptors[0].source, MusicSource::Netease);
        assert_eq!(descriptors[1].source, MusicSource::Qq);
        assert!(descriptors[0]
            .capabilities
            .supports_search(SearchKind::Track));
        assert!(!descriptors[0]
            .capabilities
            .supports_search(SearchKind::Artist));
    }

    #[test]
    fn rejects_duplicate_and_missing_registrations() {
        let mut registry = ProviderRegistry::default();
        registry
            .register(StubProvider::new(MusicSource::Netease))
            .expect("register Netease");
        let duplicate = registry.register(StubProvider::new(MusicSource::Netease));
        assert_eq!(
            duplicate.expect_err("duplicate must fail").code,
            "provider_already_registered"
        );
        let missing = match registry.get(MusicSource::Qq) {
            Err(error) => error,
            Ok(_) => panic!("QQ provider should be absent"),
        };
        assert_eq!(missing.code, "provider_not_registered");
        assert!(!missing.retryable);
    }

    #[test]
    fn unsupported_operations_return_a_structured_non_retryable_error() {
        let provider = StubProvider::new(MusicSource::Qq);
        let request = SearchRequest::new("test", SearchKind::Artist, Default::default())
            .expect("valid search");
        let error = tauri::async_runtime::block_on(provider.search(request))
            .expect_err("artist search is unsupported");
        assert_eq!(error.code, "provider_capability_unsupported");
        assert_eq!(error.provider, Some(MusicSource::Qq));
        assert!(!error.retryable);
    }

    #[test]
    fn optional_modules_default_to_structured_capability_errors() {
        let mut provider = StubProvider::new(MusicSource::Netease);
        provider.capabilities = ProviderCapabilities::from([ProviderCapability::Recommendations]);
        let page = Default::default();
        let id = crate::domain::SourceId {
            source: MusicSource::Netease,
            native_id: "1".to_string(),
        };
        let track_id = crate::domain::SourceTrackId {
            source: MusicSource::Netease,
            native_id: "1".to_string(),
        };

        for (name, error) in [
            (
                "comments",
                tauri::async_runtime::block_on(provider.comments(track_id.clone(), page))
                    .expect_err("comments are unsupported"),
            ),
            (
                "mv",
                tauri::async_runtime::block_on(provider.mv(track_id))
                    .expect_err("mv is unsupported"),
            ),
            (
                "radio",
                tauri::async_runtime::block_on(provider.radio(id, page))
                    .expect_err("radio is unsupported"),
            ),
            (
                "recommendations",
                tauri::async_runtime::block_on(provider.recommendations(page))
                    .expect_err("recommendations are unsupported"),
            ),
        ] {
            assert_eq!(error.code, "provider_capability_unsupported", "{name}");
            assert_eq!(error.provider, Some(MusicSource::Netease));
            assert!(!error.retryable);
        }

        let mut registry = ProviderRegistry::default();
        registry.register(provider).expect("register provider");
        let descriptor = serde_json::to_value(&registry.descriptors()[0])
            .expect("serialize provider descriptor");
        assert_eq!(
            descriptor["capabilities"]["operations"],
            serde_json::json!(["recommendations"])
        );
    }
}
