//! `server::api` — TCK-0020's route matrix (`tasks`, `discussion`,
//! `activity`, `changes`, `query`, `refs`, `docs`, `doc_comments`, `doc_edit`,
//! `doc_create`, `relations`, `sync`, `routing`) and TCK-0pk8's route × error-status
//! table with the router coverage guard (`errors`).

mod activity;
mod assets;
mod changes;
mod discussion;
mod doc_comments;
mod doc_create;
mod doc_edit;
mod docs;
mod errors;
mod query;
mod ready;
mod refs;
mod relations;
mod routing;
mod sync;
mod tasks;
