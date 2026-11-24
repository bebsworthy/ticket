//! A build without the `embeddings` feature: word matches only.

use serde_json::{json, Value};

use crate::envelope::Output;
use crate::error::TicketError;
use crate::project::resolution::ResolvedProject;
use crate::search::{similar_fts_with, SIMILAR_FTS_DEFAULT_LIMIT};
use crate::server::api::SharedProject;
use crate::server::Boot;

use super::{clip, words, Reason};

#[derive(Debug, Clone)]
pub(in crate::server) struct Engine;

impl Engine {
    pub(in crate::server) fn from_env() -> Result<Engine, TicketError> {
        Ok(Engine)
    }

    pub(in crate::server) fn start(&self, _boot: Option<Boot>) {}

    pub(in crate::server) fn stop(&self) {}

    /// `GET …/similar?q=`.
    pub(in crate::server) async fn query(
        &self,
        project: SharedProject,
        text: &str,
        limit: Option<usize>,
    ) -> Result<Value, TicketError> {
        words(project, clip(text).to_string(), Reason::NotCompiled, limit).await
    }

    /// `GET …/tasks/{id}/similar`.
    pub(in crate::server) fn of_ticket(
        &self,
        resolved: &ResolvedProject,
        id: &str,
        limit: Option<usize>,
    ) -> Result<Output, TicketError> {
        let mut out = similar_fts_with(resolved, id, limit.unwrap_or(SIMILAR_FTS_DEFAULT_LIMIT))?;
        out.data["reason"] = json!(Reason::NotCompiled.as_str());
        Ok(out)
    }

    /// `GET …/index`.
    pub(in crate::server) fn state(
        &self,
        _resolved: &ResolvedProject,
    ) -> Result<Value, TicketError> {
        Ok(json!({
            "available": false,
            "automatic": false,
            "model": null,
            "tickets": null,
            "job": null,
        }))
    }

    /// `POST …/index`.
    pub(in crate::server) fn request_build(
        &self,
        _resolved: &ResolvedProject,
    ) -> Result<(), TicketError> {
        Err(TicketError::embeddings_feature_missing())
    }
}
