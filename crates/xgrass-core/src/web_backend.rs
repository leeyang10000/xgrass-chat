//! Web tool backend over the existing search/fetch providers.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use crate::config::Config;
use xgrass_harness::tools::product::WebBackend;

/// One backend snapshot bound to a config.
pub struct ConfigWebBackend {
    config: Config,
}

impl ConfigWebBackend {
    pub fn new(config: Config) -> Arc<Self> {
        Arc::new(Self { config })
    }
}

#[async_trait]
impl WebBackend for ConfigWebBackend {
    async fn search(&self, queries: Vec<String>) -> Result<Value, String> {
        crate::web::run_search(&self.config, &queries).await
    }

    async fn fetch(&self, url: &str) -> Result<String, String> {
        crate::web::run_fetch(&self.config, url).await
    }
}
