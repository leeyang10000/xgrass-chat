//! Web tool backend over the existing search/fetch providers.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde_json::Value;

use crate::config::Config;
use crate::web::CitationCatalog;
use xgrass_harness::tools::product::{FetchedPage, WebBackend};

/// One backend snapshot bound to a config and the turn's citation catalogue.
pub struct ConfigWebBackend {
    config: Config,
    citations: Arc<Mutex<CitationCatalog>>,
}

impl ConfigWebBackend {
    pub(crate) fn new(config: Config, citations: Arc<Mutex<CitationCatalog>>) -> Arc<Self> {
        Arc::new(Self { config, citations })
    }
}

#[async_trait]
impl WebBackend for ConfigWebBackend {
    async fn search(&self, queries: Vec<String>) -> Result<Value, String> {
        crate::web::run_search(&self.config, &queries, &self.citations).await
    }

    async fn fetch(&self, url: &str) -> Result<FetchedPage, String> {
        let page = crate::web::run_fetch(&self.config, url, &self.citations).await?;
        Ok(FetchedPage {
            text: page.text,
            citation: page.citation,
        })
    }
}
